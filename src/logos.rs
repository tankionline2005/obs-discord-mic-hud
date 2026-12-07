//! Логотипы Discord и OBS для оверлея.
//! Исходники лежат в `assets/source/` (SVG/WebP); в exe встраиваются PNG 256×256
//! с прозрачностью — их без лишних зависимостей декодирует крейт `png`.

use egui::{ColorImage, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode};

static DISCORD_PNG: &[u8] = include_bytes!("../assets/discord.png");
static OBS_PNG: &[u8] = include_bytes!("../assets/obs.png");

pub struct Logos {
    pub discord: Option<TextureHandle>,
    pub obs: Option<TextureHandle>,
}

impl Logos {
    pub fn load(ctx: &egui::Context) -> Self {
        Self {
            discord: load(ctx, "logo-discord", DISCORD_PNG),
            obs: load(ctx, "logo-obs", OBS_PNG),
        }
    }
}

fn load(ctx: &egui::Context, name: &str, bytes: &[u8]) -> Option<TextureHandle> {
    match decode(bytes) {
        Ok(img) => {
            // Мипмапы: логотип 256 px рисуется в ~20 px — без них края «рвутся».
            let opts = TextureOptions {
                magnification: TextureFilter::Linear,
                minification: TextureFilter::Linear,
                wrap_mode: TextureWrapMode::ClampToEdge,
                mipmap_mode: Some(TextureFilter::Linear),
            };
            Some(ctx.load_texture(name, img, opts))
        }
        Err(e) => {
            tracing::error!("не удалось загрузить {name}: {e}");
            None
        }
    }
}

fn decode(bytes: &[u8]) -> Result<ColorImage, png::DecodingError> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf)?;
    let (w, h) = (info.width as usize, info.height as usize);
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
    };
    Ok(ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

#[cfg(test)]
mod tests {
    #[test]
    fn logos_decode() {
        for b in [super::DISCORD_PNG, super::OBS_PNG] {
            let img = super::decode(b).unwrap();
            assert_eq!(img.resolution(), [256, 256]);
        }
    }
}
