//! Where windows go in Mission Control, and the days of a month.
use smooth_shapes::{rect, Rect};

/// How many columns this wide fit into `room`.
pub fn columns(room: f32, wide: f32, most: usize) -> usize {
    ((room / wide) as usize).clamp(1, most)
}

/// Places for windows of these sizes inside `area`, in rows, all at one scale and as large as
/// possible but never larger than they are. The order stays. Neighbours keep `gap` apart, and rows
/// `below`.
pub fn arrange(sizes: &[(f32, f32)], area: Rect, (gap, below): (f32, f32)) -> Vec<Rect> {
    let n = sizes.len();
    if n == 0 {
        return vec![];
    }
    let rows = |count: usize| -> Vec<&[(f32, f32)]> { sizes.chunks(n.div_ceil(count)).collect() };
    let scale = |rows: &[&[(f32, f32)]]| {
        let high: f32 = rows.iter().map(|r| r.iter().map(|s| s.1).fold(1.0, f32::max)).sum();
        let tall = (area.h - below * (rows.len() - 1) as f32) / high;
        rows.iter().map(|r| (area.w - gap * (r.len() - 1) as f32) / r.iter().map(|s| s.0).sum::<f32>().max(1.0)).fold(tall, f32::min).clamp(0.01, 1.0)
    };
    let count = (1..=n).max_by(|a, b| scale(&rows(*a)).total_cmp(&scale(&rows(*b))).then(b.cmp(a))).unwrap_or(1);
    let rows = rows(count);
    let k = scale(&rows);
    let high = |r: &[(f32, f32)]| r.iter().map(|s| s.1 * k).fold(0.0, f32::max);
    let total: f32 = rows.iter().map(|r| high(r)).sum::<f32>() + below * (rows.len() - 1) as f32;
    let mut y = area.y + (area.h - total) / 2.0;
    let mut out = Vec::with_capacity(n);
    for r in rows {
        let wide: f32 = r.iter().map(|s| s.0 * k).sum::<f32>() + gap * (r.len() - 1) as f32;
        let mut x = area.x + (area.w - wide) / 2.0;
        for s in r {
            out.push(rect(x, y + (high(r) - s.1 * k) / 2.0, s.0 * k, s.1 * k));
            x += s.0 * k + gap;
        }
        y += high(r) + below;
    }
    out
}

/// Day of the week of the first of the month, Sunday being 0, and how many days it has.
pub fn month(year: i32, month: u32) -> (u32, u32) {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [31, 28 + leap as u32, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(month as usize - 1) % 12];
    // Sakamoto's method.
    let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][(month as usize - 1) % 12];
    let y = if month < 3 { year - 1 } else { year };
    (((y + y / 4 - y / 100 + y / 400 + shift + 1) % 7) as u32, days)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn columns_fit_a_narrow_screen() {
        assert_eq!([1920.0, 720.0, 60.0, -5.0].map(|w| columns(w, 114.75, 7)), [7, 6, 1, 1]);
    }
    #[test]
    fn windows_fit_and_keep_apart() {
        let area = rect(100.0, 50.0, 1700.0, 900.0);
        for n in 1..14 {
            let sizes: Vec<_> = (0..n).map(|i| (400.0 + 300.0 * (i % 4) as f32, 300.0 + 200.0 * (i % 3) as f32)).collect();
            let out = arrange(&sizes, area, (13.0, 38.0));
            assert_eq!(out.len(), n);
            for (i, a) in out.iter().enumerate() {
                assert!(a.x >= area.x - 0.5 && a.right() <= area.right() + 0.5 && a.y >= area.y - 0.5 && a.bottom() <= area.bottom() + 0.5, "{n}: {a:?}");
                assert!((a.w / a.h - sizes[i].0 / sizes[i].1).abs() < 0.01);
                for b in &out[i + 1..] {
                    assert!(a.right() + 12.9 <= b.x || a.bottom() + 37.9 <= b.y, "{n}: {a:?} {b:?}");
                }
            }
        }
        assert_eq!(arrange(&[(200.0, 100.0)], area, (13.0, 38.0))[0].w, 200.0, "never enlarged");
        assert!(arrange(&[], area, (13.0, 38.0)).is_empty());
    }
    #[test]
    fn months() {
        assert_eq!(month(2026, 12), (2, 31));
        assert_eq!(month(2024, 2), (4, 29));
        assert_eq!(month(2100, 2).1, 28);
        assert_eq!(month(2027, 1), (5, 31));
    }
}
