//! Адаптер OBS: официальный obs-websocket v5 (встроен в OBS 28+).

use std::time::Duration;

use futures_util::{StreamExt, pin_mut};
use obws::Client;
use obws::events::Event;
use obws::requests::inputs::InputId;
use obws::requests::sources::SourceId;
use uuid::Uuid;

use crate::adapters::{AdapterIo, Backoff, ObsInput, Report, StatusSource, Wake, wait};
use crate::config::{Config, ObsConfig};
use crate::i18n::{Strings, tr};
use crate::secrets::{self, keys};
use crate::state::{Mic, OffReason, SourceState};

#[derive(Debug, Clone)]
pub enum ObsCommand {
    /// Переподключиться (после смены пароля или для проверки).
    Reconnect,
    /// Перечитать список источников.
    RefreshInputs,
    /// Переключить мут выбранного источника (клик по значку в оверлее).
    ToggleMute,
}

pub struct ObsAdapter;

enum End {
    Restart,
    Retry,
    WaitUser,
    Shutdown,
}

const REQ_TIMEOUT: Duration = Duration::from_secs(4);

impl StatusSource for ObsAdapter {
    type Command = ObsCommand;

    async fn run(self, mut io: AdapterIo<ObsCommand>) {
        let mut backoff = Backoff::new();
        loop {
            let cfg = io.cfg();
            let end = if !cfg.obs.enabled {
                io.update(|r| {
                    *r = Report {
                        state: SourceState::Disabled,
                        ..Default::default()
                    }
                });
                End::WaitUser
            } else {
                session(&mut io, &mut backoff).await
            };
            let delay = match end {
                End::Shutdown => return,
                End::Restart => continue,
                End::Retry if io.cfg().obs.auto_reconnect => Some(backoff.next_delay()),
                End::Retry | End::WaitUser => None,
            };
            loop {
                match wait(&mut io, delay).await {
                    Wake::Shutdown => return,
                    // Нет соединения — переключать нечего.
                    Wake::Command(ObsCommand::ToggleMute) => {}
                    Wake::Command(_) => {
                        backoff.reset();
                        break;
                    }
                    Wake::Timer => break,
                    Wake::ConfigChanged => {
                        if connection_changed(&io.cfg(), &cfg) {
                            backoff.reset();
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn connection_changed(a: &Config, b: &Config) -> bool {
    let (x, y) = (&a.obs, &b.obs);
    x.enabled != y.enabled
        || x.host != y.host
        || x.port != y.port
        || x.auto_reconnect != y.auto_reconnect
        || a.language != b.language
        || a.refresh_interval_ms != b.refresh_interval_ms
}

/// Классификация ошибки подключения в понятное состояние.
fn classify(e: &obws::error::Error, t: &Strings) -> (SourceState, End) {
    use obws::error::Error;
    let dbg = format!("{e:?}");
    match e {
        Error::Connect(_) | Error::Timeout => (SourceState::NotRunning, End::Retry),
        _ if dbg.contains("CloseCode(4009)") => (SourceState::AccessDenied(t.obs_bad_password.into()), End::WaitUser),
        Error::ObsWebsocketVersion(..) | Error::ObsStudioVersion(..) | Error::RpcVersion { .. } => {
            (SourceState::Incompatible(t.obs_incompatible.into()), End::WaitUser)
        }
        _ if dbg.contains("NoHello") || dbg.contains("DeserializeMessage") => {
            (SourceState::Incompatible(t.obs_incompatible.into()), End::WaitUser)
        }
        _ => (SourceState::Error(e.to_string()), End::Retry),
    }
}

async fn session(io: &mut AdapterIo<ObsCommand>, backoff: &mut Backoff) -> End {
    let cfg = io.cfg();
    let t = tr(cfg.language);
    if matches!(io.report.borrow().state, SourceState::Unknown) {
        io.set_state(SourceState::Connecting);
    }
    let password = secrets::load(keys::OBS_PASSWORD)
        .ok()
        .flatten()
        .filter(|p| !p.is_empty());

    let connect = Client::connect(cfg.obs.host.as_str(), cfg.obs.port, password.as_deref());
    let client = match tokio::time::timeout(Duration::from_secs(5), connect).await {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => {
            let (state, end) = classify(&e, t);
            let lost = matches!(state, SourceState::NotRunning) && was_live(io);
            tracing::info!("OBS: не удалось подключиться: {e}");
            io.update(|r| {
                if lost {
                    if !matches!(r.state, SourceState::ConnectionLost { .. }) {
                        r.state = SourceState::ConnectionLost {
                            since: std::time::Instant::now(),
                        };
                    }
                } else {
                    r.state = state;
                }
                r.last_error = Some(e.to_string());
                r.inputs.clear();
            });
            return end;
        }
        Err(_) => {
            mark_lost(io);
            io.update(|r| r.last_error = Some("connect timeout".into()));
            return End::Retry;
        }
    };

    match client.general().version().await {
        Ok(v) => {
            let info = format!(
                "OBS {} · obs-websocket {} · rpc v{}",
                v.obs_studio_version, v.obs_web_socket_version, v.rpc_version
            );
            tracing::info!("OBS: подключено ({info})");
            io.update(|r| r.info = info);
        }
        Err(e) => {
            io.update(|r| r.last_error = Some(e.to_string()));
            mark_lost(io);
            return End::Retry;
        }
    }

    let events = match client.events() {
        Ok(ev) => ev,
        Err(e) => {
            io.update(|r| r.last_error = Some(e.to_string()));
            return End::Retry;
        }
    };
    pin_mut!(events);

    let mut tracker = Tracker { selected: None };
    if let Err(e) = tracker.reload(&client, io, &cfg.obs, t).await {
        io.update(|r| r.last_error = Some(e.to_string()));
        mark_lost(io);
        return End::Retry;
    }
    backoff.reset();

    let mut heartbeat = tokio::time::interval(Duration::from_millis(cfg.refresh_interval_ms));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut cur_obs_cfg = cfg.obs.clone();

    loop {
        tokio::select! {
            ev = events.next() => {
                let Some(ev) = ev else {
                    tracing::info!("OBS: соединение закрыто");
                    mark_lost(io);
                    return End::Retry;
                };
                let res = match ev {
                    Event::InputMuteStateChanged { id, .. }
                    | Event::InputActiveStateChanged { id, .. } if Some(id.uuid) == tracker.uuid() => {
                        tracker.poll(&client, io, t).await
                    }
                    Event::InputNameChanged { .. }
                    | Event::InputCreated { .. }
                    | Event::InputRemoved { .. }
                    | Event::CurrentSceneCollectionChanged { .. } => tracker.reload(&client, io, &cur_obs_cfg, t).await,
                    Event::CurrentProgramSceneChanged { .. }
                    | Event::SceneItemEnableStateChanged { .. }
                    | Event::SceneItemCreated { .. }
                    | Event::SceneItemRemoved { .. } => tracker.poll(&client, io, t).await,
                    Event::ExitStarted | Event::ServerStopping => {
                        tracing::info!("OBS: закрывается");
                        mark_lost(io);
                        return End::Retry;
                    }
                    _ => Ok(()),
                };
                if let Err(e) = res {
                    io.update(|r| r.last_error = Some(e.to_string()));
                    mark_lost(io);
                    return End::Retry;
                }
            }
            _ = heartbeat.tick() => {
                if let Err(e) = tracker.poll(&client, io, t).await {
                    tracing::warn!("OBS: heartbeat не прошёл: {e}");
                    io.update(|r| r.last_error = Some(format!("heartbeat: {e}")));
                    mark_lost(io);
                    return End::Retry;
                }
            }
            w = wait(io, None) => match w {
                Wake::Command(ObsCommand::Reconnect) => return End::Restart,
                Wake::Command(ObsCommand::ToggleMute) => {
                    if let Some(uuid) = tracker.uuid() {
                        match timed(client.inputs().toggle_mute(InputId::Uuid(uuid))).await {
                            Ok(muted) => tracing::info!("OBS: мут переключён пользователем (muted={muted})"),
                            Err(e) => {
                                tracing::warn!("OBS: не удалось переключить мут: {e}");
                                let msg = format!("{}: {e}", t.toggle_failed);
                                io.update(|r| {
                                    r.last_error = Some(msg.clone());
                                    r.notice = Some((msg, std::time::Instant::now()));
                                });
                            }
                        }
                        if tracker.poll(&client, io, t).await.is_err() {
                            mark_lost(io);
                            return End::Retry;
                        }
                    }
                }
                Wake::Command(ObsCommand::RefreshInputs) => {
                    if tracker.reload(&client, io, &cur_obs_cfg, t).await.is_err() {
                        mark_lost(io);
                        return End::Retry;
                    }
                }
                Wake::ConfigChanged => {
                    let new = io.cfg();
                    if connection_changed(&new, &cfg) {
                        return End::Restart;
                    }
                    if new.obs.input_uuid != cur_obs_cfg.input_uuid || new.obs.input_name != cur_obs_cfg.input_name {
                        cur_obs_cfg = new.obs.clone();
                        if tracker.reload(&client, io, &cur_obs_cfg, t).await.is_err() {
                            mark_lost(io);
                            return End::Retry;
                        }
                    }
                }
                Wake::Timer => {}
                Wake::Shutdown => return End::Shutdown,
            }
        }
    }
}

fn was_live(io: &AdapterIo<ObsCommand>) -> bool {
    matches!(
        io.report.borrow().state,
        SourceState::Live(_) | SourceState::SourceMissing(_) | SourceState::ConnectionLost { .. }
    )
}

fn mark_lost(io: &AdapterIo<ObsCommand>) {
    if was_live(io) {
        io.set_lost();
    } else {
        io.set_state(SourceState::NotRunning);
    }
}

/// Выбранный источник и его поиск.
struct Tracker {
    selected: Option<ObsInput>,
}

impl Tracker {
    fn uuid(&self) -> Option<Uuid> {
        self.selected.as_ref().and_then(|s| s.uuid.parse().ok())
    }

    /// Перечитать список аудиоисточников и найти выбранный.
    async fn reload(
        &mut self,
        client: &Client,
        io: &AdapterIo<ObsCommand>,
        obs: &ObsConfig,
        t: &Strings,
    ) -> obws::error::Result<()> {
        let all = timed(client.inputs().list(None)).await?;
        let mut audio = Vec::new();
        for inp in all {
            // Источники без аудио отвечают ошибкой на GetInputMute.
            if timed(client.inputs().muted(InputId::Uuid(inp.id.uuid))).await.is_ok() {
                audio.push(ObsInput {
                    name: inp.id.name,
                    uuid: inp.id.uuid.to_string(),
                    kind: inp.kind,
                });
            }
        }

        let selected = if obs.input_uuid.is_empty() && obs.input_name.is_empty() {
            // Автоматически: Mic/Aux из настроек звука OBS.
            let specials = timed(client.inputs().specials()).await?;
            specials.mic1.and_then(|m| audio.iter().find(|i| i.name == m).cloned())
        } else {
            audio
                .iter()
                .find(|i| !obs.input_uuid.is_empty() && i.uuid == obs.input_uuid)
                .or_else(|| audio.iter().find(|i| i.name == obs.input_name))
                .cloned()
        };
        self.selected = selected;
        io.update(|r| r.inputs = audio);
        self.poll(client, io, t).await
    }

    /// Прочитать mute/active выбранного источника.
    async fn poll(&self, client: &Client, io: &AdapterIo<ObsCommand>, t: &Strings) -> obws::error::Result<()> {
        let Some(sel) = &self.selected else {
            let cfg = io.cfg();
            let name = if cfg.obs.input_name.is_empty() {
                t.obs_auto_mic.to_string()
            } else {
                cfg.obs.input_name
            };
            // Проверяем, что соединение живо, даже когда источника нет.
            timed(client.general().version()).await?;
            io.update(|r| {
                r.state = SourceState::SourceMissing(name.clone());
                r.detail = name;
            });
            return Ok(());
        };
        let uuid: Uuid = sel.uuid.parse().unwrap_or_default();
        let muted = match timed(client.inputs().muted(InputId::Uuid(uuid))).await {
            Ok(m) => m,
            Err(obws::error::Error::Api { .. }) => {
                // Источник исчез между событиями.
                let name = sel.name.clone();
                io.update(|r| {
                    r.state = SourceState::SourceMissing(name.clone());
                    r.detail = name;
                });
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        // Если источник не участвует в выводе (например, в неактивной сцене) — звук не идёт.
        let active = timed(client.sources().active(SourceId::Uuid(uuid)))
            .await
            .map(|a| a.active)
            .unwrap_or(true);
        let mic = if muted {
            Mic::Off(OffReason::Muted)
        } else if !active {
            Mic::Off(OffReason::Inactive)
        } else {
            Mic::On
        };
        let name = sel.name.clone();
        io.update(|r| {
            r.state = SourceState::Live(mic);
            r.detail = name;
        });
        Ok(())
    }
}

async fn timed<T>(f: impl std::future::Future<Output = obws::error::Result<T>>) -> obws::error::Result<T> {
    tokio::time::timeout(REQ_TIMEOUT, f)
        .await
        .unwrap_or(Err(obws::error::Error::Timeout))
}
