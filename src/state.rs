//! Модели состояний. Каждое «почему не знаем» — отдельный вариант,
//! чтобы не смешивать «выключен», «нет связи», «нет прав» и т.д.

use std::time::Instant;

/// Состояние микрофона, когда связь с источником есть.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mic {
    /// Звук может передаваться (голосовая активация / источник не замьючен).
    On,
    /// Discord в режиме Push-to-Talk: звук идёт только при нажатой клавише.
    PushToTalk,
    /// Микрофон выключен.
    Off(OffReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffReason {
    /// Self-mute в Discord / mute источника в OBS.
    Muted,
    /// В Discord включено «отключить звук» (deafen) — микрофон тоже выключен.
    Deafened,
    /// Микрофон заглушён модератором сервера (или suppress на трибуне).
    ServerMuted,
    /// OBS: источник не активен (не участвует в текущем выводе).
    Inactive,
}

/// Дополнительная информация Discord.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscordVoice {
    /// Подключён ли пользователь к голосовому каналу / звонку.
    pub in_voice: bool,
    /// Название канала или тип звонка — для подсказки.
    pub channel: Option<String>,
}

/// Полное состояние одного источника (Discord или OBS).
#[derive(Debug, Clone, PartialEq)]
pub enum SourceState {
    /// Ещё не проверяли (старт приложения).
    Unknown,
    /// Интеграция выключена в настройках.
    Disabled,
    /// Не хватает настроек (например, не указан Client ID).
    NotConfigured,
    /// Приложение (Discord/OBS) не запущено.
    NotRunning,
    /// Подключение в процессе.
    Connecting,
    /// Связь была, но потеряна; идёт переподключение.
    ConnectionLost { since: Instant },
    /// Нужна авторизация (Discord: нажать «Авторизовать»).
    AuthRequired,
    /// Доступ запрещён: Discord не выдал права / неверный пароль OBS.
    AccessDenied(String),
    /// Несовместимая версия (например, OBS WebSocket v4).
    Incompatible(String),
    /// OBS: выбранный источник не найден.
    SourceMissing(String),
    /// Discord: подключены, но пользователь не в голосовом канале.
    /// Внутри — состояние self-mute, чтобы его тоже было видно.
    NoVoice(Mic),
    /// Связь есть, состояние известно.
    Live(Mic),
    /// Прочая ошибка.
    Error(String),
}

impl SourceState {
    /// Передаётся ли звук прямо сейчас (или может передаваться).
    pub fn transmitting(&self) -> Transmit {
        match self {
            SourceState::Live(Mic::On) => Transmit::Yes,
            SourceState::Live(Mic::PushToTalk) => Transmit::Maybe,
            SourceState::Live(Mic::Off(_)) | SourceState::NoVoice(_) | SourceState::SourceMissing(_) => Transmit::No,
            SourceState::Disabled => Transmit::Ignored,
            _ => Transmit::Unknown,
        }
    }

    /// Как включён микрофон в самом приложении — для поиска конфликта.
    /// В отличие от [`Self::transmitting`], Discord вне голосового канала оценивается по своему
    /// переключателю микрофона: «включён в обоих приложениях» — это не конфликт, даже если
    /// в Discord сейчас нет звонка.
    pub fn mic_setting(&self) -> Transmit {
        match self {
            SourceState::NoVoice(m) => SourceState::Live(*m).transmitting(),
            s => s.transmitting(),
        }
    }

    /// Состояние «недоступно» (серый цвет) — после тайм-аута потери связи и т.п.
    pub fn is_unavailable(&self, lost_timeout: std::time::Duration) -> bool {
        match self {
            SourceState::ConnectionLost { since } => since.elapsed() >= lost_timeout,
            s => matches!(s.transmitting(), Transmit::Unknown),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transmit {
    Yes,
    /// PTT: только при нажатой клавише.
    Maybe,
    No,
    /// Состояние неизвестно (нет связи, нет прав, ...).
    Unknown,
    /// Источник выключен в настройках и не учитывается.
    Ignored,
}

/// Итоговое состояние по двум источникам.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summary {
    /// Выключено везде, где проверяем.
    AllOff,
    /// Хотя бы где-то включено — требует внимания.
    SomeOn,
    /// Нигде не включено, но где-то PTT.
    PttOnly,
    /// Хотя бы один источник недоступен, а остальные выключены.
    Unknown,
    /// Обе интеграции отключены.
    Nothing,
}

pub fn summarize(discord: Transmit, obs: Transmit) -> Summary {
    use Transmit::*;
    let all = [discord, obs];
    if all.contains(&Yes) {
        Summary::SomeOn
    } else if all.contains(&Unknown) {
        Summary::Unknown
    } else if all.contains(&Maybe) {
        Summary::PttOnly
    } else if all.iter().all(|t| *t == Ignored) {
        Summary::Nothing
    } else {
        Summary::AllOff
    }
}

/// Конфликт: в одном приложении звук идёт, в другом — нет.
pub fn is_conflict(discord: Transmit, obs: Transmit) -> bool {
    use Transmit::*;
    matches!((discord, obs), (Yes | Maybe, No) | (No, Yes | Maybe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_rules() {
        use Transmit::*;
        assert_eq!(summarize(Yes, No), Summary::SomeOn);
        assert_eq!(summarize(Yes, Unknown), Summary::SomeOn);
        assert_eq!(summarize(No, Unknown), Summary::Unknown);
        assert_eq!(summarize(Maybe, No), Summary::PttOnly);
        assert_eq!(summarize(No, No), Summary::AllOff);
        assert_eq!(summarize(No, Ignored), Summary::AllOff);
        assert_eq!(summarize(Ignored, Ignored), Summary::Nothing);
        assert!(is_conflict(Yes, No));
        assert!(!is_conflict(Yes, Unknown));
        assert!(!is_conflict(No, No));
    }

    #[test]
    fn mic_on_outside_voice_is_not_a_conflict() {
        let discord = SourceState::NoVoice(Mic::On);
        let obs = SourceState::Live(Mic::On);
        assert_eq!(discord.transmitting(), Transmit::No);
        assert!(!is_conflict(discord.mic_setting(), obs.mic_setting()));
        let muted = SourceState::NoVoice(Mic::Off(OffReason::Muted));
        assert!(is_conflict(muted.mic_setting(), obs.mic_setting()));
    }

    #[test]
    fn lost_becomes_unavailable_after_timeout() {
        let s = SourceState::ConnectionLost {
            since: Instant::now() - std::time::Duration::from_secs(10),
        };
        assert!(s.is_unavailable(std::time::Duration::from_secs(5)));
        assert!(!s.is_unavailable(std::time::Duration::from_secs(30)));
    }
}
