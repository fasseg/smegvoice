//! The app icon, rasterised in code (rounded gradient square with a microphone).

/// RGBA8 pixels, `size`×`size`.
pub fn rgba(size: u32) -> Vec<u8> {
    let s = size as f32 / 64.0;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            // supersample 4x4 for anti-aliasing
            let (mut bg, mut fg) = (0.0f32, 0.0f32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = (x as f32 + (sx as f32 + 0.5) / 4.0) / s;
                    let py = (y as f32 + (sy as f32 + 0.5) / 4.0) / s;
                    if rounded_rect(px, py, 2.0, 2.0, 62.0, 62.0, 14.0) {
                        bg += 1.0;
                        if mic(px, py) {
                            fg += 1.0;
                        }
                    }
                }
            }
            let (bg, fg) = (bg / 16.0, fg / 16.0);
            let t = ((x + y) as f32 / (2.0 * size as f32)).clamp(0.0, 1.0);
            let base = [lerp(0x8e, 0xff, t), lerp(0x44, 0x3d, t), lerp(0xff, 0x7f, t)];
            let mix = if bg > 0.0 { fg / bg } else { 0.0 };
            for c in base {
                out.push((c * (1.0 - mix) + 255.0 * mix) as u8);
            }
            out.push((bg * 255.0) as u8);
        }
    }
    out
}

fn lerp(a: u8, b: u8, t: f32) -> f32 {
    a as f32 + (b as f32 - a as f32) * t
}

/// Is (px, py) inside the rounded rectangle?
fn rounded_rect(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let cx = px.clamp(x0 + r, x1 - r);
    let cy = py.clamp(y0 + r, y1 - r);
    (px - cx).powi(2) + (py - cy).powi(2) <= r * r
}

fn mic(px: f32, py: f32) -> bool {
    // capsule body
    if rounded_rect(px, py, 22.0, 10.0, 36.0, 36.0, 7.0) {
        return true;
    }
    // holder arc (lower half circle, centre 29,31 radius 13, stroke 3.5)
    let d = ((px - 29.0).powi(2) + (py - 31.0).powi(2)).sqrt();
    if (d - 13.0).abs() <= 1.75 && py >= 31.0 {
        return true;
    }
    // stand
    (px - 29.0).abs() <= 1.75 && (44.0..=52.0).contains(&py)
}

pub fn window_icon() -> Option<iced::window::Icon> {
    iced::window::icon::from_rgba(rgba(64), 64, 64).ok()
}

/// ARGB32 (network byte order) as required by StatusNotifierItem.
pub fn tray_pixmap(size: u32) -> ksni::Icon {
    let mut data = rgba(size);
    for px in data.as_chunks_mut::<4>().0 {
        px.rotate_right(1); // RGBA -> ARGB
    }
    ksni::Icon { width: size as i32, height: size as i32, data }
}
