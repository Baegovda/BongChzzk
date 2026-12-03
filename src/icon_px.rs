//! App icon pixels, drawn by build.rs (design "8번": dark rounded square, green ring, big B, small chzk).
const ICON_32: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon_32.rgba"));
const ICON_64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon_64.rgba"));

/// n x n RGBA. Only 32 and 64 are baked in; other sizes get the 64 px image (callers pass 32 or 64).
pub fn icon_rgba(n: usize) -> Vec<u8> {
    if n == 32 { ICON_32.to_vec() } else { ICON_64.to_vec() }
}
