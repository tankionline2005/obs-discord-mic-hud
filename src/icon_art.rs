// Рисунок значка (без зависимостей): используется в трее, в окне и в build.rs для .ico.

/// RGBA-изображение значка (используется и для окна).
pub fn icon_rgba(color: [u8; 3], size: u32) -> (u32, Vec<u8>) {
    let s = size as f32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = s / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - c).powi(2) + (fy - c).powi(2)).sqrt();
            let mut a = (c - d).clamp(0.0, 1.0); // сглаженный край круга
            let mut col = color;
            if a > 0.0 && is_mic_pixel(fx / s, fy / s) {
                col = [255, 255, 255];
            }
            if a <= 0.0 {
                a = 0.0;
            }
            let i = ((y * size + x) * 4) as usize;
            rgba[i] = col[0];
            rgba[i + 1] = col[1];
            rgba[i + 2] = col[2];
            rgba[i + 3] = (a * 255.0) as u8;
        }
    }
    (size, rgba)
}

/// Силуэт микрофона в нормированных координатах 0..1.
fn is_mic_pixel(x: f32, y: f32) -> bool {
    // Капсула.
    let (cx, top, bottom, r) = (0.5, 0.22, 0.52, 0.11);
    let in_capsule = if y < top {
        ((x - cx).powi(2) + (y - top).powi(2)).sqrt() <= r
    } else if y > bottom {
        ((x - cx).powi(2) + (y - bottom).powi(2)).sqrt() <= r
    } else {
        (x - cx).abs() <= r
    };
    // Дужка.
    let d = ((x - cx).powi(2) + (y - 0.52).powi(2)).sqrt();
    let in_arc = y > 0.5 && (0.18..=0.235).contains(&d);
    // Ножка и подставка.
    let in_stem = (x - cx).abs() <= 0.03 && (0.74..=0.82).contains(&y);
    let in_base = (x - cx).abs() <= 0.12 && (0.8..=0.85).contains(&y);
    in_capsule || in_arc || in_stem || in_base
}
