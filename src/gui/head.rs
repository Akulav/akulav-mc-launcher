//! The player's 3D head as an image: the same cube and shading as the egui window
//! (`ui/head.rs`), rasterised on the CPU. The view is orthographic, so every face maps onto the
//! screen as a parallelogram and texture lookup is a 2×2 inverse; a 128 px head takes well under a
//! millisecond, and heads are cached, so nothing is redrawn while the window is idle.

use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, RgbaImage};

use crate::ui::head::{head_faces, rotate};

/// RGBA pixels (`size`×`size`) of the head in `skin` (64×64 RGBA) seen at `yaw`/`pitch`.
pub fn rasterize(skin: &[u8], size: u32, yaw: f32, pitch: f32) -> Vec<u8> {
    let mut out = vec![0u8; (size * size * 4) as usize];
    if skin.len() < 64 * 64 * 4 {
        return out;
    }
    let s = size as f32;
    let center = s / 2.0;
    let scale = s / (2.0 * 1.125 * 1.55);

    // (depth, corners on screen, uv rect, light), drawn far to near.
    type Quad = (f32, [[f32; 2]; 4], [f32; 4], f32);
    let mut quads: Vec<Quad> = Vec::with_capacity(12);
    for (layer, grow) in [(0.0, 1.0f32), (32.0, 1.125f32)] {
        for face in head_faces(layer) {
            let n = rotate(face.normal, yaw, pitch);
            if n[2] <= 0.02 {
                continue;
            }
            let mut pts = [[0.0f32; 2]; 4];
            let mut depth = 0.0;
            for (i, c) in face.corners.iter().enumerate() {
                let r = rotate([c[0] * grow, c[1] * grow, c[2] * grow], yaw, pitch);
                pts[i] = [center + r[0] * scale, center - r[1] * scale];
                depth += r[2];
            }
            let light = (face.light * (0.78 + 0.22 * n[2])).clamp(0.0, 1.0);
            quads.push((depth / 4.0 + layer, pts, face.uv, light));
        }
    }
    quads.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, p, uv, light) in quads {
        // P = p0 + a·(p1 − p0) + b·(p3 − p0), with a along the texture's x and b along its y.
        let ex = [p[1][0] - p[0][0], p[1][1] - p[0][1]];
        let ey = [p[3][0] - p[0][0], p[3][1] - p[0][1]];
        let det = ex[0] * ey[1] - ex[1] * ey[0];
        if det.abs() < 1e-4 {
            continue;
        }
        let xs = p.iter().map(|q| q[0]);
        let ys = p.iter().map(|q| q[1]);
        let x0 = xs.clone().fold(f32::MAX, f32::min).floor().max(0.0) as u32;
        let x1 = xs.fold(f32::MIN, f32::max).ceil().min(s) as u32;
        let y0 = ys.clone().fold(f32::MAX, f32::min).floor().max(0.0) as u32;
        let y1 = ys.fold(f32::MIN, f32::max).ceil().min(s) as u32;
        let [u0, v0, u1, v1] = uv;
        for y in y0..y1 {
            for x in x0..x1 {
                let d = [x as f32 + 0.5 - p[0][0], y as f32 + 0.5 - p[0][1]];
                let a = (d[0] * ey[1] - d[1] * ey[0]) / det;
                let b = (ex[0] * d[1] - ex[1] * d[0]) / det;
                if !(0.0..1.0).contains(&a) || !(0.0..1.0).contains(&b) {
                    continue;
                }
                let tx = (u0 + a * (u1 - u0)).clamp(u0, u1 - 0.01) as usize;
                let ty = (v0 + b * (v1 - v0)).clamp(v0, v1 - 0.01) as usize;
                let si = (ty * 64 + tx) * 4;
                if skin[si + 3] < 128 {
                    continue; // transparent pixels of the hat layer
                }
                let di = ((y * size + x) * 4) as usize;
                for k in 0..3 {
                    out[di + k] = (skin[si + k] as f32 * light) as u8;
                }
                out[di + 3] = 255;
            }
        }
    }
    out
}

/// The head as an image GPUI can draw (BGRA, as `RenderImage` wants).
pub fn render_image(skin: &[u8], size: u32, yaw: f32, pitch: f32) -> Arc<RenderImage> {
    let mut px = rasterize(skin, size, yaw, pitch);
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let img = RgbaImage::from_raw(size, size, px).expect("size matches");
    Arc::new(RenderImage::new(vec![Frame::new(img)]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_an_opaque_centre_and_a_clear_corner() {
        let skin = crate::ui::head::procedural_skin("Steve");
        let px = rasterize(&skin, 96, -0.6, 0.35);
        let at = |x: u32, y: u32| px[((y * 96 + x) * 4 + 3) as usize];
        assert_eq!(at(48, 48), 255);
        assert_eq!(at(0, 0), 0);
        // the front face is lit more than the side: the picture isn't one flat colour
        let distinct: std::collections::HashSet<[u8; 3]> = px.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).map(|p| [p[0], p[1], p[2]]).collect();
        assert!(distinct.len() > 5);
    }

    #[test]
    fn a_short_skin_draws_nothing() {
        assert!(rasterize(&[0u8; 10], 32, 0.0, 0.0).iter().all(|&b| b == 0));
    }
}
