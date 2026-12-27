//! The pictures in Control Center. Drawn here, in points around their middle, so none is borrowed.
use smooth_compose::Painter;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};

#[derive(Clone, Copy, PartialEq)]
pub enum Sign {
    Wifi,
    Bluetooth,
    Nearby,
    Moon,
    Windows,
    Cast,
    Half,
    Dock,
    Dim,
    Bright,
    Quiet,
    Loud,
    Clear,
    Solid,
    Output,
    Play,
    Pause,
    Back,
    Next,
}

const WIFI: &str = "M-9.89 -3.2 C-4.32 -8.4 4.32 -8.4 9.89 -3.2 L8.05 -1.23 C3.51 -5.46 -3.51 -5.46 -8.05 -1.23 Z M-6.48 0.45 C-2.83 -2.95 2.83 -2.95 6.48 0.45 L4.64 2.43 C2.03 -0.01 -2.03 -0.01 -4.64 2.43 Z M-3.21 3.96 C-1.4 2.28 1.4 2.28 3.21 3.96 L0 7.4 Z";
const BLUETOOTH: &str = "M-5.2 -3.6 L4.1 4.2 L-0.7 8 L-0.7 -7.9 L4.1 -4.1 L-5.2 3.7";
const MOON: &str = "M-2.97 -7.82 C-6.6 -6.43 -8.86 -2.8 -8.52 1.07 C-8.17 4.94 -5.3 8.12 -1.48 8.85 C2.34 9.57 6.17 7.68 7.92 4.21 Q8.23 3.52 7.41 3.59 C4.58 3.71 1.85 2.57 -0.04 0.48 C-1.94 -1.62 -2.8 -4.45 -2.4 -7.25 Q-2.25 -8.06 -2.97 -7.82 Z";
const BEHIND: &str = "M7.35 -6.9 L7.35 -7.5 Q7.35 -10.1 4.75 -10.1 L-9.75 -10.1 Q-12.35 -10.1 -12.35 -7.5 L-12.35 2.5 Q-12.35 5.1 -9.75 5.1 L-8.9 5.1";
const HALF: &str = "M11.2 0 C11.2 -6.19 6.19 -11.2 0 -11.2 C-6.19 -11.2 -11.2 -6.19 -11.2 0 C-11.2 6.19 -6.19 11.2 0 11.2 C6.19 11.2 11.2 6.19 11.2 0 Z M0 -8.6 C-4.75 -8.6 -8.6 -4.75 -8.6 0 C-8.6 4.75 -4.75 8.6 0 8.6 L0 4.3 C2.37 4.3 4.3 2.37 4.3 0 C4.3 -2.37 2.37 -4.3 0 -4.3 Z M0 -4.3 C-2.37 -4.3 -4.3 -2.37 -4.3 0 C-4.3 2.37 -2.37 4.3 0 4.3 Z";
const AROUND_BOLT: &str = "M2.6 -9.2 L-7.2 1.3 L-6.6 2.5 L-2.4 2.5 L-4.6 8.4 L-2.6 9.2 L7.2 -1.3 L6.6 -2.5 L2.4 -2.5 L4.6 -8.4 Z";
const BOLT: &str = "M2.3 -6.8 L-4.7 0.7 Q-5.1 1.2 -4.4 1.2 L-0.6 1.2 L-2.6 6.4 Q-2.8 7.2 -2.2 6.7 L4.8 -0.8 Q5.2 -1.3 4.5 -1.3 L0.7 -1.3 L2.7 -6.5 Q2.9 -7.3 2.3 -6.8 Z";
const SPEAKER: &str = "M-3.8 -1.15 Q-3.8 -2.35 -2.6 -2.35 L-1.1 -2.35 Q-0.6 -2.35 -0.23 -2.68 L2.93 -5.47 Q3.75 -6.2 3.75 -5.1 L3.75 5.1 Q3.75 6.2 2.93 5.47 L-0.23 2.68 Q-0.6 2.35 -1.1 2.35 L-2.6 2.35 Q-3.8 2.35 -3.8 1.15 Z";
const PLAY: &str = "M-8 -8.6 Q-8 -11 -5.94 -9.76 L8.24 -1.24 Q10.3 0 8.24 1.24 L-5.94 9.76 Q-8 11 -8 8.6 Z";
const BACK: &str =
    "M-0.84 -6.2 Q0.2 -6.8 0.2 -5.6 L0.2 5.6 Q0.2 6.8 -0.84 6.2 L-10.46 0.6 Q-11.5 0 -10.46 -0.6 Z M10.16 -6.2 Q11.2 -6.8 11.2 -5.6 L11.2 5.6 Q11.2 6.8 10.16 6.2 L0.54 0.6 Q-0.5 0 0.54 -0.6 Z";
const NEXT: &str =
    "M-10.16 -6.2 Q-11.2 -6.8 -11.2 -5.6 L-11.2 5.6 Q-11.2 6.8 -10.16 6.2 L-0.54 0.6 Q0.5 0 -0.54 -0.6 Z M0.84 -6.2 Q-0.2 -6.8 -0.2 -5.6 L-0.2 5.6 Q-0.2 6.8 0.84 6.2 L10.46 0.6 Q11.5 0 10.46 -0.6 Z";
const FOOT: &str = "M-0.45 1.64 Q0 1.1 0.45 1.64 L4.15 6.06 Q4.6 6.6 3.9 6.6 L-3.9 6.6 Q-4.6 6.6 -4.15 6.06 Z";

impl Sign {
    /// `soft` is for the parts of some that matter less.
    pub fn draw(self, p: &Painter, x: f32, y: f32, ink: Color, soft: Color) {
        let area = |d: &str, dx: f32| p.svg(d, rect(x + dx, y, 1.0, 1.0), 1.0, ink);
        let line = |d: &str, width: f32, col: Color| p.svg_line(d, rect(x, y, 1.0, 1.0), 1.0, width, col);
        let horn = |x: f32| p.svg(SPEAKER, rect(x, y, 1.18, 1.18), 1.0, ink);
        let around = |n: u8| (0..n).map(move |i| (f32::from(i) / f32::from(n) * std::f32::consts::TAU).sin_cos());
        match self {
            Sign::Wifi => area(WIFI, 0.0),
            Sign::Bluetooth => line(BLUETOOTH, 1.8, ink),
            Sign::Nearby => p.icon('\u{F3E2}', rect(x - 10.0, y - 10.0, 20.0, 20.0), 20.0, ink),
            Sign::Moon => area(MOON, 0.0),
            Sign::Windows => {
                for i in 0..3u8 {
                    p.fill(rect(x - 13.9, y - 9.0 + 7.2 * f32::from(i), 4.4, 4.4), 1.0, ink);
                }
                p.stroke(rect(x - 6.2, y - 8.8, 20.4, 18.4), 3.4, 2.35, soft);
            }
            Sign::Cast => {
                line(BEHIND, 2.3, ink);
                p.stroke(rect(x - 7.9, y - 5.9, 22.0, 17.4), 3.6, 2.3, ink);
            }
            Sign::Half => area(HALF, 0.0),
            Sign::Dock => {
                p.stroke(rect(x - 12.8, y - 10.1, 25.6, 20.2), 3.8, 2.2, soft);
                p.fill(rect(x - 10.6, y - 6.1, 21.2, 1.6), 0.0, soft);
                p.fill(rect(x - 7.8, y + 2.6, 15.6, 3.6), 1.2, ink);
            }
            Sign::Dim => {
                p.circle(x, y, 3.95, ink);
                around(8).for_each(|(s, c)| p.circle(x + s * 6.75, y + c * 6.75, 0.85, ink));
            }
            Sign::Bright => {
                p.circle(x, y, 3.95, ink);
                around(8).for_each(|(s, c)| line(&format!("M{} {} L{} {}", s * 6.1, c * 6.1, s * 7.6, c * 7.6), 1.5, ink));
            }
            Sign::Clear => p.stroke(rect(x - 6.6, y - 5.0, 13.2, 10.0), 3.2, 1.5, ink),
            Sign::Solid => p.fill(rect(x - 7.3, y - 5.7, 14.6, 11.4), 3.9, ink),
            Sign::Quiet => horn(x),
            Sign::Loud => {
                horn(x - 5.9);
                [3.0, 6.3, 9.8].into_iter().for_each(|r| p.arc(x - 0.2, y, r, 0.95, 0.13, 0.37, ink));
            }
            Sign::Output => {
                [2.5, 4.2, 5.95].into_iter().for_each(|r| p.arc(x, y, r, 0.95, 0.625, 1.375, ink));
                area(FOOT, 0.0);
            }
            Sign::Play => area(PLAY, 0.0),
            Sign::Pause => [-7.0, 1.6].into_iter().for_each(|at| p.fill(rect(x + at, y - 9.5, 5.4, 19.0), 1.6, ink)),
            Sign::Back => area(BACK, 0.0),
            Sign::Next => area(NEXT, 0.0),
        }
    }
}

/// The waves in the menu bar. The outer ones are dim when the signal is weak.
pub fn waves(p: &Painter, x: f32, y: f32, bars: u8, ink: Color) {
    let lit = [0, 1, 1, 2, 3, 3][bars.min(5) as usize];
    for (i, part) in WIFI.split_inclusive('Z').rev().enumerate() {
        p.svg(part.trim(), rect(x, y, 0.83, 0.83), 1.0, if i < lit { ink } else { ink.alpha(ink.a * 0.35) });
    }
}
/// The outline of a box with round corners.
fn round(r: Rect, q: f32) -> String {
    let (l, t, e, b, k) = (r.x, r.y, r.right(), r.bottom(), q * 0.448);
    let [lq, tq, eq, bq] = [l + q, t + q, e - q, b - q];
    let [lk, tk, ek, bk] = [l + k, t + k, e - k, b - k];
    format!("M{lq} {t} L{eq} {t} C{ek} {t} {e} {tk} {e} {tq} L{e} {bq} C{e} {bk} {ek} {b} {eq} {b} L{lq} {b} C{lk} {b} {l} {bk} {l} {bq} L{l} {tq} C{l} {tk} {lk} {t} {lq} {t} Z")
}
/// Two switches, one off and one on.
pub fn switches(p: &Painter, x: f32, y: f32, ink: Color) {
    p.stroke(rect(x - 6.6, y - 6.8, 13.2, 6.6), 3.3, 1.2, ink);
    p.fill(rect(x - 4.8, y - 5.1, 5.0, 3.2), 1.6, ink);
    // Filled, with a hole where its knob is.
    let (bar, hole) = (round(rect(-6.6, 0.7, 13.2, 5.8), 2.9), round(rect(-0.1, 2.0, 5.4, 3.2), 1.6));
    p.svg(&(bar + &hole), rect(x, y, 1.0, 1.0), 1.0, ink);
}
/// As full as it is; the rest is dim.
pub fn battery(p: &mut Painter, x: f32, y: f32, level: f32, charging: bool, full: Color, ink: Color) {
    let r = rect(-11.5, -6.0, 23.0, 12.0);
    let body = round(r, 3.9) + if charging { AROUND_BOLT } else { "" };
    let dim = ink.alpha(ink.a * 0.4);
    for (from, to, col) in [(0.0, level, full), (level, 1.0, dim)] {
        p.clip(rect(x + r.x + r.w * from, y + r.y, r.w * (to - from), r.h));
        p.svg(&body, rect(x, y, 1.0, 1.0), 1.0, col);
        p.unclip();
    }
    if charging {
        p.svg(BOLT, rect(x, y, 1.0, 1.0), 1.0, ink);
    }
    p.fill(rect(x + r.right() + 0.9, y - 1.9, 1.5, 3.8), 0.75, dim);
}
