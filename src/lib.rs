//! OBS + Discord Mic HUD — общая библиотека приложения.

pub mod adapters;
pub mod app;
pub mod config;
#[cfg(debug_assertions)]
pub mod debug_shot;
pub mod discord;
pub mod i18n;
pub mod icon_art;
pub mod logging;
pub mod logos;
pub mod obs;
pub mod overlay;
pub mod secrets;
pub mod settings;
pub mod state;
pub mod tray;
pub mod win;
