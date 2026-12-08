//! Адаптер Discord: держит RPC-соединение, авторизуется, следит за голосовым состоянием.

use std::time::Duration;

use super::oauth::{self, TokenSet};
use super::rpc::{Incoming, RpcClient, RpcError};
use crate::adapters::{AdapterIo, Backoff, StatusSource, Wake, wait};
use crate::i18n::{Strings, tr};
use crate::secrets::{self, keys};
use crate::state::{Mic, OffReason, SourceState};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub enum DiscordCommand {
    /// Запустить OAuth-авторизацию (по явному действию пользователя).
    Authorize,
    /// Забыть токен.
    Logout,
    /// Переподключиться (и проверить соединение).
    Reconnect,
    /// Переключить мут (клик по значку в оверлее). Нужен scope `rpc.voice.write`.
    ToggleMute,
    /// Переключить звук (наушники), как кнопка в Discord. Нужен scope `rpc.voice.write`.
    ToggleDeafen,
}

pub struct DiscordAdapter;

/// Чем закончилась сессия.
enum End {
    /// Переподключиться сразу (смена настроек, команда).
    Restart,
    /// Подождать перед повтором (Discord не запущен, ошибка).
    Retry,
    /// Ждать действия пользователя/смены настроек (нет авторизации, нет прав).
    WaitUser,
    Shutdown,
}

const REQ_TIMEOUT: Duration = Duration::from_secs(5);

impl StatusSource for DiscordAdapter {
    type Command = DiscordCommand;

    async fn run(self, mut io: AdapterIo<DiscordCommand>) {
        let mut backoff = Backoff::new();
        // Если пользователь нажал «Авторизовать», когда соединения не было — выполним после подключения.
        let mut pending_authorize = false;
        loop {
            let cfg = io.cfg();
            let end = if !cfg.discord.enabled {
                io.update(|r| {
                    *r = crate::adapters::Report {
                        state: SourceState::Disabled,
                        ..Default::default()
                    }
                });
                End::WaitUser
            } else if !valid_client_id(&cfg.discord.client_id) {
                io.set_state(SourceState::NotConfigured);
                End::WaitUser
            } else {
                session(&mut io, &mut backoff, &mut pending_authorize).await
            };

            let delay = match end {
                End::Shutdown => return,
                End::Restart => continue,
                End::Retry if io.cfg().discord.auto_reconnect => Some(backoff.next_delay()),
                End::Retry | End::WaitUser => None,
            };
            loop {
                match wait(&mut io, delay).await {
                    Wake::Shutdown => return,
                    Wake::Command(DiscordCommand::Authorize) => {
                        pending_authorize = true;
                        backoff.reset();
                        break;
                    }
                    Wake::Command(DiscordCommand::Logout) => {
                        let _ = secrets::delete(keys::DISCORD_TOKEN);
                        break;
                    }
                    Wake::Command(DiscordCommand::Reconnect) => {
                        backoff.reset();
                        break;
                    }
                    // Нет соединения — переключать нечего.
                    Wake::Command(DiscordCommand::ToggleMute | DiscordCommand::ToggleDeafen) => {}
                    Wake::Timer => break,
                    Wake::ConfigChanged => {
                        // Пересоздаём сессию только при изменении настроек Discord.
                        if io.cfg().discord != cfg.discord || io.cfg().language != cfg.language {
                            backoff.reset();
                            break;
                        }
                    }
                }
            }
        }
    }
}

pub fn valid_client_id(id: &str) -> bool {
    (15..=22).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit())
}

async fn session(io: &mut AdapterIo<DiscordCommand>, backoff: &mut Backoff, pending_authorize: &mut bool) -> End {
    let cfg = io.cfg();
    let t = tr(cfg.language);
    let client_id = cfg.discord.client_id.clone();

    if matches!(io.report.borrow().state, SourceState::Unknown) {
        io.set_state(SourceState::Connecting);
    }
    let (client, mut events) = match RpcClient::connect(&client_id).await {
        Ok(c) => c,
        Err(RpcError::NotRunning) => {
            io.update(|r| r.detail.clear());
            // Если связь только что была — оставляем «потеряна» (с таймером до «Недоступно»).
            return lost_or_retry(io);
        }
        Err(e @ RpcError::Closed { code: 4000, .. }) => {
            fail(io, SourceState::Error(t.discord_bad_client_id.into()), &e);
            return End::WaitUser;
        }
        Err(e) => {
            fail(io, SourceState::Error(e.to_string()), &e);
            return End::Retry;
        }
    };
    let my_id = client.ready["user"]["id"].as_str().unwrap_or_default().to_string();
    io.update(|r| {
        r.info = format!(
            "Discord RPC v{} · pipe {} · {}",
            client.ready["v"],
            client.pipe_index,
            client.ready["user"]["username"].as_str().unwrap_or("?")
        )
    });
    tracing::info!("Discord: подключено к discord-ipc-{}", client.pipe_index);

    // --- Авторизация ---
    // Явный запрос авторизации заменяет старый токен (например, если не хватало прав).
    let mut token = if *pending_authorize { None } else { load_token() };
    let can_write;
    loop {
        if token.is_none() && *pending_authorize {
            *pending_authorize = false;
            match authorize(io, &client, &client_id, t).await {
                Ok(tk) => token = Some(tk),
                Err(AuthErr::Closed) => return lost_or_retry(io),
                Err(AuthErr::Fatal(msg)) => {
                    io.update(|r| {
                        r.state = SourceState::AccessDenied(msg.clone());
                        r.last_error = Some(msg);
                        r.activity = None;
                    });
                    return End::WaitUser;
                }
            }
        }
        let Some(tk) = token.take() else {
            io.update(|r| {
                r.state = SourceState::AuthRequired;
                r.activity = None;
            });
            // Ждём команду «Авторизовать», при этом следим, не закрылся ли Discord.
            loop {
                tokio::select! {
                    msg = events.recv() => if let Some(Incoming::Closed(_)) | None = msg { return lost_or_retry(io) },
                    w = wait(io, None) => match w {
                        Wake::Command(DiscordCommand::Authorize) => { *pending_authorize = true; break }
                        Wake::Command(DiscordCommand::Reconnect) => return End::Restart,
                        Wake::Command(DiscordCommand::Logout | DiscordCommand::ToggleMute | DiscordCommand::ToggleDeafen)
                        | Wake::Timer => {}
                        Wake::ConfigChanged => if io.cfg().discord != cfg.discord { return End::Restart },
                        Wake::Shutdown => return End::Shutdown,
                    }
                }
            }
            continue;
        };

        let tk = match ensure_fresh(&client_id, tk).await {
            Ok(tk) => tk,
            Err(e) => {
                tracing::warn!("Discord: не удалось обновить токен: {e:#}");
                let _ = secrets::delete(keys::DISCORD_TOKEN);
                io.update(|r| r.last_error = Some(format!("refresh: {e:#}")));
                continue;
            }
        };
        match client
            .request(
                "AUTHENTICATE",
                json!({ "access_token": tk.access_token }),
                None,
                REQ_TIMEOUT,
            )
            .await
        {
            Ok(auth) => {
                let has_voice = auth["scopes"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|s| s == "rpc.voice.read"));
                if !has_voice {
                    let msg = t.discord_no_scope.to_string();
                    io.update(|r| {
                        r.state = SourceState::AccessDenied(msg.clone());
                        r.last_error = Some(msg);
                    });
                    return End::WaitUser;
                }
                can_write = auth["scopes"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|s| s == "rpc.voice.write"));
                break;
            }
            Err(RpcError::Api { code, message }) => {
                tracing::warn!("Discord: AUTHENTICATE отклонён ({code}: {message})");
                let _ = secrets::delete(keys::DISCORD_TOKEN);
                io.update(|r| r.last_error = Some(format!("AUTHENTICATE {code}: {message}")));
                // Токен недействителен — нужна повторная авторизация пользователем.
                continue;
            }
            Err(e) => {
                io.update(|r| r.last_error = Some(e.to_string()));
                return lost_or_retry(io);
            }
        }
    }

    // --- Подписки и начальное состояние ---
    for evt in [
        "VOICE_SETTINGS_UPDATE",
        "VOICE_CHANNEL_SELECT",
        "VOICE_CONNECTION_STATUS",
    ] {
        if let Err(e) = client.subscribe(evt, json!({})).await {
            io.update(|r| r.last_error = Some(format!("SUBSCRIBE {evt}: {e}")));
            return lost_or_retry(io);
        }
    }
    let mut voice = Voice::default();
    match client.request("GET_VOICE_SETTINGS", json!({}), None, REQ_TIMEOUT).await {
        Ok(v) => voice.apply_settings(&v),
        Err(e) => {
            io.update(|r| r.last_error = Some(format!("GET_VOICE_SETTINGS: {e}")));
            return lost_or_retry(io);
        }
    }
    let mut channel_sub: Option<String> = None;
    refresh_channel(&client, &mut voice, &mut channel_sub, &my_id, t).await;
    backoff.reset();
    publish(io, &voice, t);
    tracing::info!("Discord: авторизовано, слежу за голосовым состоянием");

    // --- Основной цикл ---
    let mut heartbeat = tokio::time::interval(Duration::from_millis(cfg.refresh_interval_ms));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            msg = events.recv() => match msg {
                Some(Incoming::Event { evt, data }) => {
                    match evt.as_str() {
                        "VOICE_SETTINGS_UPDATE" => voice.apply_settings(&data),
                        "VOICE_CHANNEL_SELECT" => {
                            refresh_channel(&client, &mut voice, &mut channel_sub, &my_id, t).await;
                        }
                        "VOICE_STATE_UPDATE" if data["user"]["id"] == my_id.as_str() => {
                            voice.apply_voice_state(&data["voice_state"]);
                        }
                        _ => {}
                    }
                    publish(io, &voice, t);
                }
                Some(Incoming::Closed(e)) => {
                    tracing::info!("Discord: соединение закрыто: {e}");
                    return lost_or_retry(io);
                }
                None => return lost_or_retry(io),
            },
            _ = heartbeat.tick() => {
                // Проверка «живости» и защита от пропущенных событий.
                match client.request("GET_VOICE_SETTINGS", json!({}), None, REQ_TIMEOUT).await {
                    Ok(v) => { voice.apply_settings(&v); publish(io, &voice, t); }
                    Err(e) => {
                        tracing::warn!("Discord: heartbeat не прошёл: {e}");
                        io.update(|r| r.last_error = Some(format!("heartbeat: {e}")));
                        return lost_or_retry(io);
                    }
                }
            }
            w = wait(io, None) => match w {
                Wake::Command(DiscordCommand::Reconnect) => return End::Restart,
                Wake::Command(DiscordCommand::Logout) => {
                    let _ = secrets::delete(keys::DISCORD_TOKEN);
                    return End::Restart;
                }
                Wake::Command(cmd @ (DiscordCommand::ToggleMute | DiscordCommand::ToggleDeafen)) => {
                    if !can_write {
                        notice(io, t.discord_need_write.to_string());
                        continue;
                    }
                    let args = voice.toggle_args(matches!(cmd, DiscordCommand::ToggleDeafen));
                    match client.request("SET_VOICE_SETTINGS", args, None, REQ_TIMEOUT).await {
                        Ok(v) => {
                            tracing::info!("Discord: {cmd:?} по клику пользователя");
                            voice.apply_settings(&v);
                            publish(io, &voice, t);
                        }
                        Err(e @ (RpcError::Io(_) | RpcError::Closed { .. })) => {
                            io.update(|r| r.last_error = Some(format!("SET_VOICE_SETTINGS: {e}")));
                            return lost_or_retry(io);
                        }
                        Err(e) => {
                            tracing::warn!("Discord: SET_VOICE_SETTINGS: {e}");
                            notice(io, format!("{}: {e}", t.toggle_failed));
                        }
                    }
                }
                Wake::Command(DiscordCommand::Authorize) | Wake::Timer => {}
                Wake::ConfigChanged => {
                    let new = io.cfg();
                    if new.discord != cfg.discord || new.refresh_interval_ms != cfg.refresh_interval_ms
                        || new.language != cfg.language {
                        return End::Restart;
                    }
                }
                Wake::Shutdown => return End::Shutdown,
            }
        }
    }
}

/// Связь оборвалась: если до этого всё работало — «потеряна», иначе — «не запущен» и т.п.
fn lost_or_retry(io: &AdapterIo<DiscordCommand>) -> End {
    let was_live = matches!(
        io.report.borrow().state,
        SourceState::Live(_) | SourceState::NoVoice(_) | SourceState::ConnectionLost { .. }
    );
    if was_live {
        io.set_lost();
    } else {
        io.set_state(SourceState::NotRunning);
    }
    io.update(|r| r.activity = None);
    End::Retry
}

/// Короткое сообщение в оверлее (и в диагностике).
fn notice(io: &AdapterIo<DiscordCommand>, msg: String) {
    io.update(|r| {
        r.last_error = Some(msg.clone());
        r.notice = Some((msg, std::time::Instant::now()));
    });
}

fn fail(io: &AdapterIo<DiscordCommand>, state: SourceState, e: &RpcError) {
    let msg = match e.hint() {
        Some(h) => format!("{e} — {h}"),
        None => e.to_string(),
    };
    tracing::warn!("Discord: {msg}");
    io.update(|r| {
        r.state = state;
        r.last_error = Some(msg);
        r.activity = None;
    });
}

enum AuthErr {
    Closed,
    Fatal(String),
}

async fn authorize(
    io: &AdapterIo<DiscordCommand>,
    client: &RpcClient,
    client_id: &str,
    t: &Strings,
) -> Result<TokenSet, AuthErr> {
    let secret = match secrets::load(keys::DISCORD_CLIENT_SECRET) {
        Ok(Some(s)) => s,
        _ => return Err(AuthErr::Fatal(t.discord_need_secret.into())),
    };
    io.update(|r| r.activity = Some(t.discord_wait_approve.into()));
    let scopes = oauth::scopes(io.cfg().overlay.click_to_toggle);
    tracing::info!("Discord: запрос AUTHORIZE (scope: {scopes:?})");
    let res = client
        .request(
            "AUTHORIZE",
            json!({ "client_id": client_id, "scopes": scopes }),
            None,
            Duration::from_secs(300),
        )
        .await;
    let code = match res {
        Ok(v) => v["code"].as_str().unwrap_or_default().to_string(),
        Err(RpcError::Io(_)) | Err(RpcError::Closed { .. }) => return Err(AuthErr::Closed),
        Err(e) => {
            tracing::warn!("Discord: AUTHORIZE не удался: {e}");
            // Всегда показываем исходный ответ Discord — по нему видна настоящая причина.
            let detail = match &e {
                RpcError::Api { code, message } => format!("Discord {code}: {message}"),
                other => other.to_string(),
            };
            let msg = if matches!(e, RpcError::Api { code: 5000, .. }) {
                // Discord показывает окно подтверждения любому аккаунту, а право rpc.voice.read
                // проверяет уже после нажатия «Authorise»: аккаунт должен быть владельцем или тестером.
                let account = client.ready["user"]["username"].as_str().unwrap_or("?");
                format!(
                    "{} ({detail}).
{}",
                    t.discord_denied,
                    t.discord_oauth_hint.replace("{account}", account)
                )
            } else {
                format!("{}: {detail}", t.discord_denied)
            };
            return Err(AuthErr::Fatal(msg));
        }
    };
    io.update(|r| r.activity = Some(t.discord_exchanging.into()));
    let mut result = oauth::exchange_code(client_id, &secret, &code, None).await;
    if result.is_err() {
        // Некоторые конфигурации приложения требуют redirect_uri.
        if let Ok(tk) = oauth::exchange_code(client_id, &secret, &code, Some("http://localhost")).await {
            result = Ok(tk);
        }
    }
    io.update(|r| r.activity = None);
    match result {
        Ok(tk) => {
            if let Err(e) = save_token(&tk) {
                tracing::error!("Discord: не удалось сохранить токен: {e:#}");
            }
            tracing::info!("Discord: авторизация успешна");
            Ok(tk)
        }
        Err(e) => {
            tracing::warn!("Discord: обмен кода не удался: {e:#}");
            Err(AuthErr::Fatal(format!("{}: {e:#}", t.discord_exchange_failed)))
        }
    }
}

/// Обновить токен заранее, если он скоро истечёт.
async fn ensure_fresh(client_id: &str, tk: TokenSet) -> anyhow::Result<TokenSet> {
    if !tk.expires_within(24 * 3600) {
        return Ok(tk);
    }
    let secret = secrets::load(keys::DISCORD_CLIENT_SECRET)?.ok_or_else(|| anyhow::anyhow!("нет Client Secret"))?;
    let new = oauth::refresh(client_id, &secret, &tk.refresh_token).await?;
    save_token(&new)?;
    tracing::info!("Discord: токен обновлён");
    Ok(new)
}

fn load_token() -> Option<TokenSet> {
    secrets::load(keys::DISCORD_TOKEN)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn save_token(t: &TokenSet) -> anyhow::Result<()> {
    secrets::store(keys::DISCORD_TOKEN, &serde_json::to_string(t)?)
}

/// Текущее голосовое состояние пользователя.
#[derive(Default, Debug)]
struct Voice {
    self_mute: bool,
    self_deaf: bool,
    ptt: bool,
    channel: Option<String>,
    in_voice: bool,
    server_mute: bool,
    suppress: bool,
    /// Был ли выключен микрофон до отключения звука: после включения звука он возвращается в это состояние.
    mute_before_deaf: bool,
}

impl Voice {
    fn apply_settings(&mut self, v: &Value) {
        let (was_deaf, old_mute) = (self.self_deaf, self.self_mute);
        if let Some(m) = v["mute"].as_bool() {
            self.self_mute = m;
        }
        if let Some(d) = v["deaf"].as_bool() {
            self.self_deaf = d;
        }
        if self.self_deaf && !was_deaf {
            self.mute_before_deaf = old_mute;
        }
        if let Some(mode) = v["mode"]["type"].as_str() {
            self.ptt = mode == "PUSH_TO_TALK";
        }
    }

    /// Аргументы SET_VOICE_SETTINGS для клика по кнопке — по той же логике, что кнопки Discord:
    /// - наушники: выключить звук (микрофон выключается вместе с ним) или включить звук,
    ///   вернув микрофону состояние, которое было до выключения звука;
    /// - микрофон при выключенном звуке включает и звук, и микрофон; иначе просто переключает мут.
    fn toggle_args(&self, deafen_button: bool) -> Value {
        match (deafen_button, self.self_deaf) {
            (true, false) => json!({ "deaf": true }),
            (true, true) => json!({ "deaf": false, "mute": self.mute_before_deaf }),
            (false, true) => json!({ "deaf": false, "mute": false }),
            (false, false) => json!({ "mute": !self.self_mute }),
        }
    }

    fn apply_voice_state(&mut self, s: &Value) {
        self.server_mute = s["mute"].as_bool().unwrap_or(false);
        self.suppress = s["suppress"].as_bool().unwrap_or(false);
    }

    fn mic(&self) -> Mic {
        if self.self_deaf {
            Mic::Off(OffReason::Deafened)
        } else if self.self_mute {
            Mic::Off(OffReason::Muted)
        } else if self.in_voice && (self.server_mute || self.suppress) {
            Mic::Off(OffReason::ServerMuted)
        } else if self.ptt {
            Mic::PushToTalk
        } else {
            Mic::On
        }
    }
}

fn publish(io: &AdapterIo<DiscordCommand>, v: &Voice, _t: &Strings) {
    let state = if v.in_voice {
        SourceState::Live(v.mic())
    } else {
        SourceState::NoVoice(v.mic())
    };
    let detail = v.channel.clone().unwrap_or_default();
    io.update(|r| {
        r.state = state;
        r.detail = detail;
        r.activity = None;
    });
}

/// Перечитать текущий голосовой канал и переподписаться на VOICE_STATE_UPDATE.
async fn refresh_channel(client: &RpcClient, voice: &mut Voice, sub: &mut Option<String>, my_id: &str, t: &Strings) {
    let ch = client
        .request("GET_SELECTED_VOICE_CHANNEL", json!({}), None, REQ_TIMEOUT)
        .await
        .unwrap_or(Value::Null);
    let new_id = ch["id"].as_str().map(str::to_owned);

    if *sub != new_id {
        if let Some(old) = sub.take() {
            let _ = client
                .request(
                    "UNSUBSCRIBE",
                    json!({ "channel_id": old }),
                    Some("VOICE_STATE_UPDATE"),
                    REQ_TIMEOUT,
                )
                .await;
        }
        if let Some(id) = &new_id
            && client
                .subscribe("VOICE_STATE_UPDATE", json!({ "channel_id": id }))
                .await
                .is_ok()
        {
            *sub = Some(id.clone());
        }
    }

    voice.in_voice = new_id.is_some();
    voice.server_mute = false;
    voice.suppress = false;
    voice.channel = None;
    if new_id.is_some() {
        let name = ch["name"].as_str().unwrap_or_default();
        voice.channel = Some(match ch["type"].as_i64() {
            Some(1) => t.discord_dm.to_string(),
            Some(3) if name.is_empty() => t.discord_group.to_string(),
            _ => name.to_string(),
        });
        if let Some(me) = ch["voice_states"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["user"]["id"] == my_id))
        {
            voice.apply_voice_state(&me["voice_state"]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(mute: bool, deaf: bool) -> Voice {
        let mut v = Voice::default();
        v.apply_settings(&json!({ "mute": mute, "deaf": false }));
        if deaf {
            // Discord сообщает mute=true, пока звук выключен.
            v.apply_settings(&json!({ "mute": true, "deaf": true }));
        }
        v
    }

    #[test]
    fn deafen_button_like_discord() {
        assert_eq!(voice(false, false).toggle_args(true), json!({ "deaf": true }));
        // Звук включается — микрофон возвращается к состоянию до выключения звука.
        assert_eq!(
            voice(false, true).toggle_args(true),
            json!({ "deaf": false, "mute": false })
        );
        assert_eq!(
            voice(true, true).toggle_args(true),
            json!({ "deaf": false, "mute": true })
        );
    }

    #[test]
    fn mic_button_like_discord() {
        assert_eq!(voice(false, false).toggle_args(false), json!({ "mute": true }));
        assert_eq!(voice(true, false).toggle_args(false), json!({ "mute": false }));
        // Микрофон при выключенном звуке включает и звук, и микрофон.
        assert_eq!(
            voice(true, true).toggle_args(false),
            json!({ "deaf": false, "mute": false })
        );
    }
}
