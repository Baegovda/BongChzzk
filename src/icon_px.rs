// Shared by build.rs (writes res/app.ico) and the app (tray + window icon). Keep it std-only.

/// App icon pixels (n x n RGBA): Chzzk-green rounded square with a dark play triangle.
pub fn icon_rgba(n: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; n * n * 4];
    let s = n as f32;
    let rad = s * 0.22;
    // 4x4 supersampling for smooth edges at every size
    for y in 0..n {
        for x in 0..n {
            let (mut cov, mut tri) = (0.0f32, 0.0f32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                    let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                    let cx = px.clamp(rad, s - rad);
                    let cy = py.clamp(rad, s - rad);
                    if (px - cx).powi(2) + (py - cy).powi(2) <= rad * rad {
                        cov += 1.0;
                        let (tx0, tx1, cyy) = (s * 0.36, s * 0.72, s * 0.5);
                        if px >= tx0 && px <= tx1 && (py - cyy).abs() <= (tx1 - px) * 0.62 {
                            tri += 1.0;
                        }
                    }
                }
            }
            if cov == 0.0 {
                continue;
            }
            let t = tri / cov;
            let mix = |a: f32, b: f32| (a * (1.0 - t) + b * t) as u8;
            let i = (y * n + x) * 4;
            rgba[i..i + 4].copy_from_slice(&[mix(0.0, 20.0), mix(255.0, 21.0), mix(163.0, 23.0), (cov / 16.0 * 255.0) as u8]);
        }
    }
    rgba
}
