//! Colours as people write them (D-563): sRGB with alpha, and conversions
//! to and from HSV (the colour picker's square), HSL, Oklab and OKLCH
//! (Björn Ottosson's, as CSS Color 4 has them), and hex with alpha.
//!
//! The colour itself is kept as sRGB, each channel 0 to 1, with alpha.
//! OKLCH and Oklab can name colours sRGB can't show: those are brought into
//! sRGB by lowering their chroma (CSS's gamut mapping, simplified to a
//! search on chroma), so the colour shown is the nearest one sRGB has at
//! that lightness and hue.

/// sRGB (each 0 to 1, gamma-encoded as CSS's) and alpha (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// How a colour is written: the colour picker's formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Hex,
    Rgb,
    Hsl,
    Oklch,
    Oklab,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::Hex,
        Format::Rgb,
        Format::Hsl,
        Format::Oklch,
        Format::Oklab,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Format::Hex => "HEX",
            Format::Rgb => "RGB",
            Format::Hsl => "HSL",
            Format::Oklch => "OKLCH",
            Format::Oklab => "Oklab",
        }
    }
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Each channel kept between 0 and 1.
    pub fn clamped(self) -> Self {
        let c = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        Self::new(c(self.r), c(self.g), c(self.b), c(self.a))
    }

    /// `#rrggbb`, or `#rrggbbaa` when it isn't opaque.
    pub fn to_hex(self) -> String {
        let c = self.clamped();
        let b = |v: f32| (v * 255.0).round() as u8;
        if b(c.a) == 255 {
            format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b), b(c.a))
        }
    }

    /// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` (the `#` optional).
    pub fn from_hex(text: &str) -> Option<Self> {
        let h = text.trim().trim_start_matches('#');
        if !h.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let digit = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok();
        let pair = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        let f = |v: u8| v as f32 / 255.0;
        let (r, g, b, a) = match h.len() {
            3 | 4 => {
                let x = |i| digit(i).map(|d| d * 17);
                let a = if h.len() == 4 { x(3)? } else { 255 };
                (x(0)?, x(1)?, x(2)?, a)
            }
            6 | 8 => {
                let a = if h.len() == 8 { pair(6)? } else { 255 };
                (pair(0)?, pair(2)?, pair(4)?, a)
            }
            _ => return None,
        };
        Some(Self::new(f(r), f(g), f(b), f(a)))
    }

    /// Hue (degrees), saturation and value (0 to 1): the square's axes.
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let c = self.clamped();
        let max = c.r.max(c.g).max(c.b);
        let min = c.r.min(c.g).min(c.b);
        let d = max - min;
        let s = if max > 0.0 { d / max } else { 0.0 };
        (hue_of(c, max, d), s, max)
    }

    pub fn from_hsv(h: f32, s: f32, v: f32, a: f32) -> Self {
        let h = h.rem_euclid(360.0) / 60.0;
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        Self::new(r + m, g + m, b + m, a)
    }

    /// Hue (degrees), saturation and lightness (0 to 1).
    pub fn to_hsl(self) -> (f32, f32, f32) {
        let c = self.clamped();
        let max = c.r.max(c.g).max(c.b);
        let min = c.r.min(c.g).min(c.b);
        let d = max - min;
        let l = (max + min) / 2.0;
        let s = if d == 0.0 {
            0.0
        } else {
            d / (1.0 - (2.0 * l - 1.0).abs())
        };
        (hue_of(c, max, d), s, l)
    }

    pub fn from_hsl(h: f32, s: f32, l: f32, a: f32) -> Self {
        let v = l + s * l.min(1.0 - l);
        let sv = if v > 0.0 { 2.0 * (1.0 - l / v) } else { 0.0 };
        Self::from_hsv(h, sv, v, a)
    }

    /// Oklab's lightness (0 to 1) and its a and b axes.
    pub fn to_oklab(self) -> (f32, f32, f32) {
        let lin = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (lin(self.r), lin(self.g), lin(self.b));
        let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        (
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        )
    }

    /// From Oklab, not brought into sRGB (channels may fall outside 0 to 1).
    pub fn from_oklab_unclamped(l: f32, a: f32, b: f32, alpha: f32) -> Self {
        let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
        let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
        let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
        let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
        let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3;
        let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3;
        let bl = -0.004_196_086_3 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
        let enc = |v: f32| {
            if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055
            }
        };
        Self::new(enc(r), enc(g), enc(bl), alpha)
    }

    /// From Oklab, brought into sRGB.
    pub fn from_oklab(l: f32, a: f32, b: f32, alpha: f32) -> Self {
        let (c, h) = (a.hypot(b), b.atan2(a).to_degrees());
        Self::from_oklch(l, c, h, alpha)
    }

    /// OKLCH: lightness (0 to 1), chroma (0 to about 0.4), hue (degrees).
    pub fn to_oklch(self) -> (f32, f32, f32) {
        let (l, a, b) = self.to_oklab();
        let c = a.hypot(b);
        let h = if c < 1e-4 {
            0.0
        } else {
            b.atan2(a).to_degrees().rem_euclid(360.0)
        };
        (l, c, h)
    }

    /// From OKLCH, brought into sRGB by lowering the chroma until it fits.
    pub fn from_oklch(l: f32, c: f32, h: f32, alpha: f32) -> Self {
        let l = l.clamp(0.0, 1.0);
        let at = |c: f32| {
            let r = h.to_radians();
            Self::from_oklab_unclamped(l, c * r.cos(), c * r.sin(), alpha)
        };
        let fits = |x: Rgba| {
            let e = 1e-4;
            [x.r, x.g, x.b].iter().all(|v| (-e..=1.0 + e).contains(v))
        };
        let full = at(c.max(0.0));
        if fits(full) {
            return full.clamped();
        }
        let (mut lo, mut hi) = (0.0, c.max(0.0));
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if fits(at(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        at(lo).clamped()
    }
}

/// The hue (degrees) of a colour whose largest channel is `max`, and the
/// spread between largest and smallest `d`.
fn hue_of(c: Rgba, max: f32, d: f32) -> f32 {
    if d == 0.0 {
        return 0.0;
    }
    let h = if max == c.r {
        ((c.g - c.b) / d).rem_euclid(6.0)
    } else if max == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    h * 60.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Rgba, b: Rgba) -> bool {
        [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
            .iter()
            .all(|(x, y)| (x - y).abs() < 2e-3)
    }

    #[test]
    fn hex_both_ways() {
        let c = Rgba::from_hex("#3771e1").unwrap();
        assert_eq!(c.to_hex(), "#3771e1");
        assert_eq!(Rgba::from_hex("f80").unwrap().to_hex(), "#ff8800");
        assert_eq!(Rgba::from_hex("#ff000080").unwrap().to_hex(), "#ff000080");
        assert!((Rgba::from_hex("#0000").unwrap().a).abs() < 1e-6);
        assert!(Rgba::from_hex("#12345").is_none());
        assert!(Rgba::from_hex("#gg0000").is_none());
    }

    #[test]
    fn hsv_and_hsl_round_trip() {
        for hex in [
            "#3771e1", "#ff8800", "#808080", "#000000", "#ffffff", "#12ab34",
        ] {
            let c = Rgba::from_hex(hex).unwrap();
            let (h, s, v) = c.to_hsv();
            assert!(close(Rgba::from_hsv(h, s, v, 1.0), c), "hsv {hex}");
            let (h, s, l) = c.to_hsl();
            assert!(close(Rgba::from_hsl(h, s, l, 1.0), c), "hsl {hex}");
        }
        let (h, s, l) = Rgba::from_hex("#ff0000").unwrap().to_hsl();
        assert_eq!((h, s, l), (0.0, 1.0, 0.5));
    }

    /// Oklab's and OKLCH's published values for pure red and white.
    #[test]
    fn oklab_and_oklch() {
        let red = Rgba::from_hex("#ff0000").unwrap();
        let (l, a, b) = red.to_oklab();
        assert!((l - 0.628).abs() < 1e-3 && (a - 0.2249).abs() < 1e-3 && (b - 0.1258).abs() < 1e-3);
        let (l, c, h) = red.to_oklch();
        assert!(
            (c - 0.2577).abs() < 1e-3 && (h - 29.23).abs() < 0.1,
            "{l} {c} {h}"
        );
        assert!(close(Rgba::from_oklch(l, c, h, 1.0), red));
        assert!(close(Rgba::from_oklab(l, a, b, 1.0), red));
        let (l, c, _) = Rgba::new(1.0, 1.0, 1.0, 1.0).to_oklch();
        assert!((l - 1.0).abs() < 1e-3 && c < 1e-3);
        // Outside sRGB: the chroma comes down until it fits.
        let wide = Rgba::from_oklch(0.7, 0.4, 150.0, 1.0);
        assert!(
            [wide.r, wide.g, wide.b]
                .iter()
                .all(|v| (0.0..=1.0).contains(v))
        );
        assert!(wide.g > wide.r && wide.g > wide.b, "still green: {wide:?}");
    }
}
