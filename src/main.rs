// В релизной сборке — без консольного окна.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use obs_discord_mic_hud::{app, config::Config, i18n::tr, logging, win};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
use windows::core::HSTRING;

fn main() -> eframe::Result {
    let _log_guard = logging::init();
    tracing::info!("запуск v{}", env!("CARGO_PKG_VERSION"));

    let args: Vec<String> = std::env::args().collect();
    let from_autostart = args.iter().any(|a| a == "--autostart");
    let open_settings = args.iter().any(|a| a == "--settings");

    let mut config = Config::load();

    let Some(_instance) = win::single_instance() else {
        tracing::info!("уже запущено — выходим");
        if !from_autostart {
            let text = HSTRING::from(tr(config.language).already_running);
            unsafe { MessageBoxW(None, &text, &HSTRING::from("Mic HUD"), MB_OK | MB_ICONINFORMATION) };
        }
        return Ok(());
    };

    // Синхронизируем автозапуск с реестром (например, если exe перенесли в другую папку).
    if config.autostart != win::autostart_enabled()
        && let Err(e) = win::set_autostart(config.autostart)
    {
        tracing::warn!("не удалось синхронизировать автозапуск: {e:#}");
        config.autostart = win::autostart_enabled();
    }

    let viewport = egui::ViewportBuilder::default()
        .with_title("OBS + Discord Mic HUD")
        .with_app_id("obs-discord-mic-hud")
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_active(false)
        .with_inner_size([200.0, 80.0])
        .with_position([-32000.0, -32000.0])
        .with_icon(app::window_icon());

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "obs-discord-mic-hud",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, config, open_settings)))),
    )
}
