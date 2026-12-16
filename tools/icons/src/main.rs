//! Draws the logo (`crates/ldps-app/assets/logo/ldraw-part-studio.svg`) as the icons beside it:
//! `icon-256.png` (the window icon), `ldraw-part-studio.ico` (built into the Windows
//! executable) and `ldraw-part-studio.icns` (the macOS app bundle). Run it after changing the
//! logo: `cargo run --manifest-path tools/icons/Cargo.toml`. Made from the same tool in
//! Kinebrick Studio, but drawing the SVG at each size, so small icons stay sharp.

use resvg::{tiny_skia, usvg};
use std::path::{Path, PathBuf};

/// Windows `.ico` sizes: the shell picks the nearest for each view.
const ICO: [u32; 6] = [16, 24, 32, 48, 64, 256];
/// macOS `.icns` entries as (type, size), each holding a PNG.
const ICNS: [(&[u8; 4], u32); 7] =
    [(b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024)];
/// macOS icons leave a margin around the tile (100 of 1024 on Apple's grid), so the logo is the
/// same size as the other icons in the Dock.
const MAC_MARGIN: f32 = 100.0 / 1024.0;

fn main() -> Result<(), String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/ldps-app/assets/logo");
    let svg = std::fs::read(dir.join("ldraw-part-studio.svg")).map_err(|e| format!("logo: {e}"))?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).map_err(|e| format!("logo: {e}"))?;

    write(&dir.join("icon-256.png"), &render(&tree, 256, 0.0)?)?;

    // ICONDIR, then one ICONDIRENTRY per image (0 in a size byte means 256), then the PNGs.
    let images: Vec<(u32, Vec<u8>)> = ICO.iter().map(|&s| render(&tree, s, 0.0).map(|p| (s, p))).collect::<Result<_, _>>()?;
    let mut ico = vec![0, 0, 1, 0];
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (s, p) in &images {
        let side = if *s >= 256 { 0 } else { *s as u8 };
        ico.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&(p.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += p.len() as u32;
    }
    for (_, p) in &images {
        ico.extend_from_slice(p);
    }
    write(&dir.join("ldraw-part-studio.ico"), &ico)?;

    // `icns` header with the total length, then (type, length incl. 8-byte header, PNG) entries.
    let mut body = Vec::new();
    for (kind, s) in ICNS {
        let p = render(&tree, s, MAC_MARGIN)?;
        body.extend_from_slice(kind);
        body.extend_from_slice(&(p.len() as u32 + 8).to_be_bytes());
        body.extend_from_slice(&p);
    }
    let mut icns = b"icns".to_vec();
    icns.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
    icns.extend_from_slice(&body);
    write(&dir.join("ldraw-part-studio.icns"), &icns)?;
    Ok(())
}

/// The logo drawn in a `size`×`size` square with `margin` (a fraction of the side) on each side,
/// as PNG bytes.
fn render(tree: &usvg::Tree, size: u32, margin: f32) -> Result<Vec<u8>, String> {
    let mut out = tiny_skia::Pixmap::new(size, size).ok_or("empty icon size")?;
    let side = size as f32 * (1.0 - 2.0 * margin);
    let scale = side / tree.size().width().max(tree.size().height());
    let inset = size as f32 * margin;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(inset, inset);
    resvg::render(tree, transform, &mut out.as_mut());
    out.encode_png().map_err(|e| format!("png: {e}"))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}
