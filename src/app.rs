//! Главный объект приложения: менеджер состояния, окно оверлея, трей, настройки.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Vec2, ViewportCommand, ViewportId, WindowLevel};
use tokio::sync::watch;
use windows::Win32::Foundation::HWND;

use crate::adapters::{self, AdapterHandle, Report};
use crate::config::{Config, IconSide};
use crate::discord::adapter::{DiscordAdapter, DiscordCommand};
use crate::i18n::tr;
use crate::obs::adapter::{ObsAdapter, ObsCommand};
use crate::overlay::{self, Button, ButtonKind, Glyph, Row, Source, View};
use crate::settings::{self, Action, SettingsUi};
use crate::state::{Mic, OffReason, SourceState, Summary, Transmit, is_conflict, summarize};
use crate::tray::{Tray, TrayAction};
use crate::win;

/// Что из параметров окна уже применено (чтобы не слать команды каждый кадр).
#[derive(Default)]
struct Applied {
    on_top: Option<bool>,
    passthrough: Option<bool>,
    protected: Option<bool>,
    size: Option<Vec2>,
}

pub struct App {
    _rt: tokio::runtime::Runtime,
    config: Config,
    config_tx: watch::Sender<Config>,
    dirty_since: Option<Instant>,
    discord: AdapterHandle<DiscordCommand>,
    obs: AdapterHandle<ObsCommand>,
    tray: Option<Tray>,
    logos: crate::logos::Logos,
    hwnd: Option<HWND>,
    positioned: bool,
    applied: Applied,
    settings_open: bool,
    settings_ui: SettingsUi,
    last_housekeeping: Instant,
    last_topmost: Instant,
    frames: (u32, Instant),
    hover: HoverWatch,
    #[cfg(debug_assertions)]
    shooter: crate::debug_shot::Shooter,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, config: Config, open_settings: bool) -> Self {
        setup_style(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("mic-hud-io")
            .build()
            .expect("tokio runtime");
        let (config_tx, config_rx) = watch::channel(config.clone());
        let discord = adapters::spawn(rt.handle(), DiscordAdapter, config_rx.clone(), notify.clone());
        let obs = adapters::spawn(rt.handle(), ObsAdapter, config_rx, notify.clone());

        let repaint = {
            let ctx = cc.egui_ctx.clone();
            move || ctx.request_repaint()
        };
        let tray = match Tray::new(tr(config.language), repaint) {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::error!("не удалось создать значок в трее: {e:#}");
                None
            }
        };

        // Без значка в трее оверлей нельзя будет настроить — открываем настройки сразу.
        let first_run = config.discord.client_id.is_empty();
        let mut app = Self {
            _rt: rt,
            config,
            config_tx,
            dirty_since: None,
            discord,
            obs,
            tray,
            logos: crate::logos::Logos::load(&cc.egui_ctx),
            hwnd: None,
            positioned: false,
            applied: Applied::default(),
            settings_open: false,
            settings_ui: SettingsUi::default(),
            last_housekeeping: Instant::now(),
            last_topmost: Instant::now(),
            frames: (0, Instant::now()),
            hover: HoverWatch::start(cc.egui_ctx.clone()),
            #[cfg(debug_assertions)]
            shooter: crate::debug_shot::Shooter::new(),
        };
        if open_settings || first_run || app.tray.is_none() {
            app.open_settings();
        }
        app
    }

    fn open_settings(&mut self) {
        if !self.settings_open {
            self.settings_ui.reload(&self.config);
            self.settings_open = true;
        }
    }

    /// Разослать изменения настроек адаптерам и запланировать сохранение.
    fn commit(&mut self) {
        let cfg = &self.config;
        let changed = self.config_tx.send_if_modified(|c| {
            if c != cfg {
                *c = cfg.clone();
                true
            } else {
                false
            }
        });
        if changed && self.dirty_since.is_none() {
            self.dirty_since = Some(Instant::now());
        }
    }

    fn save_now(&mut self) {
        if let Err(e) = self.config.save() {
            tracing::error!("не удалось сохранить настройки: {e:#}");
        }
        self.dirty_since = None;
    }

    fn lost_timeout(&self) -> Duration {
        Duration::from_secs(self.config.unavailable_timeout_secs)
    }

    fn click_through(&self) -> bool {
        self.config.overlay.click_through || self.config.overlay.hidden
    }

    fn reports(&self) -> (Report, Report) {
        (self.discord.report.borrow().clone(), self.obs.report.borrow().clone())
    }

    /// Построить модель оверлея и итоговое состояние.
    fn build_view(&self, d: &Report, o: &Report) -> (View, Summary, [u8; 3], String) {
        let t = tr(self.config.language);
        let ov = &self.config.overlay;
        let colors = &ov.colors;
        let lt = self.lost_timeout();

        let td = transmit(d, self.config.discord.enabled);
        let to = transmit(o, self.config.obs.enabled);
        let summary = summarize(td, to);
        // Конфликт — когда микрофон по-разному включён в самих приложениях
        // (Discord вне звонка тоже учитывается по своему переключателю).
        let setting = |r: &Report, on: bool| if on { r.state.mic_setting() } else { Transmit::Ignored };
        let conflict = is_conflict(
            setting(d, self.config.discord.enabled),
            setting(o, self.config.obs.enabled),
        );
        let on_names: Vec<&str> = [("Discord", td), ("OBS", to)]
            .iter()
            .filter(|(_, x)| *x == Transmit::Yes)
            .map(|(n, _)| *n)
            .collect();

        let mut rows = Vec::new();
        let mut tooltip = String::from("Mic HUD");
        let logos = [
            self.logos.discord.as_ref().map(|t| t.id()),
            self.logos.obs.as_ref().map(|t| t.id()),
        ];
        for ((source, name, r, show), logo) in [
            (Source::Discord, "Discord", d, ov.show_discord),
            (Source::Obs, "OBS", o, ov.show_obs),
        ]
        .into_iter()
        .zip(logos)
        {
            let (text, color, glyph, dim) = overlay::describe(&r.state, t, colors, lt);
            tooltip.push_str(&format!("\n{name}: {text}"));
            if show {
                // Сообщение (например, «нужна авторизация») на несколько секунд заменяет текст состояния.
                let notice = r.notice.as_ref().filter(|(_, at)| at.elapsed() < NOTICE_TIME);
                let mic = match &r.state {
                    SourceState::Live(m) | SourceState::NoVoice(m) => Some(m),
                    _ => None,
                };
                let clickable = ov.click_to_toggle && mic.is_some();
                let mut buttons = vec![Button {
                    kind: ButtonKind::Mic,
                    color,
                    glyph,
                    clickable,
                }];
                if source == Source::Discord && ov.discord_sound_button {
                    let (c, g) = match mic {
                        Some(Mic::Off(OffReason::Deafened)) => (colors.off, Glyph::Off),
                        Some(_) => (colors.on, Glyph::On),
                        None => (colors.unavailable, Glyph::Unknown),
                    };
                    buttons.push(Button {
                        kind: ButtonKind::Sound,
                        color: overlay::rgb(c),
                        glyph: g,
                        clickable,
                    });
                }
                rows.push(Row {
                    source,
                    name,
                    logo,
                    text: notice.map_or(text, |(n, _)| n.clone()),
                    color,
                    buttons,
                    dim,
                    notice: notice.is_some(),
                });
            }
        }
        let (sum_text, sum_color) = overlay::summary_text(summary, &on_names, conflict, t, colors);
        let summary_row = ov.show_summary.then(|| (sum_text.clone(), sum_color));
        // Конфликт (в одном приложении звук идёт, в другом нет) — мигающая рамка цвета PTT.
        // Включённый микрофон — постоянная яркая рамка (без мигания, чтобы не раздражать на стриме).
        let alert = if conflict && ov.highlight_conflict {
            Some((overlay::rgb(colors.ptt), ov.pulse_conflict))
        } else if summary == Summary::SomeOn {
            Some((overlay::rgb(colors.on), false))
        } else {
            None
        };
        let tray_color = match summary {
            Summary::SomeOn => colors.on,
            Summary::PttOnly => colors.ptt,
            Summary::AllOff => colors.off,
            Summary::Unknown | Summary::Nothing => colors.unavailable,
        };
        tooltip.push_str(&format!("\n{sum_text}"));
        (
            View {
                rows,
                summary: summary_row,
                show_text: ov.show_status_text,
                icons_right: ov.icons_side == IconSide::Right,
                alert,
            },
            summary,
            tray_color,
            tooltip,
        )
    }

    fn handle_tray(&mut self, ctx: &egui::Context) {
        let Some(tray) = &self.tray else { return };
        for action in tray.poll() {
            match action {
                TrayAction::ToggleOverlay => self.config.overlay.hidden = !self.config.overlay.hidden,
                TrayAction::ToggleClickThrough => {
                    self.config.overlay.click_through = !self.config.overlay.click_through
                }
                TrayAction::OpenSettings => self.open_settings(),
                TrayAction::Exit => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }

    fn handle_settings_actions(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::Discord(c) => self.discord.send(c),
                Action::Obs(c) => self.obs.send(c),
                Action::ResetPosition => {
                    self.config.overlay.position = None;
                    if let Some(h) = self.hwnd {
                        win::move_window(h, -32000, -32000);
                        if let Some((x, y)) = win::ensure_on_screen(h) {
                            self.config.overlay.position = Some([x, y]);
                        }
                    }
                }
                Action::SetAutostart(on) => match win::set_autostart(on) {
                    Ok(()) => self.config.autostart = on,
                    Err(e) => tracing::error!("автозапуск: {e:#}"),
                },
            }
        }
    }

    /// Применить параметры окна, если они изменились.
    fn apply_window(&mut self, ctx: &egui::Context) {
        let ov = &self.config.overlay;
        let on_top = ov.always_on_top;
        // В сквозном режиме окно ловит клики, только пока курсор над значком микрофона.
        let passthrough = self.click_through() && !self.hover.hovering.load(Ordering::Relaxed);
        let protected = ov.exclude_from_capture;
        if self.applied.on_top != Some(on_top) {
            let level = if on_top {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
            self.applied.on_top = Some(on_top);
        }
        if self.applied.passthrough != Some(passthrough) {
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(passthrough));
            self.applied.passthrough = Some(passthrough);
            // winit при этом вернёт стили заголовка — следующий кадр сразу уберёт их снова.
            ctx.request_repaint();
        }
        if self.applied.protected != Some(protected) {
            // WDA_EXCLUDEFROMCAPTURE (Windows 10 2004+).
            ctx.send_viewport_cmd(ViewportCommand::ContentProtected(protected));
            self.applied.protected = Some(protected);
        }
    }

    /// Раз в секунду: позиция, мониторы, стили, «поверх всех», автосохранение.
    fn housekeeping(&mut self) {
        if self.last_housekeeping.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_housekeeping = Instant::now();
        if let Some(h) = self.hwnd {
            win::apply_overlay_styles(h);
            if let Some((x, y)) = win::ensure_on_screen(h) {
                tracing::info!("оверлей вне экрана — перемещён на основной монитор");
                self.config.overlay.position = Some([x, y]);
            } else if let Some((x, y, _, _)) = win::window_rect(h)
                && self.config.overlay.position != Some([x, y])
            {
                self.config.overlay.position = Some([x, y]);
            }
            if self.config.overlay.always_on_top && self.last_topmost.elapsed() > Duration::from_secs(3) {
                // Другие topmost-окна могут перекрыть оверлей — периодически поднимаем его.
                win::raise_topmost(h);
                self.last_topmost = Instant::now();
            }
        }
        if self.dirty_since.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
            self.save_now();
        }
    }

    fn settings_viewport(&mut self, ctx: &egui::Context, d: &Report, o: &Report) {
        if !self.settings_open {
            return;
        }
        let t = tr(self.config.language);
        let (w, h) = (620.0, 700.0);
        let builder = egui::ViewportBuilder::default()
            .with_title(t.settings_title)
            .with_inner_size([w, h])
            .with_min_inner_size([420.0, 360.0])
            .with_icon(window_icon());
        let lost = self.lost_timeout();
        let mut actions = Vec::new();
        let mut close = false;
        ctx.show_viewport_immediate(ViewportId::from_hash_of("settings"), builder, |ui, _class| {
            egui::CentralPanel::default().show(ui, |ui| {
                actions = settings::show(ui, &mut self.settings_ui, &mut self.config, d, o, lost);
            });
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                close = true;
            }
        });
        self.handle_settings_actions(actions);
        if close {
            self.settings_open = false;
            self.save_now();
        }
    }
}

/// Сколько показывать сообщение вместо состояния.
const NOTICE_TIME: Duration = Duration::from_secs(5);

/// Следит, находится ли курсор над значком микрофона, когда окно сквозное
/// (сквозное окно не получает событий мыши, поэтому курсор опрашивается отдельно).
struct HoverWatch {
    /// Прямоугольники значков на экране: [left, top, right, bottom]. Пусто — не следить.
    rects: Arc<Mutex<Vec<[i32; 4]>>>,
    hovering: Arc<AtomicBool>,
}

impl HoverWatch {
    fn start(ctx: egui::Context) -> Self {
        let rects: Arc<Mutex<Vec<[i32; 4]>>> = Arc::default();
        let hovering = Arc::new(AtomicBool::new(false));
        let (r, h) = (rects.clone(), hovering.clone());
        let spawned = std::thread::Builder::new().name("mic-hud-hover".into()).spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(40));
                let now = {
                    let rects = r.lock().unwrap_or_else(|e| e.into_inner());
                    !rects.is_empty()
                        && win::cursor_pos()
                            .is_some_and(|(x, y)| rects.iter().any(|q| x >= q[0] && x < q[2] && y >= q[1] && y < q[3]))
                };
                if h.swap(now, Ordering::Relaxed) != now {
                    ctx.request_repaint();
                }
            }
        });
        if let Err(e) = spawned {
            tracing::error!("не удалось запустить слежение за курсором: {e}");
        }
        Self { rects, hovering }
    }

    fn set_rects(&self, new: Vec<[i32; 4]>) {
        let mut r = self.rects.lock().unwrap_or_else(|e| e.into_inner());
        if *r != new {
            *r = new;
        }
    }
}

fn transmit(r: &Report, enabled: bool) -> Transmit {
    if enabled {
        r.state.transmitting()
    } else {
        Transmit::Ignored
    }
}

/// Крупнее стандартного шрифт в окне настроек (оверлей задаёт размеры сам).
fn setup_style(ctx: &egui::Context) {
    use egui::{FontFamily, FontId, TextStyle};
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(15.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(15.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
    });
}

pub fn window_icon() -> Arc<egui::IconData> {
    let (size, rgba) = crate::tray::icon_rgba([46, 204, 64], 64);
    Arc::new(egui::IconData {
        rgba,
        width: size,
        height: size,
    })
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.hwnd.is_none() {
            self.hwnd = win::hwnd_of(frame);
        }
        if let (false, Some(h)) = (self.positioned, self.hwnd) {
            self.positioned = true;
            // egui-winit всегда включает «тень окна без рамки», а winit для неё сдвигает
            // клиентскую область на 1px вниз — сверху оверлея видна полоска. Тень не нужна.
            if let Some(w) = frame.winit_window() {
                use winit::platform::windows::WindowExtWindows as _;
                w.set_undecorated_shadow(false);
            }
            win::apply_overlay_styles(h);
            match self.config.overlay.position {
                Some([x, y]) => win::move_window(h, x, y),
                None => win::move_window(h, -32000, -32000),
            }
            if let Some((x, y)) = win::ensure_on_screen(h) {
                self.config.overlay.position = Some([x, y]);
            }
        }
        if let Some(h) = self.hwnd {
            // Дёшево: пишет стили, только если winit их сбросил.
            win::apply_overlay_styles(h);
        }
        self.handle_tray(ctx);
        self.housekeeping();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frames.0 += 1;
        if self.frames.1.elapsed() > Duration::from_secs(10) {
            tracing::debug!("кадров за 10 с: {}", self.frames.0);
            self.frames = (0, Instant::now());
        }
        let (d, o) = self.reports();
        let (view, _summary, tray_color, tooltip) = self.build_view(&d, &o);

        if let Some(tray) = &mut self.tray {
            let t = tr(self.config.language);
            tray.sync(
                t,
                !self.config.overlay.hidden,
                self.config.overlay.click_through,
                tray_color,
                &tooltip,
            );
        }

        // --- Оверлей ---
        let ov = self.config.overlay.clone();
        if ov.hidden {
            self.set_size(&ctx, Vec2::new(1.0, 1.0));
            self.hover.set_rects(Vec::new());
        } else {
            let time = ctx.input(|i| i.time);
            let resp = overlay::show(
                ui,
                &view,
                ov.scale,
                &ov.colors,
                ov.background_opacity,
                !self.click_through(),
                !self.click_through() || self.hover.hovering.load(Ordering::Relaxed),
                time,
            );
            self.set_size(&ctx, resp.size);
            if resp.start_drag {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if let Some(s) = resp.new_scale {
                self.config.overlay.scale = s;
            }
            match resp.clicked {
                Some((Source::Discord, ButtonKind::Mic)) => self.discord.send(DiscordCommand::ToggleMute),
                Some((Source::Discord, ButtonKind::Sound)) => self.discord.send(DiscordCommand::ToggleDeafen),
                Some((Source::Obs, _)) => self.obs.send(ObsCommand::ToggleMute),
                None => {}
            }
            // Для сквозного режима: где на экране значки (в физических пикселях).
            let screen_rects = match (self.click_through(), self.hwnd.and_then(win::window_rect)) {
                (true, Some((x, y, _, _))) => {
                    let ppp = ctx.pixels_per_point();
                    resp.icon_rects
                        .iter()
                        .map(|r| {
                            [
                                x + (r.min.x * ppp).floor() as i32,
                                y + (r.min.y * ppp).floor() as i32,
                                x + (r.max.x * ppp).ceil() as i32,
                                y + (r.max.y * ppp).ceil() as i32,
                            ]
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            self.hover.set_rects(screen_rects);
            if view.rows.iter().any(|r| r.notice) {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            if view.alert.is_some_and(|(_, pulse)| pulse) {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }

        self.settings_viewport(&ctx, &d, &o);
        self.apply_window(&ctx);
        self.commit();
        #[cfg(debug_assertions)]
        self.shooter
            .tick(&ctx, self.settings_open.then(|| ViewportId::from_hash_of("settings")));

        // Когда истечёт тайм-аут «связь потеряна», нужно перерисовать в «недоступно».
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.commit();
        self.save_now();
        tracing::info!("выход");
    }
}

impl App {
    fn set_size(&mut self, ctx: &egui::Context, size: Vec2) {
        let changed = self.applied.size.is_none_or(|s| (s - size).length() > 0.5);
        if changed {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            self.applied.size = Some(size);
        }
    }
}
