//! Только для отладочной сборки: периодические снимки окон в PNG
//! (переменная окружения `MIC_HUD_SHOT_DIR`). Нужно потому, что оверлей
//! исключён из обычного захвата экрана.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{ScreenshotCallback, ViewportCommand, ViewportId};

pub struct Shooter {
    dir: Option<PathBuf>,
    last: Option<Instant>,
}

impl Default for Shooter {
    fn default() -> Self {
        Self::new()
    }
}

impl Shooter {
    pub fn new() -> Self {
        Self {
            dir: std::env::var_os("MIC_HUD_SHOT_DIR").map(PathBuf::from),
            last: None,
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context, settings: Option<ViewportId>) {
        let Some(dir) = &self.dir else { return };
        if self.last.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            return;
        }
        self.last = Some(Instant::now());
        let mut targets = vec![(ViewportId::ROOT, "overlay")];
        if let Some(id) = settings {
            targets.push((id, "settings"));
        }
        for (id, name) in targets {
            let path = dir.join(format!("{name}.png"));
            let cb = ScreenshotCallback::new(move |img| {
                let [w, h] = img.resolution();
                let mut data = Vec::with_capacity(w * h * 4);
                for p in img.pixels() {
                    data.extend_from_slice(&p.to_srgba_unmultiplied());
                }
                if let Ok(f) = std::fs::File::create(&path) {
                    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(png::BitDepth::Eight);
                    if let Ok(mut wr) = enc.write_header() {
                        let _ = wr.write_image_data(&data);
                    }
                }
            });
            ctx.send_viewport_cmd_to(id, ViewportCommand::Screenshot(cb));
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    }
}
