//! Окно настроек.

use std::time::Duration;

use egui::{Color32, RichText};

use crate::adapters::Report;
use crate::config::{Colors, Config, IconSide, config_path};
use crate::discord::adapter::{DiscordCommand, valid_client_id};
use crate::i18n::{Lang, Strings, tr};
use crate::obs::adapter::ObsCommand;
use crate::overlay::{describe, rgb};
use crate::secrets::{self, keys};
use crate::state::SourceState;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    General,
    Overlay,
    Discord,
    Obs,
    Diagnostics,
}

const REPO_URL: &str = "https://github.com/tankionline2005/obs-discord-mic-hud";

/// Действия, которые окно настроек просит выполнить приложение.
pub enum Action {
    Discord(DiscordCommand),
    Obs(ObsCommand),
    ResetPosition,
    SetAutostart(bool),
}

/// Буферы полей ввода (применяются по кнопке, а не на каждое нажатие клавиши).
#[derive(Default)]
pub struct SettingsUi {
    pub tab: Tab,
    client_id: String,
    client_secret: String,
    secret_saved: bool,
    obs_host: String,
    obs_port: String,
    obs_password: String,
    obs_password_saved: bool,
    message: Option<(String, bool)>,
}

impl SettingsUi {
    /// Перечитать буферы из настроек (при открытии окна).
    pub fn reload(&mut self, cfg: &Config) {
        self.client_id = cfg.discord.client_id.clone();
        self.client_secret.clear();
        self.obs_password.clear();
        self.obs_host = cfg.obs.host.clone();
        self.obs_port = cfg.obs.port.to_string();
        self.secret_saved = matches!(secrets::load(keys::DISCORD_CLIENT_SECRET), Ok(Some(_)));
        self.obs_password_saved = matches!(secrets::load(keys::OBS_PASSWORD), Ok(Some(_)));
        self.message = None;
    }
}

pub fn show(
    ui: &mut egui::Ui,
    st: &mut SettingsUi,
    cfg: &mut Config,
    discord: &Report,
    obs: &Report,
    lost_timeout: Duration,
) -> Vec<Action> {
    let t = tr(cfg.language);
    let mut actions = Vec::new();

    ui.horizontal(|ui| {
        for (tab, name) in [
            (Tab::General, t.tab_general),
            (Tab::Overlay, t.tab_overlay),
            (Tab::Discord, t.tab_discord),
            (Tab::Obs, t.tab_obs),
            (Tab::Diagnostics, t.tab_diagnostics),
        ] {
            ui.selectable_value(&mut st.tab, tab, name);
        }
        // Не вкладка, а ссылка: открывает репозиторий в браузере, текущая вкладка остаётся.
        if ui.selectable_label(false, "GitHub").on_hover_text(REPO_URL).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(REPO_URL));
        }
    });
    ui.separator();

    if let Some((msg, ok)) = &st.message {
        let color = if *ok {
            Color32::from_rgb(90, 200, 110)
        } else {
            Color32::from_rgb(230, 90, 80)
        };
        ui.label(RichText::new(msg).color(color));
        ui.add_space(4.0);
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match st.tab {
            Tab::General => general(ui, t, cfg, &mut actions),
            Tab::Overlay => overlay(ui, t, cfg, &mut actions),
            Tab::Discord => discord_tab(ui, t, st, cfg, discord, lost_timeout, &mut actions),
            Tab::Obs => obs_tab(ui, t, st, cfg, obs, lost_timeout, &mut actions),
            Tab::Diagnostics => diagnostics(ui, t, cfg, discord, obs, lost_timeout),
        });
    actions
}

fn general(ui: &mut egui::Ui, t: &Strings, cfg: &mut Config, actions: &mut Vec<Action>) {
    egui::Grid::new("general")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(t.language);
            egui::ComboBox::from_id_salt("lang")
                .selected_text(cfg.language.name())
                .show_ui(ui, |ui| {
                    for l in [Lang::Ru, Lang::En] {
                        ui.selectable_value(&mut cfg.language, l, l.name());
                    }
                });
            ui.end_row();

            ui.label(t.refresh_interval);
            ui.add(
                egui::Slider::new(&mut cfg.refresh_interval_ms, 500..=10_000)
                    .suffix(" ms")
                    .logarithmic(true),
            )
            .on_hover_text(t.refresh_interval_hint);
            ui.end_row();

            ui.label(t.unavailable_timeout);
            ui.add(egui::Slider::new(&mut cfg.unavailable_timeout_secs, 1..=60).suffix(" s"))
                .on_hover_text(t.unavailable_timeout_hint);
            ui.end_row();
        });
    ui.add_space(8.0);
    let mut autostart = cfg.autostart;
    if ui.checkbox(&mut autostart, t.autostart).changed() {
        actions.push(Action::SetAutostart(autostart));
    }
}

fn overlay(ui: &mut egui::Ui, t: &Strings, cfg: &mut Config, actions: &mut Vec<Action>) {
    let o = &mut cfg.overlay;
    let mut visible = !o.hidden;
    if ui.checkbox(&mut visible, t.show_overlay).changed() {
        o.hidden = !visible;
    }
    ui.checkbox(&mut o.show_discord, t.show_discord);
    ui.checkbox(&mut o.show_obs, t.show_obs);
    ui.checkbox(&mut o.show_summary, t.show_summary);
    ui.checkbox(&mut o.show_status_text, t.show_status_text);
    ui.checkbox(&mut o.click_to_toggle, t.click_to_toggle);
    if o.click_to_toggle {
        ui.label(RichText::new(t.click_to_toggle_hint).weak());
    }
    ui.checkbox(&mut o.discord_sound_button, t.discord_sound_button);
    if o.discord_sound_button {
        ui.label(RichText::new(t.discord_sound_button_hint).weak());
    }
    ui.horizontal(|ui| {
        ui.label(t.icons_side);
        ui.radio_value(&mut o.icons_side, IconSide::Left, t.icons_left);
        ui.radio_value(&mut o.icons_side, IconSide::Right, t.icons_right);
    });
    ui.checkbox(&mut o.always_on_top, t.always_on_top);
    ui.checkbox(&mut o.click_through, t.click_through)
        .on_hover_text(t.click_through_hint);
    if !o.click_through {
        ui.label(RichText::new(t.edit_mode_hint).weak());
    }
    ui.checkbox(&mut o.exclude_from_capture, t.exclude_capture)
        .on_hover_text(t.exclude_capture_hint);
    ui.checkbox(&mut o.highlight_conflict, t.highlight_conflict);
    if o.highlight_conflict {
        ui.indent("pulse", |ui| ui.checkbox(&mut o.pulse_conflict, t.pulse_conflict));
    }
    ui.add_space(8.0);

    egui::Grid::new("overlay")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(t.scale);
            ui.add(egui::Slider::new(&mut o.scale, 0.5..=4.0).fixed_decimals(2));
            ui.end_row();
            ui.label(t.opacity);
            ui.add(egui::Slider::new(&mut o.background_opacity, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
        });
    if ui.button(t.reset_position).clicked() {
        actions.push(Action::ResetPosition);
    }

    ui.add_space(8.0);
    ui.heading(t.colors);
    egui::Grid::new("colors")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            let c = &mut o.colors;
            for (name, col) in [
                (t.color_on, &mut c.on),
                (t.color_off, &mut c.off),
                (t.color_ptt, &mut c.ptt),
                (t.color_unavailable, &mut c.unavailable),
                (t.color_background, &mut c.background),
                (t.color_text, &mut c.text),
            ] {
                ui.label(name);
                ui.color_edit_button_srgb(col);
                ui.end_row();
            }
        });
    if ui.button(t.reset_colors).clicked() {
        o.colors = Colors::default();
    }
}

fn status_block(ui: &mut egui::Ui, t: &Strings, cfg: &Config, r: &Report, lost_timeout: Duration) {
    let (text, color, _, _) = describe(&r.state, t, &cfg.overlay.colors, lost_timeout);
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{}:", t.status));
        ui.label(RichText::new(text).color(color).strong());
        if !r.detail.is_empty() {
            ui.label(RichText::new(format!("· {}", r.detail)).weak());
        }
    });
    let extra = match &r.state {
        SourceState::AccessDenied(m) | SourceState::Incompatible(m) | SourceState::Error(m) => Some(m.as_str()),
        _ => None,
    };
    if let Some(m) = extra {
        ui.label(RichText::new(m).color(rgb(cfg.overlay.colors.ptt)));
    }
    if let Some(a) = &r.activity {
        ui.label(RichText::new(a).strong().color(rgb(cfg.overlay.colors.ptt)));
    }
}

#[allow(clippy::too_many_arguments)]
fn discord_tab(
    ui: &mut egui::Ui,
    t: &Strings,
    st: &mut SettingsUi,
    cfg: &mut Config,
    r: &Report,
    lost_timeout: Duration,
    actions: &mut Vec<Action>,
) {
    status_block(ui, t, cfg, r, lost_timeout);
    ui.separator();
    ui.checkbox(&mut cfg.discord.enabled, t.enabled);
    ui.checkbox(&mut cfg.discord.auto_reconnect, t.auto_reconnect);
    ui.add_space(6.0);

    egui::Grid::new("discord")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(t.discord_client_id);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut st.client_id).desired_width(200.0));
                if ui.button(t.apply).clicked() {
                    let id = st.client_id.trim().to_string();
                    if valid_client_id(&id) {
                        cfg.discord.client_id = id;
                        st.message = None;
                    } else {
                        st.message = Some((t.discord_client_id_invalid.into(), false));
                    }
                }
            });
            ui.end_row();

            ui.label(t.discord_client_secret);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut st.client_secret)
                        .password(true)
                        .desired_width(200.0),
                );
                if ui
                    .add_enabled(!st.client_secret.trim().is_empty(), egui::Button::new(t.save))
                    .clicked()
                {
                    match secrets::store(keys::DISCORD_CLIENT_SECRET, st.client_secret.trim()) {
                        Ok(()) => {
                            st.secret_saved = true;
                            st.message = Some((format!("{} — {}", t.discord_client_secret, t.secret_saved), true));
                        }
                        Err(e) => st.message = Some((e.to_string(), false)),
                    }
                    st.client_secret.clear();
                }
                if st.secret_saved && ui.button(t.clear).clicked() {
                    let _ = secrets::delete(keys::DISCORD_CLIENT_SECRET);
                    st.secret_saved = false;
                }
            });
            ui.end_row();
            ui.label("");
            ui.label(
                RichText::new(if st.secret_saved {
                    t.secret_saved
                } else {
                    t.secret_not_saved
                })
                .small()
                .weak(),
            );
            ui.end_row();
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button(t.discord_authorize).clicked() {
            actions.push(Action::Discord(DiscordCommand::Authorize));
        }
        if ui.button(t.discord_logout).clicked() {
            actions.push(Action::Discord(DiscordCommand::Logout));
        }
        if ui.button(t.test_connection).clicked() {
            actions.push(Action::Discord(DiscordCommand::Reconnect));
        }
    });
    ui.add_space(10.0);
    ui.label(RichText::new(t.discord_help));
    ui.hyperlink_to(t.open_dev_portal, "https://discord.com/developers/applications");
}

#[allow(clippy::too_many_arguments)]
fn obs_tab(
    ui: &mut egui::Ui,
    t: &Strings,
    st: &mut SettingsUi,
    cfg: &mut Config,
    r: &Report,
    lost_timeout: Duration,
    actions: &mut Vec<Action>,
) {
    status_block(ui, t, cfg, r, lost_timeout);
    ui.separator();
    ui.checkbox(&mut cfg.obs.enabled, t.enabled);
    ui.checkbox(&mut cfg.obs.auto_reconnect, t.auto_reconnect);
    ui.add_space(6.0);

    egui::Grid::new("obs")
        .num_columns(2)
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label(t.obs_protocol);
            egui::ComboBox::from_id_salt("proto")
                .selected_text(t.obs_protocol_v5)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut cfg.obs.protocol, 5, t.obs_protocol_v5);
                });
            ui.end_row();

            ui.label(format!("{} : {}", t.obs_host, t.obs_port));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut st.obs_host).desired_width(140.0));
                ui.label(":");
                ui.add(egui::TextEdit::singleline(&mut st.obs_port).desired_width(60.0));
                if ui.button(t.apply).clicked() {
                    match st.obs_port.trim().parse::<u16>() {
                        Ok(p) if p > 0 && !st.obs_host.trim().is_empty() => {
                            cfg.obs.host = st.obs_host.trim().to_string();
                            cfg.obs.port = p;
                            st.message = None;
                        }
                        _ => st.message = Some((format!("{} / {}?", t.obs_host, t.obs_port), false)),
                    }
                }
            });
            ui.end_row();

            ui.label(t.obs_password);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut st.obs_password)
                        .password(true)
                        .desired_width(200.0),
                );
                if ui
                    .add_enabled(!st.obs_password.is_empty(), egui::Button::new(t.save))
                    .clicked()
                {
                    match secrets::store(keys::OBS_PASSWORD, &st.obs_password) {
                        Ok(()) => {
                            st.obs_password_saved = true;
                            st.message = Some((format!("{} — {}", t.obs_password, t.secret_saved), true));
                            actions.push(Action::Obs(ObsCommand::Reconnect));
                        }
                        Err(e) => st.message = Some((e.to_string(), false)),
                    }
                    st.obs_password.clear();
                }
                if st.obs_password_saved && ui.button(t.clear).clicked() {
                    let _ = secrets::delete(keys::OBS_PASSWORD);
                    st.obs_password_saved = false;
                    actions.push(Action::Obs(ObsCommand::Reconnect));
                }
            });
            ui.end_row();
            ui.label("");
            ui.label(
                RichText::new(if st.obs_password_saved {
                    t.secret_saved
                } else {
                    t.secret_not_saved
                })
                .small()
                .weak(),
            );
            ui.end_row();

            ui.label(t.obs_source);
            ui.horizontal(|ui| {
                let current = if cfg.obs.input_uuid.is_empty() && cfg.obs.input_name.is_empty() {
                    t.obs_source_auto.to_string()
                } else {
                    cfg.obs.input_name.clone()
                };
                egui::ComboBox::from_id_salt("source")
                    .selected_text(current)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                cfg.obs.input_uuid.is_empty() && cfg.obs.input_name.is_empty(),
                                t.obs_source_auto,
                            )
                            .clicked()
                        {
                            cfg.obs.input_uuid.clear();
                            cfg.obs.input_name.clear();
                        }
                        for inp in &r.inputs {
                            let selected = cfg.obs.input_uuid == inp.uuid;
                            if ui
                                .selectable_label(selected, &inp.name)
                                .on_hover_text(&inp.kind)
                                .clicked()
                            {
                                cfg.obs.input_uuid = inp.uuid.clone();
                                cfg.obs.input_name = inp.name.clone();
                            }
                        }
                    });
                if ui.button(t.obs_refresh_sources).clicked() {
                    actions.push(Action::Obs(ObsCommand::RefreshInputs));
                }
            });
            ui.end_row();
        });

    ui.add_space(6.0);
    if ui.button(t.test_connection).clicked() {
        actions.push(Action::Obs(ObsCommand::Reconnect));
    }
    ui.add_space(10.0);
    ui.label(RichText::new(t.obs_help));
}

fn diagnostics(ui: &mut egui::Ui, t: &Strings, cfg: &Config, discord: &Report, obs: &Report, lost_timeout: Duration) {
    for (name, r) in [("Discord", discord), ("OBS", obs)] {
        ui.heading(name);
        status_block(ui, t, cfg, r, lost_timeout);
        egui::Grid::new(name)
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.label(t.diag_info);
                ui.label(if r.info.is_empty() { t.diag_none } else { &r.info });
                ui.end_row();
                ui.label(t.diag_last_error);
                ui.label(r.last_error.as_deref().unwrap_or(t.diag_none));
                ui.end_row();
            });
        ui.label(RichText::new(format!("{:?}", r.state)).weak().monospace());
        ui.separator();
    }
    ui.label(format!("{}: {}", t.version, env!("CARGO_PKG_VERSION")));
    ui.label(format!("{}: {}", t.diag_config_path, config_path().display()));
    ui.horizontal(|ui| {
        if ui.button(t.open_logs).clicked() {
            crate::win::open_folder(&crate::logging::log_dir());
        }
        if ui.button(t.open_config).clicked() {
            crate::win::open_folder(&crate::config::app_dir());
        }
    });
    ui.add_space(6.0);
    ui.label(RichText::new(t.diag_secrets_note).weak());
}
