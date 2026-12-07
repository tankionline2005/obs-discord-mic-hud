//! Встраивает в exe значок и сведения о версии (Свойства → Подробно).

#[allow(dead_code)]
mod icon_art {
    include!("src/icon_art.rs");
}

use std::io::Write;

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ico = out.join("app.ico");
    write_ico(&ico, &[16, 24, 32, 48, 64, 256]).expect("ico");

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico.to_str().unwrap());
    res.set("ProductName", "OBS + Discord Mic HUD");
    res.set("FileDescription", "OBS + Discord Mic HUD");
    res.set("LegalCopyright", "MIT License");
    res.compile().expect("компиляция ресурсов Windows");
}

/// ICO с PNG-кадрами (поддерживается Windows Vista+).
fn write_ico(path: &std::path::Path, sizes: &[u32]) -> std::io::Result<()> {
    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&s| {
            let (_, rgba) = icon_art::icon_rgba([46, 204, 64], s);
            let mut buf = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut buf, s, s);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(&rgba).unwrap();
            }
            (s, buf)
        })
        .collect();
    let mut f = std::fs::File::create(path)?;
    f.write_all(&[0, 0, 1, 0])?;
    f.write_all(&(images.len() as u16).to_le_bytes())?;
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, data) in &images {
        let dim = if *s >= 256 { 0 } else { *s as u8 };
        f.write_all(&[dim, dim, 0, 0])?;
        f.write_all(&1u16.to_le_bytes())?;
        f.write_all(&32u16.to_le_bytes())?;
        f.write_all(&(data.len() as u32).to_le_bytes())?;
        f.write_all(&offset.to_le_bytes())?;
        offset += data.len() as u32;
    }
    for (_, data) in &images {
        f.write_all(data)?;
    }
    Ok(())
}
