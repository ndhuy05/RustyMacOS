//! Icons in one shape. Windows icons come in every outline; like macOS does with those that do not
//! follow its own, they are put on a tile. Pixels are premultiplied BGRA.

/// How much of a pixel at `x`, `y` (0 to 1 across the tile) belongs to the tile: a superellipse.
pub fn squircle(x: f32, y: f32, soft: f32) -> f32 {
    let (u, v) = ((x * 2.0 - 1.0).abs(), (y * 2.0 - 1.0).abs());
    let d = (u.powf(5.0) + v.powf(5.0)).powf(0.2);
    ((1.0 - d) / soft + 0.5).clamp(0.0, 1.0)
}

/// Whether the picture fills its square, so that only its corners need cutting.
fn fills(px: &[u8], n: usize) -> bool {
    let a = |x: f32, y: f32| px[((y * n as f32) as usize * n + (x * n as f32) as usize) * 4 + 3] > 240;
    let rim = [0.02, 0.5, 0.97];
    let solid = rim.iter().all(|t| a(*t, 0.02) == a(0.5, 0.02) || (*t - 0.5).abs() > 0.4) && a(0.5, 0.02) && a(0.5, 0.97) && a(0.02, 0.5) && a(0.97, 0.5);
    solid && a(0.12, 0.12) && a(0.88, 0.12) && a(0.12, 0.88) && a(0.88, 0.88)
}

/// The square around everything that can be seen.
fn bounds(px: &[u8], n: usize) -> Option<(usize, usize, usize)> {
    let (mut l, mut t, mut r, mut b) = (n, n, 0, 0);
    for y in 0..n {
        for x in 0..n {
            if px[(y * n + x) * 4 + 3] > 12 {
                (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
            }
        }
    }
    if r <= l {
        return None;
    }
    let side = (r - l).max(b - t);
    Some((((l + r).saturating_sub(side)) / 2, ((t + b).saturating_sub(side)) / 2, side))
}

fn sample(px: &[u8], n: usize, x: f32, y: f32) -> [f32; 4] {
    let (x, y) = (x - 0.5, y - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut out = [0.0; 4];
    for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let (i, j) = (x0 as i32 + dx, y0 as i32 + dy);
        if w > 0.0 && i >= 0 && j >= 0 && i < n as i32 && j < n as i32 {
            let at = (j as usize * n + i as usize) * 4;
            for c in 0..4 {
                out[c] += px[at + c] as f32 * w;
            }
        }
    }
    out
}

/// Share of the canvas the tile takes; the rest is air, as in macOS icons.
pub const TILE: f32 = 0.8;

/// An `n`×`n` icon as an `out`×`out` one: tile, air around it and all.
pub fn tile(px: &[u8], n: usize, out: usize, dark: bool) -> Vec<u8> {
    assert_eq!(px.len(), n * n * 4);
    let full = fills(px, n);
    let (bx, by, side) = if full { (0, 0, n) } else { bounds(px, n).unwrap_or((0, 0, n)) };
    // The picture inside the tile, as a share of the tile.
    let part = if full { 1.0 } else { 0.74 };
    let (top, bottom) = if dark { ([64.0, 60.0, 58.0], [38.0, 35.0, 34.0]) } else { ([255.0, 255.0, 255.0], [236.0, 232.0, 230.0]) };
    let mut res = Vec::with_capacity(out * out * 4);
    let margin = (1.0 - TILE) / 2.0;
    let step = side as f32 / (out as f32 * TILE * part);
    // Average several points when the picture gets smaller, or thin lines fall apart.
    let taps = (step.ceil() as i32).clamp(1, 4);
    for y in 0..out {
        for x in 0..out {
            let (u, v) = (((x as f32 + 0.5) / out as f32 - margin) / TILE, ((y as f32 + 0.5) / out as f32 - margin) / TILE);
            let cover = squircle(u, v, 2.0 / (out as f32 * TILE) * 1.2);
            if cover <= 0.0 {
                res.extend_from_slice(&[0; 4]);
                continue;
            }
            let back: [f32; 3] = std::array::from_fn(|c| top[c] + (bottom[c] - top[c]) * v.clamp(0.0, 1.0));
            let (sx, sy) = (bx as f32 + ((u - 0.5) / part + 0.5) * side as f32, by as f32 + ((v - 0.5) / part + 0.5) * side as f32);
            let mut p = [0.0; 4];
            for j in 0..taps {
                for i in 0..taps {
                    let o = |k: i32| ((k as f32 + 0.5) / taps as f32 - 0.5) * step;
                    let s = sample(px, n, sx + o(i), sy + o(j));
                    for c in 0..4 {
                        p[c] += s[c] / (taps * taps) as f32;
                    }
                }
            }
            for c in 0..3 {
                res.push(((p[c] + back[c] * (1.0 - p[3] / 255.0)) * cover).round().clamp(0.0, 255.0) as u8);
            }
            res.push((255.0 * cover).round() as u8);
        }
    }
    res
}

/// Three box blurs, which together look like a Gaussian one. Edges are repeated outwards.
pub fn blur(px: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let mut line = vec![[0u32; 4]; w.max(h)];
    let mut pass = |start: usize, step: usize, n: usize| {
        for (i, l) in line[..n].iter_mut().enumerate() {
            *l = std::array::from_fn(|c| px[(start + i * step) * 4 + c] as u32);
        }
        let at = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
        let (r, size) = (radius as isize, 2 * radius as u32 + 1);
        let mut sum = [0u32; 4];
        for i in -r..=r {
            (0..4).for_each(|c| sum[c] += at(i)[c]);
        }
        for i in 0..n {
            let (new, old) = (at(i as isize + r + 1), at(i as isize - r));
            for c in 0..4 {
                px[(start + i * step) * 4 + c] = ((sum[c] + size / 2) / size) as u8;
                sum[c] = sum[c] + new[c] - old[c];
            }
        }
    };
    for _ in 0..3 {
        (0..h).for_each(|y| pass(y * w, 1, w));
        (0..w).for_each(|x| pass(x, w, h));
    }
}

/// Colours pushed away from grey, as the material behind macOS panels does.
pub fn enrich(px: &mut [u8], by: f32) {
    for p in px.as_chunks_mut::<4>().0 {
        let grey = 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32;
        for c in &mut p[..3] {
            *c = (grey + (*c as f32 - grey) * by).clamp(0.0, 255.0) as u8;
        }
    }
}

/// What `tone` does in `lens.hlsl`: dims pixels brighter than that, or below zero lifts dark ones.
pub fn tone(px: &mut [u8], by: f32) {
    for p in px.as_chunks_mut::<4>().0 {
        let far = |c: u8| if by < 0.0 { 255 - c } else { c } as f32;
        let light = |c: u8| (far(c) / 255.0).powi(2);
        let l = light(p[0]) * 0.0722 + light(p[1]) * 0.7152 + light(p[2]) * 0.2126;
        let less = (1.0 + (l / by.abs()).powi(4)).powf(-0.125);
        for c in &mut p[..3] {
            let v = (far(*c) * less).round() as u8;
            *c = if by < 0.0 { 255 - v } else { v };
        }
    }
}

/// How bright a picture is on average, 0 to 1.
pub fn brightness(px: &[u8]) -> f32 {
    let p = px.as_chunks::<4>().0;
    p.iter().map(|p| 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32).sum::<f32>() / 255.0 / p.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(px: &[u8], n: usize, x: f32, y: f32) -> [u8; 4] {
        let i = ((y * n as f32) as usize * n + (x * n as f32) as usize) * 4;
        px[i..i + 4].try_into().unwrap()
    }
    #[test]
    fn a_full_square_loses_only_its_corners() {
        let t = tile(&[10, 20, 200, 255].repeat(64 * 64), 64, 128, false);
        assert_eq!(at(&t, 128, 0.5, 0.5), [10, 20, 200, 255]);
        assert_eq!(at(&t, 128, 0.5, 0.12), [10, 20, 200, 255]);
        assert_eq!(at(&t, 128, 0.12, 0.12)[3], 0);
        assert_eq!(at(&t, 128, 0.09, 0.5)[3], 0);
    }
    #[test]
    fn anything_else_gets_a_tile() {
        // A small red dot in one corner of a large empty icon.
        let mut px = vec![0u8; 64 * 64 * 4];
        for y in 2..12 {
            for x in 2..12 {
                px[(y * 64 + x) * 4..][..4].copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        let t = tile(&px, 64, 128, false);
        assert_eq!(at(&t, 128, 0.5, 0.5), [0, 0, 255, 255], "centred and enlarged");
        let rim = at(&t, 128, 0.5, 0.12);
        assert!(rim[3] == 255 && rim[0] > 220, "{rim:?}");
        assert!(at(&tile(&px, 64, 128, true), 128, 0.5, 0.12)[0] < 80);
        // Nothing to see at all is a bare tile, not a crash.
        assert_eq!(at(&tile(&[0; 16 * 16 * 4], 16, 32, false), 32, 0.5, 0.5)[3], 255);
    }
    #[test]
    fn tone_only_changes_what_writing_would_drown_in() {
        let mut px = [255, 255, 255, 255, 198, 104, 32, 255, 0, 0, 0, 255];
        tone(&mut px, 0.2);
        assert!((105..=117).contains(&px[0]), "white is dimmed to {}", px[0]);
        assert!(px[4] >= 185 && px[5] >= 97, "blue stays blue: {:?}", &px[4..7]);
        assert_eq!(px[8..], [0, 0, 0, 255]);
        let mut px = [255, 255, 255, 255, 0, 0, 0, 255];
        tone(&mut px, -0.2);
        assert_eq!(px[..4], [255; 4]);
        assert!(px[4] >= 138, "black is lifted to {}", px[4]);
    }
    #[test]
    fn blur_keeps_the_amount_of_light() {
        let mut px = [100u8, 100, 100, 255].repeat(40 * 20);
        blur(&mut px, 40, 20, 6);
        assert!(px.iter().all(|v| *v == 100 || *v == 255));
        px[(10 * 40 + 20) * 4] = 255;
        blur(&mut px, 40, 20, 2);
        assert!(px[(10 * 40 + 20) * 4] < 120);
        blur(&mut px[..4], 1, 1, 9);
    }
}
