//! Общая инфраструктура адаптеров (источников статуса) и система переподключения.
//!
//! Адаптер — это асинхронная задача, которая читает настройки из `watch`,
//! принимает команды из `mpsc` и публикует [`Report`]. Интерфейс не знает,
//! как именно адаптер получает данные, поэтому источник можно заменить,
//! не трогая UI (например, другой способ получения статуса Discord).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};

use crate::config::Config;
use crate::state::SourceState;

/// Аудиоисточник OBS для выбора в настройках.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsInput {
    pub name: String,
    pub uuid: String,
    pub kind: String,
}

/// То, что адаптер сообщает интерфейсу.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub state: SourceState,
    /// Пояснение к состоянию (канал Discord, имя источника OBS, ...).
    pub detail: String,
    /// Диагностика: версии, пользователь и т.п. Без секретов.
    pub info: String,
    /// Последняя ошибка (для диагностики). Без секретов.
    pub last_error: Option<String>,
    /// Текущее действие, требующее внимания пользователя.
    pub activity: Option<String>,
    /// Только OBS: список аудиоисточников.
    pub inputs: Vec<ObsInput>,
    /// Короткое сообщение для оверлея (например, почему не удалось переключить мут) и когда оно появилось.
    pub notice: Option<(String, std::time::Instant)>,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            state: SourceState::Unknown,
            detail: String::new(),
            info: String::new(),
            last_error: None,
            activity: None,
            inputs: Vec::new(),
            notice: None,
        }
    }
}

/// Каналы связи адаптера с остальным приложением.
pub struct AdapterIo<C> {
    pub config: watch::Receiver<Config>,
    pub report: watch::Sender<Report>,
    pub commands: mpsc::UnboundedReceiver<C>,
    /// Разбудить интерфейс (перерисовка).
    pub notify: Arc<dyn Fn() + Send + Sync>,
}

impl<C> AdapterIo<C> {
    pub fn cfg(&self) -> Config {
        self.config.borrow().clone()
    }

    /// Изменить отчёт и разбудить UI, если что-то поменялось.
    pub fn update(&self, f: impl FnOnce(&mut Report)) {
        let changed = self.report.send_if_modified(|r| {
            let before = r.clone();
            f(r);
            *r != before
        });
        if changed {
            (self.notify)();
        }
    }

    pub fn set_state(&self, state: SourceState) {
        self.update(|r| r.state = state);
    }

    /// Пометить потерю связи, сохранив момент первой потери.
    pub fn set_lost(&self) {
        self.update(|r| {
            if !matches!(r.state, SourceState::ConnectionLost { .. }) {
                r.state = SourceState::ConnectionLost {
                    since: std::time::Instant::now(),
                };
            }
        });
    }
}

/// Источник статуса (Discord, OBS или любая будущая замена).
pub trait StatusSource: Send + 'static {
    type Command: Send + 'static;
    fn run(self, io: AdapterIo<Self::Command>) -> impl Future<Output = ()> + Send;
}

/// Что прервало ожидание.
pub enum Wake<C> {
    Timer,
    ConfigChanged,
    Command(C),
    /// Отправители закрыты — приложение завершается.
    Shutdown,
}

/// Подождать `delay` (или бесконечно, если `None`), но проснуться раньше
/// при смене настроек или команде.
pub async fn wait<C>(io: &mut AdapterIo<C>, delay: Option<Duration>) -> Wake<C> {
    let timer = async {
        match delay {
            Some(d) => tokio::time::sleep(d).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = timer => Wake::Timer,
        r = io.config.changed() => if r.is_ok() { Wake::ConfigChanged } else { Wake::Shutdown },
        c = io.commands.recv() => match c { Some(c) => Wake::Command(c), None => Wake::Shutdown },
    }
}

/// Экспоненциальная задержка переподключения: 1, 2, 4, 5, 5, ... секунд.
/// Соединения локальные, поэтому максимум небольшой — состояние восстановится быстро.
pub struct Backoff {
    attempt: u32,
}

impl Backoff {
    pub fn new() -> Self {
        Self { attempt: 0 }
    }
    pub fn reset(&mut self) {
        self.attempt = 0;
    }
    pub fn next_delay(&mut self) -> Duration {
        let secs = (1u64 << self.attempt.min(3)).min(5);
        self.attempt = self.attempt.saturating_add(1);
        Duration::from_secs(secs)
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

/// Запущенный адаптер: приём отчётов и отправка команд.
pub struct AdapterHandle<C> {
    pub report: watch::Receiver<Report>,
    pub commands: mpsc::UnboundedSender<C>,
}

impl<C> AdapterHandle<C> {
    pub fn send(&self, c: C) {
        let _ = self.commands.send(c);
    }
}

pub fn spawn<S: StatusSource>(
    rt: &tokio::runtime::Handle,
    source: S,
    config: watch::Receiver<Config>,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> AdapterHandle<S::Command> {
    let (report_tx, report_rx) = watch::channel(Report::default());
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let io = AdapterIo {
        config,
        report: report_tx,
        commands: cmd_rx,
        notify,
    };
    rt.spawn(source.run(io));
    AdapterHandle {
        report: report_rx,
        commands: cmd_tx,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn backoff_is_bounded() {
        let mut b = super::Backoff::new();
        let d: Vec<u64> = (0..6).map(|_| b.next_delay().as_secs()).collect();
        assert_eq!(d, vec![1, 2, 4, 5, 5, 5]);
        b.reset();
        assert_eq!(b.next_delay().as_secs(), 1);
    }
}
