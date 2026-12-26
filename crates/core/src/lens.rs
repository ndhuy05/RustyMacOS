//! The Dock's magnification. Icons near the pointer grow and push the others aside, while the
//! point under the pointer stays where it is. So what is under the pointer can be looked up in
//! the resting layout, however much the Dock is stretched.
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    /// How far from the pointer icons still grow.
    pub reach: f32,
    /// How much larger the icon under the pointer gets: 0.6 is 160 %.
    pub grow: f32,
}

impl Lens {
    /// How large something is that rests `d` away from the pointer.
    pub fn size(&self, d: f32) -> f32 {
        let u = d.clamp(-self.reach, self.reach);
        1.0 + self.grow * (0.5 + 0.5 * (PI * u / self.reach).cos())
    }
    /// Where it is shown, seen from the pointer: the integral of `size`.
    pub fn place(&self, d: f32) -> f32 {
        let u = d.clamp(-self.reach, self.reach);
        d + self.grow * (u / 2.0 + self.reach / (2.0 * PI) * (PI * u / self.reach).sin())
    }
    /// Where something is shown that rests at `at`, with the pointer at `p` and `k` of the effect on.
    pub fn shown(&self, at: f32, p: f32, k: f32) -> f32 {
        at + k * (self.place(at - p) - (at - p))
    }
    /// The same two as formulas for the compositor. `at` is a resting place there; `l.p` is the
    /// pointer and `l.k` how much of the effect is on, 0 to 1.
    pub fn size_expr(&self, at: &str) -> String {
        let (r, g) = (self.reach, self.grow);
        format!("(1 + l.k * {g} * (0.5 + 0.5 * Cos(Pi * Clamp({at} - l.p, -{r}, {r}) / {r})))")
    }
    pub fn place_expr(&self, at: &str) -> String {
        let (r, g) = (self.reach, self.grow);
        let u = format!("Clamp({at} - l.p, -{r}, {r})");
        format!("({at} + l.k * {g} * ({u} / 2 + {} * Sin(Pi * {u} / {r})))", r / (2.0 * PI))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const L: Lens = Lens { reach: 150.0, grow: 0.7 };

    #[test]
    fn the_point_under_the_pointer_stays() {
        assert_eq!(L.place(0.0), 0.0);
        assert!((L.size(0.0) - 1.7).abs() < 1e-6);
        assert!((L.size(150.0) - 1.0).abs() < 1e-6 && (L.size(900.0) - 1.0).abs() < 1e-6);
    }
    #[test]
    fn neighbours_never_overlap() {
        let slot = 56.0;
        for p in 0..56 {
            for i in -8..8 {
                let (a, b) = (i as f32 * slot - p as f32, (i + 1) as f32 * slot - p as f32);
                let room = L.place(b) - L.place(a);
                let need = 50.0 * (L.size(a) + L.size(b)) / 2.0;
                assert!(room >= need, "icons {i} and {} at {p}: {room} < {need}", i + 1);
            }
        }
    }
    #[test]
    fn half_the_effect_moves_half_the_way() {
        assert_eq!(L.shown(400.0, 330.0, 0.0), 400.0);
        assert_eq!(L.shown(400.0, 330.0, 1.0), 330.0 + L.place(70.0));
        assert_eq!(L.shown(400.0, 330.0, 0.5), (400.0 + L.shown(400.0, 330.0, 1.0)) / 2.0);
    }
    #[test]
    fn far_icons_only_move() {
        assert!((L.place(400.0) - L.place(300.0) - 100.0).abs() < 1e-3);
        assert!((L.place(-300.0) + L.place(300.0)).abs() < 1e-3);
    }
}
