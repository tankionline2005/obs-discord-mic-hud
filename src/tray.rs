//! Значок в системном трее: меню и цвет по итоговому состоянию.

use std::sync::mpsc;

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::i18n::Strings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ToggleOverlay,
    ToggleClickThrough,
    OpenSettings,
    Exit,
}

pub struct Tray {
    icon: TrayIcon,
    show: CheckMenuItem,
    click_through: CheckMenuItem,
    settings: MenuItem,
    exit: MenuItem,
    rx: mpsc::Receiver<TrayAction>,
    last_color: [u8; 3],
    last_tooltip: String,
}

impl Tray {
    pub fn new(t: &Strings, repaint: impl Fn() + Send + Sync + Clone + 'static) -> anyhow::Result<Self> {
        let show = CheckMenuItem::new(t.tray_show_overlay, true, true, None);
        let click_through = CheckMenuItem::new(t.tray_click_through, true, false, None);
        let settings = MenuItem::new(t.tray_settings, true, None);
        let exit = MenuItem::new(t.tray_exit, true, None);
        let menu = Menu::new();
        menu.append(&show)?;
        menu.append(&click_through)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&settings)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&exit)?;

        let (tx, rx) = mpsc::channel();
        let ids = (
            show.id().clone(),
            click_through.id().clone(),
            settings.id().clone(),
            exit.id().clone(),
        );
        {
            let tx = tx.clone();
            let repaint = repaint.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
                let action = if e.id == ids.0 {
                    TrayAction::ToggleOverlay
                } else if e.id == ids.1 {
                    TrayAction::ToggleClickThrough
                } else if e.id == ids.2 {
                    TrayAction::OpenSettings
                } else if e.id == ids.3 {
                    TrayAction::Exit
                } else {
                    return;
                };
                let _ = tx.send(action);
                repaint();
            })));
        }
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            // Левый клик по значку — открыть настройки.
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                let _ = tx.send(TrayAction::OpenSettings);
                repaint();
            }
        }));

        let color = [140, 140, 140];
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("OBS + Discord Mic HUD")
            .with_icon(make_icon(color))
            .build()?;
        Ok(Self {
            icon,
            show,
            click_through,
            settings,
            exit,
            rx,
            last_color: color,
            last_tooltip: String::new(),
        })
    }

    pub fn poll(&self) -> Vec<TrayAction> {
        self.rx.try_iter().collect()
    }

    /// Синхронизировать галочки, подписи, цвет значка и подсказку.
    pub fn sync(&mut self, t: &Strings, overlay_visible: bool, click_through: bool, color: [u8; 3], tooltip: &str) {
        if self.show.is_checked() != overlay_visible {
            self.show.set_checked(overlay_visible);
        }
        if self.click_through.is_checked() != click_through {
            self.click_through.set_checked(click_through);
        }
        self.show.set_text(t.tray_show_overlay);
        self.click_through.set_text(t.tray_click_through);
        self.settings.set_text(t.tray_settings);
        self.exit.set_text(t.tray_exit);
        if color != self.last_color {
            let _ = self.icon.set_icon(Some(make_icon(color)));
            self.last_color = color;
        }
        if tooltip != self.last_tooltip {
            let _ = self.icon.set_tooltip(Some(tooltip));
            self.last_tooltip = tooltip.to_string();
        }
    }
}

/// Нарисовать значок 32×32: цветной круг с силуэтом микрофона.
pub fn make_icon(color: [u8; 3]) -> Icon {
    let (w, rgba) = icon_rgba(color, 32);
    Icon::from_rgba(rgba, w, w).expect("valid icon")
}

pub use crate::icon_art::icon_rgba;
