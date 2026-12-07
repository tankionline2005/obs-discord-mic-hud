//! Этап 1: проверка OBS WebSocket v5.
//!
//! Запуск:  cargo run --example obs_probe -- [host] [port] [--input "Имя источника"] [--reset]
//!
//! Пароль запрашивается скрыто (или берётся из переменной OBS_PASSWORD) и после успешного
//! подключения сохраняется в Windows Credential Manager. Пустой ввод — без пароля.

use std::time::Duration;

use anyhow::Result;
use futures_util::{StreamExt, pin_mut};
use obs_discord_mic_hud::secrets::{self, keys};
use obws::Client;
use obws::events::Event;
use obws::requests::inputs::InputId;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let reset = args.iter().any(|a| a == "--reset");
    let input_arg = args
        .iter()
        .position(|a| a == "--input")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let positional: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--input"))
        .map(|(_, a)| a)
        .collect();
    let host = positional
        .first()
        .map(|s| s.as_str())
        .unwrap_or("127.0.0.1")
        .to_string();
    let port: u16 = positional.get(1).and_then(|p| p.parse().ok()).unwrap_or(4455);

    if reset {
        secrets::delete(keys::OBS_PASSWORD)?;
        println!("Сохранённый пароль OBS удалён.");
    }

    let (password, from_store) = match secrets::load(keys::OBS_PASSWORD)? {
        Some(p) => (p, true),
        None => match std::env::var("OBS_PASSWORD") {
            Ok(p) => (p, false),
            Err(_) => (
                rpassword::prompt_password(
                    "Пароль OBS WebSocket (Инструменты → Настройки сервера WebSocket; Enter — без пароля): ",
                )?,
                false,
            ),
        },
    };
    let password = Some(password.trim().to_string()).filter(|p| !p.is_empty());

    println!("\n[1] Подключение к ws://{host}:{port} ...");
    let client = match tokio::time::timeout(
        Duration::from_secs(8),
        Client::connect(&host, port, password.as_deref()),
    )
    .await
    {
        Err(_) => {
            println!("    ОШИБКА: тайм-аут подключения");
            return Ok(());
        }
        Ok(Err(e)) => {
            println!("    ОШИБКА: {e}");
            println!("    Детали: {e:?}");
            println!("    {}", classify(&e));
            return Ok(());
        }
        Ok(Ok(c)) => c,
    };
    if let (Some(p), false) = (&password, from_store) {
        secrets::store(keys::OBS_PASSWORD, p)?;
        println!("    Пароль сохранён в Windows Credential Manager.");
    }

    let v = client.general().version().await?;
    println!(
        "    OK: OBS {}, obs-websocket {}, rpc v{}",
        v.obs_studio_version, v.obs_web_socket_version, v.rpc_version
    );

    println!("\n[2] Аудиоисточники OBS:");
    let specials = client.inputs().specials().await?;
    let inputs = client.inputs().list(None).await?;
    let mut audio = Vec::new();
    for inp in &inputs {
        // Источники без звука вернут ошибку на GetInputMute — их пропускаем.
        if let Ok(muted) = client.inputs().muted(InputId::Uuid(inp.id.uuid)).await {
            audio.push(inp);
            let mark = if specials.mic1.as_deref() == Some(&inp.id.name) {
                " ← Mic/Aux"
            } else {
                ""
            };
            println!(
                "    {:>2}. {:<30} [{}] {}{}",
                audio.len(),
                inp.id.name,
                inp.kind,
                if muted { "ВЫКЛ (mute)" } else { "ВКЛ" },
                mark
            );
        }
    }
    if audio.is_empty() {
        println!("    Нет аудиоисточников.");
        return Ok(());
    }

    let chosen = match input_arg {
        Some(name) => audio.iter().find(|i| i.id.name == name).copied(),
        None => specials
            .mic1
            .as_ref()
            .and_then(|m| audio.iter().find(|i| &i.id.name == m).copied())
            .or(audio.first().copied()),
    };
    let Some(chosen) = chosen else {
        println!("    Источник не найден.");
        return Ok(());
    };
    let uuid = chosen.id.uuid;
    let mut name = chosen.id.name.clone();
    println!("\n[3] Слежу за источником \"{name}\" (uuid {uuid}).");
    println!("    Мьютьте/размьютьте его в OBS, переименуйте, удалите, переключайте сцены, закройте OBS.\n");

    let events = client.events()?;
    pin_mut!(events);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            ev = events.next() => match ev {
                None => { println!("Поток событий завершён: соединение с OBS потеряно."); break; }
                Some(Event::InputMuteStateChanged { id, muted }) if id.uuid == uuid => {
                    println!("\"{name}\": {}", if muted { "ВЫКЛ (mute)" } else { "ВКЛ" });
                }
                Some(Event::InputNameChanged { uuid: u, new_name, .. }) if u == uuid => {
                    println!("Источник переименован: \"{name}\" → \"{new_name}\" (отслеживание по uuid сохраняется)");
                    name = new_name;
                }
                Some(Event::InputRemoved { id }) if id.uuid == uuid => {
                    println!("Источник \"{name}\" удалён из OBS → состояние «источник не найден».");
                }
                Some(Event::CurrentProgramSceneChanged { id }) => {
                    let muted = client.inputs().muted(InputId::Uuid(uuid)).await;
                    println!("Сцена → \"{}\"; источник: {:?}", id.name, muted.map(|m| if m { "ВЫКЛ" } else { "ВКЛ" }));
                }
                Some(Event::ExitStarted) => println!("OBS закрывается..."),
                Some(Event::ServerStopping) => println!("Сервер WebSocket останавливается..."),
                Some(_) => {}
            }
        }
    }
    Ok(())
}

fn classify(e: &obws::error::Error) -> &'static str {
    use obws::error::Error;
    let dbg = format!("{e:?}");
    match e {
        Error::Connect(_) | Error::Timeout => {
            "Пояснение: OBS не запущен или сервер WebSocket выключен / другой порт \
             (OBS → Инструменты → Настройки сервера WebSocket)."
        }
        _ if dbg.contains("4009") || dbg.contains("Authentication") => {
            "Пояснение: неверный пароль OBS WebSocket. Запустите с --reset и введите заново."
        }
        _ if dbg.contains("NoHello") || dbg.contains("RpcVersion") || dbg.contains("ObsWebsocketVersion") => {
            "Пояснение: несовместимая версия. Нужен OBS 28+ (встроенный obs-websocket v5); \
             протокол v4 не поддерживается."
        }
        _ => "Пояснение: неизвестная ошибка подключения.",
    }
}
