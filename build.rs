// Writes res/app.ico from src/icon_px.rs and embeds it (plus version info) into the exe.
include!("src/icon_px.rs");

fn ico(sizes: &[usize]) -> Vec<u8> {
    let mut imgs = Vec::new();
    for &n in sizes {
        let px = icon_rgba(n);
        let mut b = Vec::new();
        // BITMAPINFOHEADER (height doubled for XOR + AND masks)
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
        let row = ((n + 31) / 32) * 4;
        b.extend(std::iter::repeat(0u8).take(row * n));
        imgs.push((n, b));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(imgs.len() as u16).to_le_bytes());
    let mut off = 6 + 16 * imgs.len();
    for (n, b) in &imgs {
        let d = if *n >= 256 { 0 } else { *n as u8 };
        out.extend_from_slice(&[d, d, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(&(off as u32).to_le_bytes());
        off += b.len();
    }
    for (_, b) in &imgs {
        out.extend_from_slice(b);
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon_px.rs");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=res/app.rc");
    let _ = std::fs::create_dir_all("res");
    std::fs::write("res/app.ico", ico(&[16, 20, 24, 32, 40, 48, 64, 128, 256])).expect("write ico");
    embed_resource::compile("res/app.rc", embed_resource::NONE).manifest_optional().expect("embed resources");
}
