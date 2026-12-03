// Draws the app icon (design "8번") at every size, writes res/app.ico for the exe resource and
// raw RGBA files in OUT_DIR for the window/tray icon, then embeds the resource.
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

const BG: [f32; 3] = [20.0, 21.0, 23.0];
const GREEN: [f32; 3] = [0.0, 255.0, 163.0];

/// signed-ish inside test for a rounded rect in 0..100 units
fn in_rr(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let cx = px.clamp(x0 + r, x1 - r);
    let cy = py.clamp(y0 + r, y1 - r);
    (px - cx).powi(2) + (py - cy).powi(2) <= r * r
}

fn draw_text(font: &FontRef, buf: &mut [f32], n: usize, text: &str, em_px: f32, center_x: f32, baseline: f32, spacing: f32) {
    let upem = font.units_per_em().unwrap_or(1000.0);
    let scale = PxScale::from(em_px * font.height_unscaled() / upem);
    let sf = font.as_scaled(scale);
    let ids: Vec<_> = text.chars().map(|c| font.glyph_id(c)).collect();
    let width: f32 = ids.iter().map(|&g| sf.h_advance(g)).sum::<f32>() + spacing * (ids.len().saturating_sub(1)) as f32;
    let mut x = center_x - width / 2.0;
    for &g in &ids {
        let glyph = g.with_scale_and_position(scale, ab_glyph::point(x, baseline));
        if let Some(og) = font.outline_glyph(glyph) {
            let b = og.px_bounds();
            og.draw(|gx, gy, c| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px >= 0 && py >= 0 && (px as usize) < n && (py as usize) < n {
                    let i = py as usize * n + px as usize;
                    buf[i] = (buf[i] + c).min(1.0);
                }
            });
        }
        x += sf.h_advance(g) + spacing;
    }
}

fn render(n: usize, black: &FontRef, bold: &FontRef) -> Vec<u8> {
    let s = n as f32 / 100.0; // svg units -> px
    // shapes with 4x4 supersampling: alpha (inside bg) and ring coverage
    let mut alpha = vec![0f32; n * n];
    let mut ring = vec![0f32; n * n];
    let small = n <= 24;
    let (ro, ri) = if small { (5.0, 11.0) } else { (4.0, 8.0) }; // ring outer/inner inset
    for y in 0..n {
        for x in 0..n {
            let (mut a, mut r) = (0.0, 0.0);
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = (x as f32 + (sx as f32 + 0.5) / 4.0) / s;
                    let py = (y as f32 + (sy as f32 + 0.5) / 4.0) / s;
                    if in_rr(px, py, 0.0, 0.0, 100.0, 100.0, 22.0) {
                        a += 1.0;
                        if in_rr(px, py, ro, ro, 100.0 - ro, 100.0 - ro, 22.0 - ro + 1.0) && !in_rr(px, py, ri, ri, 100.0 - ri, 100.0 - ri, 22.0 - ri + 1.0) {
                            r += 1.0;
                        }
                    }
                }
            }
            alpha[y * n + x] = a / 16.0;
            ring[y * n + x] = r / 16.0;
        }
    }
    // text coverage
    let mut txt = vec![0f32; n * n];
    if n >= 40 {
        draw_text(black, &mut txt, n, "B", 66.0 * s, 50.0 * s, 72.0 * s, 0.0);
        draw_text(bold, &mut txt, n, "chzk", 12.0 * s, 50.0 * s, 87.0 * s, 2.0 * s);
    } else {
        // too small for readable "chzk": bigger B only
        draw_text(black, &mut txt, n, "B", 78.0 * s, 50.0 * s, 78.0 * s, 0.0);
    }
    let mut out = vec![0u8; n * n * 4];
    for i in 0..n * n {
        let g = (ring[i] + txt[i]).min(1.0);
        let c: Vec<u8> = (0..3).map(|k| (BG[k] * (1.0 - g) + GREEN[k] * g) as u8).collect();
        out[i * 4..i * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], (alpha[i] * 255.0) as u8]);
    }
    out
}

fn ico(imgs: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut bmps = Vec::new();
    for (n, px) in imgs {
        let n = *n;
        let mut b = Vec::new();
        for v in [40u32, n as u32, (n * 2) as u32] { b.extend_from_slice(&v.to_le_bytes()); }
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        for _ in 0..6 { b.extend_from_slice(&0u32.to_le_bytes()); }
        for y in (0..n).rev() {
            for x in 0..n {
                let i = (y * n + x) * 4;
                b.extend_from_slice(&[px[i + 2], px[i + 1], px[i], px[i + 3]]);
            }
        }
        b.extend(std::iter::repeat(0u8).take(((n + 31) / 32) * 4 * n));
        bmps.push((n, b));
    }
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(bmps.len() as u16).to_le_bytes());
    let mut off = 6 + 16 * bmps.len();
    for (n, b) in &bmps {
        let d = if *n >= 256 { 0 } else { *n as u8 };
        out.extend_from_slice(&[d, d, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(&(off as u32).to_le_bytes());
        off += b.len();
    }
    for (_, b) in &bmps { out.extend_from_slice(b); }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=res/app.rc");
    let black_data = std::fs::read(r"C:\Windows\Fonts\ariblk.ttf").expect("Arial Black font missing");
    let bold_data = std::fs::read(r"C:\Windows\Fonts\arialbd.ttf").expect("Arial Bold font missing");
    let black = FontRef::try_from_slice(&black_data).expect("parse ariblk");
    let bold = FontRef::try_from_slice(&bold_data).expect("parse arialbd");
    let sizes = [16usize, 20, 24, 32, 40, 48, 64, 128, 256];
    let imgs: Vec<(usize, Vec<u8>)> = sizes.iter().map(|&n| (n, render(n, &black, &bold))).collect();
    let out = std::env::var("OUT_DIR").unwrap();
    for (n, px) in &imgs {
        if *n == 32 || *n == 64 {
            std::fs::write(format!("{out}/icon_{n}.rgba"), px).unwrap();
        }
    }
    let _ = std::fs::create_dir_all("res");
    std::fs::write("res/app.ico", ico(&imgs)).expect("write ico");
    embed_resource::compile("res/app.rc", embed_resource::NONE).manifest_optional().expect("embed resources");
}
