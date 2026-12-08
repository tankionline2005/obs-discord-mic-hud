//! Хранилище настроек: `%APPDATA%\obs-discord-mic-hud\config.toml`.
//! Секреты (пароль OBS, Client Secret, токены) здесь НЕ хранятся — см. `secrets`.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::i18n::Lang;

pub const APP_DIR: &str = "obs-discord-mic-hud";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Lang,
    pub autostart: bool,
    pub overlay: OverlayConfig,
    pub discord: DiscordConfig,
    pub obs: ObsConfig,
    /// Интервал проверки «живости» соединений (heartbeat), мс.
    pub refresh_interval_ms: u64,
    /// Через сколько секунд после потери связи показывать «Недоступно».
    pub unavailable_timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayConfig {
    pub show_discord: bool,
    pub show_obs: bool,
    pub show_summary: bool,
    /// Текст состояния рядом со значком («Микрофон ВКЛ»). Без него оверлей минималистичнее.
    pub show_status_text: bool,
    /// Клик по значку микрофона переключает мут в соответствующем приложении.
    /// Для Discord требует scope `rpc.voice.write` (запрашивается, только когда включено).
    pub click_to_toggle: bool,
    /// Кнопка звука (наушники) Discord рядом с микрофоном, как в самом Discord.
    pub discord_sound_button: bool,
    /// С какой стороны от логотипа приложения стоят значки-кнопки.
    pub icons_side: IconSide,
    /// Пульсация рамки при конфликте (иначе рамка горит ровно).
    pub pulse_conflict: bool,
    /// Временно скрыт (через трей).
    pub hidden: bool,
    pub always_on_top: bool,
    /// Сквозное окно: не перехватывает клики.
    pub click_through: bool,
    /// Скрывать оверлей из захвата экрана (OBS, Discord, скриншоты).
    pub exclude_from_capture: bool,
    /// Подсвечивать конфликт состояний Discord/OBS.
    pub highlight_conflict: bool,
    /// Масштаб оверлея (1.0 = стандартный размер).
    pub scale: f32,
    /// Прозрачность фона 0..1.
    pub background_opacity: f32,
    /// Позиция левого верхнего угла в физических пикселях экрана.
    pub position: Option<[i32; 2]>,
    pub colors: Colors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    pub on: [u8; 3],
    pub off: [u8; 3],
    pub ptt: [u8; 3],
    pub unavailable: [u8; 3],
    pub background: [u8; 3],
    pub text: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordConfig {
    pub enabled: bool,
    /// Application ID (Client ID) из Discord Developer Portal. Не секрет.
    pub client_id: String,
    pub auto_reconnect: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    /// Версия протокола. Поддерживается только 5 (OBS 28+).
    pub protocol: u8,
    /// Выбранный источник. Пусто — автоматически Mic/Aux.
    pub input_name: String,
    pub input_uuid: String,
    pub auto_reconnect: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Lang::Ru,
            autostart: false,
            overlay: OverlayConfig::default(),
            discord: DiscordConfig::default(),
            obs: ObsConfig::default(),
            refresh_interval_ms: 2000,
            unavailable_timeout_secs: 5,
        }
    }
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            show_discord: true,
            show_obs: true,
            show_summary: true,
            show_status_text: true,
            click_to_toggle: true,
            discord_sound_button: false,
            icons_side: IconSide::Left,
            pulse_conflict: true,
            hidden: false,
            always_on_top: true,
            click_through: false,
            exclude_from_capture: true,
            highlight_conflict: true,
            scale: 1.0,
            background_opacity: 0.75,
            position: None,
            colors: Colors::default(),
        }
    }
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            on: [46, 204, 64],
            off: [231, 56, 50],
            ptt: [245, 196, 25],
            unavailable: [140, 140, 140],
            background: [18, 18, 22],
            text: [235, 235, 240],
        }
    }
}

impl Default for DiscordConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            client_id: String::new(),
            auto_reconnect: true,
        }
    }
}

impl Default for ObsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            host: "127.0.0.1".into(),
            port: 4455,
            protocol: 5,
            input_name: String::new(),
            input_uuid: String::new(),
            auto_reconnect: true,
        }
    }
}

pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(APP_DIR)
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.toml")
}

impl Config {
    /// Загрузить настройки. Повреждённый файл сохраняется как `.bak`, используются значения по умолчанию.
    pub fn load() -> Config {
        let path = config_path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Config::default();
        };
        match toml::from_str::<Config>(&text) {
            Ok(mut c) => {
                c.sanitize();
                c
            }
            Err(e) => {
                tracing::warn!("настройки повреждены ({e}), используются значения по умолчанию");
                let _ = std::fs::rename(&path, path.with_extension("toml.bak"));
                Config::default()
            }
        }
    }

    /// Атомарно сохранить настройки.
    pub fn save(&self) -> Result<()> {
        let dir = app_dir();
        std::fs::create_dir_all(&dir).context("создание папки настроек")?;
        let path = config_path();
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?).context("запись настроек")?;
        std::fs::rename(&tmp, &path).context("замена файла настроек")?;
        Ok(())
    }

    fn sanitize(&mut self) {
        let o = &mut self.overlay;
        o.scale = o.scale.clamp(0.5, 4.0);
        o.background_opacity = o.background_opacity.clamp(0.0, 1.0);
        self.refresh_interval_ms = self.refresh_interval_ms.clamp(250, 60_000);
        self.unavailable_timeout_secs = self.unavailable_timeout_secs.clamp(1, 600);
        self.obs.protocol = 5;
    }
}
