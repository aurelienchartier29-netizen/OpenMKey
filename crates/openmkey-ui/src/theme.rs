//! Dynamic Material 3 tonal palette (tone = CIELAB L*, hue/chroma in LCh — close to HCT).

use slint::Color;

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn linear_to_srgb(c: f64) -> f64 {
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}
const XN: f64 = 0.95047;
const ZN: f64 = 1.08883;

fn lab_f(t: f64) -> f64 {
    let d = 6.0 / 29.0;
    if t > d * d * d {
        t.cbrt()
    } else {
        t / (3.0 * d * d) + 4.0 / 29.0
    }
}
fn lab_finv(t: f64) -> f64 {
    let d = 6.0 / 29.0;
    if t > d {
        t * t * t
    } else {
        3.0 * d * d * (t - 4.0 / 29.0)
    }
}

/// sRGB (0..255) → (L, C, h°)
pub fn rgb_to_lch(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let (r, g, b) = (
        srgb_to_linear(r as f64 / 255.0),
        srgb_to_linear(g as f64 / 255.0),
        srgb_to_linear(b as f64 / 255.0),
    );
    let x = 0.4124564 * r + 0.3575761 * g + 0.1804375 * b;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = 0.0193339 * r + 0.1191920 * g + 0.9503041 * b;
    let (fx, fy, fz) = (lab_f(x / XN), lab_f(y), lab_f(z / ZN));
    let l = 116.0 * fy - 16.0;
    let a = 500.0 * (fx - fy);
    let bb = 200.0 * (fy - fz);
    let c = (a * a + bb * bb).sqrt();
    let h = bb.atan2(a).to_degrees().rem_euclid(360.0);
    (l, c, h)
}

fn lch_to_rgb_raw(l: f64, c: f64, h: f64) -> (f64, f64, f64) {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let (x, y, z) = (XN * lab_finv(fx), lab_finv(fy), ZN * lab_finv(fz));
    let r = 3.2404542 * x - 1.5371385 * y - 0.4985314 * z;
    let g = -0.9692660 * x + 1.8760108 * y + 0.0415560 * z;
    let bl = 0.0556434 * x - 0.2040259 * y + 1.0572252 * z;
    (r, g, bl)
}

/// Colour with the given tone/hue, reducing chroma until it fits in sRGB.
pub fn tone(h: f64, c: f64, t: f64) -> Color {
    let inside = |c: f64| {
        let (r, g, b) = lch_to_rgb_raw(t, c, h);
        let e = 1e-4;
        (-e..=1.0 + e).contains(&r) && (-e..=1.0 + e).contains(&g) && (-e..=1.0 + e).contains(&b)
    };
    let (mut lo, mut hi) = (0.0, c);
    if !inside(hi) {
        for _ in 0..22 {
            let mid = (lo + hi) / 2.0;
            if inside(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        hi = lo;
    }
    let (r, g, b) = lch_to_rgb_raw(t, hi, h);
    let q = |v: f64| (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
    Color::from_rgb_u8(q(r), q(g), q(b))
}

pub fn hsv(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let q = |v: f32| ((v + m) * 255.0).round() as u8;
    Color::from_rgb_u8(q(r), q(g), q(b))
}

pub struct Scheme(pub Vec<(&'static str, Color)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Light,
    Dark,
    /// Dark with pure-black surfaces for OLED screens.
    Amoled,
}

/// "Vibrant" variant used by M3 Expressive: high-chroma primary, tertiary rotated.
pub fn scheme(seed: (u8, u8, u8), mode: Mode) -> Scheme {
    let dark = mode != Mode::Light;
    let (_, c0, h) = rgb_to_lch(seed.0, seed.1, seed.2);
    let pc = c0.max(56.0);
    let p = |t: f64| tone(h, pc, t);
    let s = |t: f64| tone(h + 12.0, 26.0, t);
    let tt = |t: f64| tone(h + 55.0, 44.0, t);
    let n = |t: f64| tone(h, 7.0, t);
    let nv = |t: f64| tone(h, 13.0, t);
    let e = |t: f64| tone(30.0, 70.0, t);
    let v = if dark {
        vec![
            ("primary", p(80.0)),
            ("on-primary", p(20.0)),
            ("primary-container", p(30.0)),
            ("on-primary-container", p(92.0)),
            ("secondary", s(80.0)),
            ("on-secondary", s(20.0)),
            ("secondary-container", s(30.0)),
            ("on-secondary-container", s(90.0)),
            ("tertiary", tt(80.0)),
            ("on-tertiary", tt(20.0)),
            ("tertiary-container", tt(30.0)),
            ("on-tertiary-container", tt(90.0)),
            ("error", e(80.0)),
            ("on-error", e(20.0)),
            ("error-container", e(30.0)),
            ("on-error-container", e(90.0)),
            ("surface", n(6.0)),
            ("surface-bright", n(24.0)),
            ("surface-container-lowest", n(4.0)),
            ("surface-container-low", n(10.0)),
            ("surface-container", n(12.0)),
            ("surface-container-high", n(17.0)),
            ("surface-container-highest", n(22.0)),
            ("on-surface", n(92.0)),
            ("on-surface-variant", nv(80.0)),
            ("outline", nv(60.0)),
            ("outline-variant", nv(30.0)),
            ("inverse-surface", n(90.0)),
            ("inverse-on-surface", n(20.0)),
            ("inverse-primary", p(40.0)),
            ("success", tone(145.0, 60.0, 80.0)),
            ("warning", tone(80.0, 70.0, 80.0)),
        ]
    } else {
        vec![
            ("primary", p(40.0)),
            ("on-primary", p(100.0)),
            ("primary-container", p(90.0)),
            ("on-primary-container", p(18.0)),
            ("secondary", s(40.0)),
            ("on-secondary", s(100.0)),
            ("secondary-container", s(88.0)),
            ("on-secondary-container", s(16.0)),
            ("tertiary", tt(40.0)),
            ("on-tertiary", tt(100.0)),
            ("tertiary-container", tt(90.0)),
            ("on-tertiary-container", tt(14.0)),
            ("error", e(40.0)),
            ("on-error", e(100.0)),
            ("error-container", e(90.0)),
            ("on-error-container", e(12.0)),
            ("surface", n(98.0)),
            ("surface-bright", n(98.0)),
            ("surface-container-lowest", n(100.0)),
            ("surface-container-low", n(96.0)),
            ("surface-container", n(94.0)),
            ("surface-container-high", n(92.0)),
            ("surface-container-highest", n(89.0)),
            ("on-surface", n(10.0)),
            ("on-surface-variant", nv(30.0)),
            ("outline", nv(50.0)),
            ("outline-variant", nv(80.0)),
            ("inverse-surface", n(20.0)),
            ("inverse-on-surface", n(95.0)),
            ("inverse-primary", p(80.0)),
            ("success", tone(145.0, 60.0, 40.0)),
            ("warning", tone(70.0, 70.0, 45.0)),
        ]
    };
    let mut v = v;
    if mode == Mode::Amoled {
        for (name, c) in v.iter_mut() {
            let t = match *name {
                "surface" | "surface-container-lowest" => 0.0,
                "surface-container-low" => 4.0,
                "surface-container" => 6.0,
                "surface-container-high" => 10.0,
                "surface-container-highest" => 15.0,
                "surface-bright" => 18.0,
                _ => continue,
            };
            *c = if t == 0.0 {
                Color::from_rgb_u8(0, 0, 0)
            } else {
                n(t)
            };
        }
    }
    Scheme(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amoled_is_black() {
        let s = scheme((0x67, 0x50, 0xA4), Mode::Amoled);
        let surface = s.0.iter().find(|(n, _)| *n == "surface").unwrap().1;
        assert_eq!((surface.red(), surface.green(), surface.blue()), (0, 0, 0));
        let light = scheme((0x67, 0x50, 0xA4), Mode::Light);
        assert!(
            light
                .0
                .iter()
                .find(|(n, _)| *n == "surface")
                .unwrap()
                .1
                .red()
                > 200
        );
    }
    #[test]
    fn roundtrip_tone() {
        let (l, _, _) = rgb_to_lch(0x67, 0x50, 0xA4);
        assert!((l - 40.0).abs() < 5.0);
        let c = tone(300.0, 40.0, 50.0);
        let (l2, _, _) = rgb_to_lch(c.red(), c.green(), c.blue());
        assert!((l2 - 50.0).abs() < 1.0);
    }
}
