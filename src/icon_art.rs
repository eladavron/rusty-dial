//! Procedurally drawn app icon, shared by `build.rs` (embedded `.ico`) and the tray.

/// Accent colour used when the dialpad is connected.
pub const ACCENT_CONNECTED: [u8; 3] = [0x2F, 0x8F, 0xF0];
/// Accent colour used when remapping is paused.
pub const ACCENT_PAUSED: [u8; 3] = [0xF0, 0xA0, 0x2F];
/// Accent colour used when no dialpad is reachable.
pub const ACCENT_OFFLINE: [u8; 3] = [0x8A, 0x8F, 0x98];

const DARK: [u8; 3] = [0x1F, 0x24, 0x2E];
const WHITE: [u8; 3] = [0xFF, 0xFF, 0xFF];

/// Renders a `size`×`size` RGBA image of a dial: accent ring, dark knob, and a white position marker.
pub fn render_rgba(size: u32, accent: [u8; 3]) -> Vec<u8> {
    const SS: u32 = 4;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let s = size as f32;
    let c = s / 2.0;
    let r_outer = s * 0.47;
    let r_inner = s * 0.31;
    let marker = (c, c - s * 0.39, (s * 0.07).max(1.0));
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    let d = ((px - c).powi(2) + (py - c).powi(2)).sqrt();
                    let dm = ((px - marker.0).powi(2) + (py - marker.1).powi(2)).sqrt();
                    let colour = if dm <= marker.2 {
                        Some(WHITE)
                    } else if d <= r_inner {
                        Some(DARK)
                    } else if d <= r_outer {
                        Some(accent)
                    } else {
                        None
                    };
                    if let Some(col) = colour {
                        acc[0] += col[0] as f32;
                        acc[1] += col[1] as f32;
                        acc[2] += col[2] as f32;
                        acc[3] += 1.0;
                    }
                }
            }
            let n = (SS * SS) as f32;
            if acc[3] > 0.0 {
                out.extend_from_slice(&[
                    (acc[0] / acc[3]).round() as u8,
                    (acc[1] / acc[3]).round() as u8,
                    (acc[2] / acc[3]).round() as u8,
                    (acc[3] / n * 255.0).round() as u8,
                ]);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    out
}

/// Encodes several sizes into a Windows `.ico` file (32-bit BMP entries).
#[allow(dead_code)]
pub fn encode_ico(sizes: &[u32], accent: [u8; 3]) -> Vec<u8> {
    let mut images = Vec::new();
    for &size in sizes {
        let rgba = render_rgba(size, accent);
        let mut bmp = Vec::new();
        // BITMAPINFOHEADER; height is doubled to include the AND mask.
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&(size as i32).to_le_bytes());
        bmp.extend_from_slice(&((size * 2) as i32).to_le_bytes());
        bmp.extend_from_slice(&1u16.to_le_bytes());
        bmp.extend_from_slice(&32u16.to_le_bytes());
        bmp.extend_from_slice(&[0u8; 24]);
        for y in (0..size).rev() {
            for x in 0..size {
                let i = ((y * size + x) * 4) as usize;
                bmp.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        let mask_stride = size.div_ceil(32) * 4;
        bmp.extend(std::iter::repeat_n(0u8, (mask_stride * size) as usize));
        images.push((size, bmp));
    }

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, bmp) in &images {
        let dim = if *size >= 256 { 0 } else { *size as u8 };
        ico.extend_from_slice(&[dim, dim, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += bmp.len() as u32;
    }
    for (_, bmp) in images {
        ico.extend_from_slice(&bmp);
    }
    ico
}
