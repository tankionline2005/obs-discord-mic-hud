//! Логи: `%APPDATA%\obs-discord-mic-hud\logs\app.log.ГГГГ-ММ-ДД`, хранятся 7 дней.
//! Секреты в логи не пишутся: токены/пароли не передаются в макросы tracing,
//! а `TokenSet` скрывает значения в `Debug`.

use std::path::PathBuf;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt;

pub fn log_dir() -> PathBuf {
    crate::config::app_dir().join("logs")
}

pub fn init() -> Option<WorkerGuard> {
    let _ = std::fs::create_dir_all(log_dir());
    let appender = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("app")
        .filename_suffix("log")
        .max_log_files(7)
        .build(log_dir())
        .ok()?;
    let (file, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env("MIC_HUD_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,obws=warn,wgpu=warn,eframe=warn,egui_glow=warn"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false);
    if cfg!(debug_assertions) {
        builder.with_writer(file.and(std::io::stdout)).init();
    } else {
        builder.with_writer(file).init();
    }

    std::panic::set_hook(Box::new(|info| {
        tracing::error!("panic: {info}");
    }));
    Some(guard)
}
