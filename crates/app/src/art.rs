//! Icons of our own, for the things every Dock has. Drawn here, so no artwork is borrowed.
use crate::sys::apps::SIZE;
use rusty_core::icon;
use smooth_compose::*;
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;

/// The four panes of Windows.
pub fn logo(p: &Painter, r: Rect, color: Color) {
    let gap = (r.w / 20.0).round().max(1.0);
    let n = (r.w - gap) / 2.0;
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        p.fill(rect(r.x + x * (n + gap), r.y + y * (n + gap), n, n), 0.0, color);
    }
}

fn draw(gfx: &Gfx, on_tile: bool, f: impl FnOnce(&mut Painter)) -> Option<Rc<Bitmap>> {
    let n = SIZE as u32;
    let px = gfx.offscreen(n, n, n as f32 / 100.0, f).ok()?;
    Some(Bitmap::new(n, n, if on_tile { icon::tile(&px, SIZE, SIZE, false) } else { px }))
}

pub fn launchpad(gfx: &Gfx) -> Option<Rc<Bitmap>> {
    draw(gfx, true, |p| {
        p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0xfafafc)), (1.0, rgb(0xd4d6dc))], false);
        let c = [0xff5f57, 0xff9f0a, 0xffd60a, 0x30d158, 0x40c8e0, 0x0a84ff, 0x5e5ce6, 0xbf5af2, 0xff375f];
        for (i, c) in c.iter().enumerate() {
            let r = rect(20.0 + (i % 3) as f32 * 21.5, 20.0 + (i / 3) as f32 * 21.5, 17.0, 17.0);
            p.fill_gradient(r, 4.6, &[(0.0, rgb(*c).mix(Color::WHITE, 0.25)), (1.0, rgb(*c))], false);
        }
    })
}
pub fn downloads(gfx: &Gfx) -> Option<Rc<Bitmap>> {
    draw(gfx, false, |p| {
        p.fill(rect(10.0, 18.0, 36.0, 24.0), 7.0, rgb(0x3aa0e8));
        p.fill_gradient(rect(10.0, 26.0, 80.0, 58.0), 9.0, &[(0.0, rgb(0x7fd0ff)), (1.0, rgb(0x46aef0))], false);
        p.svg_line("M50 40 L50 66 M39 56 L50 67 L61 56", p.area(), 100.0, 5.0, rgb(0x1c75b8));
    })
}
pub fn trash(gfx: &Gfx, full: bool) -> Option<Rc<Bitmap>> {
    draw(gfx, false, |p| {
        let a = p.area();
        let edge = rgb(0xf4f6f8);
        if full {
            p.svg("M30 26 L42 10 L52 18 L64 9 L72 26 Z", a, 100.0, Color::WHITE.alpha(0.95));
            p.svg_line("M42 10 L47 24 M64 9 L58 24", a, 100.0, 1.2, rgb(0xb8bec6));
        }
        p.svg("M19 24 L81 24 L74 85 Q73.5 90 68 90 L32 90 Q26.5 90 26 85 Z", a, 100.0, rgb(0xdfe5ea).alpha(0.62));
        for x in [0.0f32, 1.0, 2.0, 3.0, 4.0] {
            let (top, foot) = (29.0 + x * 10.5, 33.5 + x * 8.25);
            p.svg_line(&format!("M{top} 30 L{foot} 84"), a, 100.0, 1.6, Color::WHITE.alpha(0.75));
        }
        p.svg_line("M19 24 L81 24 L74 85 Q73.5 90 68 90 L32 90 Q26.5 90 26 85 Z", a, 100.0, 1.6, edge.alpha(0.9));
        p.fill(rect(15.0, 20.0, 70.0, 7.0), 3.5, edge);
    })
}
