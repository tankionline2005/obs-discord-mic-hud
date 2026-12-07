//! Этап 1: проверка официального Discord RPC.
//!
//! Запуск:  cargo run --example discord_probe -- <CLIENT_ID> [--reset]
//!
//! Client Secret запрашивается скрыто (или берётся из переменной DISCORD_CLIENT_SECRET)
//! и сохраняется в Windows Credential Manager. Токены — туда же.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use obs_discord_mic_hud::discord::oauth::{self, TokenSet};
use obs_discord_mic_hud::discord::rpc::{Incoming, RpcClient, RpcError};
use obs_discord_mic_hud::secrets::{self, keys};
use serde_json::{Value, json};

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let reset = args.iter().any(|a| a == "--reset");
    let client_id = match args.iter().find(|a| !a.starts_with("--")) {
        Some(id) => id.clone(),
        None => match std::env::var("DISCORD_CLIENT_ID") {
            Ok(id) => id,
            Err(_) => prompt("Discord Application ID (Client ID): ")?,
        },
    };
    if !client_id.chars().all(|c| c.is_ascii_digit()) || client_id.is_empty() {
        bail!("Client ID должен состоять только из цифр");
    }

    if reset {
        secrets::delete(keys::DISCORD_TOKEN)?;
        secrets::delete(keys::DISCORD_CLIENT_SECRET)?;
        println!("Сохранённые секрет и токен Discord удалены.");
    }

    // --- 1. Подключение и рукопожатие ---
    println!("\n[1] Подключение к Discord IPC...");
    let (client, mut events) = match RpcClient::connect(&client_id).await {
        Ok(c) => c,
        Err(e) => {
            report_err("Подключение", &e);
            return Ok(());
        }
    };
    let me_id = client.ready["user"]["id"].as_str().unwrap_or_default().to_string();
    println!(
        "    OK: pipe discord-ipc-{}, RPC v{}, пользователь: {}",
        client.pipe_index,
        client.ready["v"],
        client.ready["user"]["username"].as_str().unwrap_or("?")
    );

    let client_secret = match secrets::load(keys::DISCORD_CLIENT_SECRET)? {
        Some(s) => s,
        None => {
            let s = match std::env::var("DISCORD_CLIENT_SECRET") {
                Ok(s) => s,
                Err(_) => rpassword::prompt_password("Discord Client Secret (ввод скрыт): ")?,
            };
            let s = s.trim().to_string();
            if s.is_empty() {
                bail!("Client Secret пуст");
            }
            secrets::store(keys::DISCORD_CLIENT_SECRET, &s)?;
            println!("Client Secret сохранён в Windows Credential Manager.");
            s
        }
    };

    // --- 2. Авторизация ---
    println!("\n[2] Авторизация...");
    let auth = match authenticate(&client, &client_id, &client_secret).await {
        Ok(a) => a,
        Err(e) => {
            println!("    ОШИБКА: {e:#}");
            return Ok(());
        }
    };
    let scopes: Vec<&str> = auth["scopes"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    println!("    OK: выданные scope: {scopes:?}");
    if !scopes.contains(&"rpc.voice.read") {
        println!("    ВНИМАНИЕ: Discord не выдал rpc.voice.read — голосовое состояние недоступно.");
    }

    // --- 3. Чтение голосовых настроек ---
    println!("\n[3] GET_VOICE_SETTINGS...");
    match client
        .request("GET_VOICE_SETTINGS", json!({}), None, Duration::from_secs(10))
        .await
    {
        Ok(v) => print_voice_settings(&v),
        Err(e) => report_err("GET_VOICE_SETTINGS", &e),
    }

    println!("\n[4] GET_SELECTED_VOICE_CHANNEL...");
    let mut channel_id = match client
        .request("GET_SELECTED_VOICE_CHANNEL", json!({}), None, Duration::from_secs(10))
        .await
    {
        Ok(v) => {
            print_channel(&v, &me_id);
            v["id"].as_str().map(str::to_owned)
        }
        Err(e) => {
            report_err("GET_SELECTED_VOICE_CHANNEL", &e);
            None
        }
    };

    // --- 5. Подписки ---
    println!("\n[5] Подписки на события...");
    for evt in [
        "VOICE_SETTINGS_UPDATE",
        "VOICE_CHANNEL_SELECT",
        "VOICE_CONNECTION_STATUS",
    ] {
        match client.subscribe(evt, json!({})).await {
            Ok(_) => println!("    OK: {evt}"),
            Err(e) => report_err(evt, &e),
        }
    }
    if let Some(ch) = &channel_id {
        sub_voice_state(&client, ch).await;
    }

    println!(
        "\nГотово. Теперь мьютьте/размьютьте микрофон, заходите/выходите из голосовых каналов,\n\
         переключайте PTT — события будут печататься ниже. Ctrl+C — выход.\n"
    );

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            msg = events.recv() => match msg {
                Some(Incoming::Event { evt, data }) => {
                    match evt.as_str() {
                        "VOICE_SETTINGS_UPDATE" => { print!("{} ", ts()); print_voice_settings(&data) }
                        "VOICE_CHANNEL_SELECT" => {
                            let new = data["channel_id"].as_str().map(str::to_owned);
                            println!("{} VOICE_CHANNEL_SELECT: {}", ts(),
                                new.as_deref().map(|c| format!("канал {c}")).unwrap_or("вышел из голоса".into()));
                            if let Some(old) = &channel_id {
                                let _ = client.request("UNSUBSCRIBE", json!({"channel_id": old}),
                                    Some("VOICE_STATE_UPDATE"), Duration::from_secs(5)).await;
                            }
                            if let Some(ch) = &new { sub_voice_state(&client, ch).await; }
                            channel_id = new;
                        }
                        "VOICE_CONNECTION_STATUS" => println!("{} VOICE_CONNECTION_STATUS: {}", ts(), data["state"]),
                        "VOICE_STATE_UPDATE" if data["user"]["id"] == me_id.as_str() => {
                            println!("{} VOICE_STATE_UPDATE (я): {}", ts(), fmt_voice_state(&data["voice_state"]));
                        }
                        "VOICE_STATE_UPDATE" => {}
                        _ => println!("{} {evt}: {data}", ts()),
                    }
                }
                Some(Incoming::Closed(e)) => {
                    println!("{} Соединение с Discord потеряно: {e}", ts());
                    break;
                }
                None => break,
            }
        }
    }
    Ok(())
}

/// Получить действующий токен (кэш → refresh → AUTHORIZE) и выполнить AUTHENTICATE.
async fn authenticate(client: &RpcClient, client_id: &str, secret: &str) -> Result<Value> {
    let mut token: Option<TokenSet> = secrets::load(keys::DISCORD_TOKEN)?.and_then(|s| serde_json::from_str(&s).ok());

    if let Some(t) = &token {
        if t.expires_within(300) {
            println!("    Токен истекает — обновляю через refresh_token...");
            match oauth::refresh(client_id, secret, &t.refresh_token).await {
                Ok(new) => {
                    save_token(&new)?;
                    token = Some(new);
                }
                Err(e) => {
                    println!("    Refresh не удался ({e:#}) — нужна повторная авторизация.");
                    token = None;
                }
            }
        } else {
            println!("    Найден сохранённый токен.");
        }
    }

    for attempt in 0..2 {
        let t = match token.take() {
            Some(t) => t,
            None => {
                let t = authorize(client, client_id, secret).await?;
                save_token(&t)?;
                t
            }
        };
        match client
            .request(
                "AUTHENTICATE",
                json!({ "access_token": t.access_token }),
                None,
                Duration::from_secs(10),
            )
            .await
        {
            Ok(v) => return Ok(v),
            Err(e @ RpcError::Api { .. }) if attempt == 0 => {
                println!("    AUTHENTICATE отклонён ({e}) — пробую авторизоваться заново.");
                secrets::delete(keys::DISCORD_TOKEN)?;
            }
            Err(e) => return Err(explain(e)),
        }
    }
    unreachable!()
}

async fn authorize(client: &RpcClient, client_id: &str, secret: &str) -> Result<TokenSet> {
    println!("    Отправляю AUTHORIZE (scope: {:?}).", oauth::scopes(false));
    println!("    >>> Переключитесь в Discord и нажмите «Авторизовать» в появившемся окне. <<<");
    let res = client
        .request(
            "AUTHORIZE",
            json!({ "client_id": client_id, "scopes": oauth::scopes(false) }),
            None,
            Duration::from_secs(300),
        )
        .await
        .map_err(explain)?;
    let code = res["code"].as_str().context("в ответе AUTHORIZE нет code")?;
    println!("    Код получен, обмениваю на токен...");
    match oauth::exchange_code(client_id, secret, code, None).await {
        Ok(t) => {
            println!("    Обмен без redirect_uri: OK");
            Ok(t)
        }
        Err(e) => {
            println!("    Обмен без redirect_uri не удался: {e:#}");
            // Код одноразовый, но при ошибке валидации Discord его не «тратит» — пробуем
            // вариант с redirect_uri, зарегистрированным в приложении.
            if let Ok(t) = oauth::exchange_code(client_id, secret, code, Some("http://localhost")).await {
                println!("    Обмен с redirect_uri=http://localhost: OK");
                return Ok(t);
            }
            bail!(
                "не удалось обменять код на токен. Проверьте Client Secret \
                 (запустите с --reset, чтобы ввести заново) и что в OAuth2 → Redirects \
                 добавлен http://localhost"
            )
        }
    }
}

fn save_token(t: &TokenSet) -> Result<()> {
    secrets::store(keys::DISCORD_TOKEN, &serde_json::to_string(t)?)
}

fn explain(e: RpcError) -> anyhow::Error {
    match e.hint() {
        Some(h) => anyhow::anyhow!("{e}\n    Пояснение: {h}"),
        None => anyhow::anyhow!("{e}"),
    }
}

fn report_err(what: &str, e: &RpcError) {
    println!("    ОШИБКА {what}: {e}");
    if let Some(h) = e.hint() {
        println!("    Пояснение: {h}");
    }
}

async fn sub_voice_state(client: &RpcClient, channel_id: &str) {
    match client
        .subscribe("VOICE_STATE_UPDATE", json!({ "channel_id": channel_id }))
        .await
    {
        Ok(_) => println!("    OK: VOICE_STATE_UPDATE (канал {channel_id})"),
        Err(e) => report_err("VOICE_STATE_UPDATE", &e),
    }
}

fn print_voice_settings(v: &Value) {
    println!(
        "VOICE_SETTINGS: mute={} deaf={} mode={} input=\"{}\"",
        v["mute"],
        v["deaf"],
        v["mode"]["type"],
        selected_input_name(v)
    );
}

fn selected_input_name(v: &Value) -> String {
    let id = &v["input"]["device_id"];
    v["input"]["available_devices"]
        .as_array()
        .and_then(|a| a.iter().find(|d| &d["id"] == id))
        .and_then(|d| d["name"].as_str())
        .unwrap_or("?")
        .to_string()
}

fn print_channel(v: &Value, me_id: &str) {
    if v.is_null() {
        println!("    Не в голосовом канале.");
        return;
    }
    let kind = match v["type"].as_i64() {
        Some(1) => "личный звонок",
        Some(3) => "групповой звонок",
        Some(2) | Some(13) => "голосовой канал сервера",
        _ => "канал",
    };
    println!(
        "    В голосе: {kind} \"{}\" (guild_id={})",
        v["name"].as_str().unwrap_or(""),
        v["guild_id"]
    );
    if let Some(states) = v["voice_states"].as_array()
        && let Some(me) = states.iter().find(|s| s["user"]["id"] == me_id)
    {
        println!("    Моё состояние в канале: {}", fmt_voice_state(&me["voice_state"]));
    }
}

fn fmt_voice_state(s: &Value) -> String {
    format!(
        "self_mute={} self_deaf={} server_mute={} server_deaf={} suppress={}",
        s["self_mute"], s["self_deaf"], s["mute"], s["deaf"], s["suppress"]
    )
}

fn prompt(msg: &str) -> Result<String> {
    use std::io::Write;
    print!("{msg}");
    std::io::stdout().flush()?;
    let mut s = String::new();
    std::io::stdin().read_line(&mut s)?;
    Ok(s.trim().to_string())
}

fn ts() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let s = d.as_secs() % 86400;
    format!("[{:02}:{:02}:{:02} UTC]", s / 3600, s / 60 % 60, s % 60)
}
