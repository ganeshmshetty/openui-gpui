//! OKLCH → sRGB → GPUI [`gpui::Hsla`] conversion.
//!
//! Every OpenUI design token is authored as a CSS `oklch(L C H / A)` literal.
//! GPUI renders straight-alpha [`gpui::Hsla`]. This module performs the
//! full OKLCH-to-HSLA conversion chain:
//!
//! ```text
//! OKLCH -> OKLab -> cube LMS -> linear sRGB -> gamut map -> gamma sRGB -> HSL
//! ```
//!
//! Out-of-gamut colours are mapped by hue-preserving chroma reduction, never by
//! per-channel clamping, so chart overrides and user-supplied colours keep their
//! hue. The theme tokens themselves are all inside sRGB, making the gamut map a
//! no-op for them.

use gpui::{Hsla, Rgba, hsla};

/// Tolerance for the linear-sRGB gamut test during chroma reduction.
const GAMUT_EPSILON: f32 = 1e-6;

/// Below this chroma the hue is treated as powerless.
const ACHROMATIC_CHROMA: f32 = 1e-7;

/// Below this sRGB channel spread the colour is treated as achromatic.
const ACHROMATIC_DELTA: f32 = 1e-6;

/// Binary-search iterations used by the gamut map (accurate to ~1e-7 chroma).
const GAMUT_SEARCH_ITERATIONS: u32 = 24;

/// Largest chroma searched by [`max_chroma_in_srgb`].
const MAX_SEARCH_CHROMA: f32 = 0.5;

/// Convert an opaque CSS `oklch(L C H)` colour to GPUI HSLA.
///
/// `l` and `c` are `0..=1`-ish (`c` may be larger for out-of-gamut colour),
/// `h_deg` is in degrees and wrapped into `0..360`. Alpha is `1.0`.
pub fn oklch(l: f32, c: f32, h_deg: f32) -> Hsla {
    oklch_alpha(l, c, h_deg, 1.0)
}

/// Convert a CSS `oklch(L C H / A)` colour to GPUI HSLA.
///
/// All inputs are sanitised: non-finite `l`/`c`/`h` degrade to black/achromatic,
/// negative chroma is clamped to zero, alpha is clamped to `0..=1`, and hue is
/// wrapped with `rem_euclid(360)`.
pub fn oklch_alpha(l: f32, c: f32, h_deg: f32, a: f32) -> Hsla {
    let alpha = sanitize_alpha(a);

    // Non-finite lightness saturates to black.
    let lightness = if l.is_finite() {
        l.clamp(0.0, 1.0)
    } else {
        0.0
    };

    // Lightness endpoints are achromatic regardless of hue/chroma.
    if lightness <= 0.0 {
        return hsla(0.0, 0.0, 0.0, alpha);
    }
    if lightness >= 1.0 {
        return hsla(0.0, 0.0, 1.0, alpha);
    }

    let mut chroma = if c.is_finite() { c.max(0.0) } else { 0.0 };
    if chroma < ACHROMATIC_CHROMA {
        chroma = 0.0;
    }

    let hue_degrees = normalize_hue(h_deg);
    let (r, g, b) = linear_srgb_gamut_mapped(lightness, chroma, hue_degrees.to_radians());
    rgb_to_hsla(r, g, b, alpha)
}

/// Compose `src` over `dst` using straight-alpha source-over compositing.
///
/// Both colours are composited in gamma-encoded sRGB, matching how GPUI's
/// renderer blends an `Hsla` fill over the surface beneath it. This helper is
/// for tests and for pre-computing derived colours; theme values stay unblended.
pub fn composite_over(src: Hsla, dst: Hsla) -> Hsla {
    let src_rgba = Rgba::from(src);
    let dst_rgba = Rgba::from(dst);

    let src_alpha = src_rgba.a.clamp(0.0, 1.0);
    let dst_alpha = dst_rgba.a.clamp(0.0, 1.0);
    let out_alpha = src_alpha + dst_alpha * (1.0 - src_alpha);

    if out_alpha <= f32::EPSILON {
        return hsla(0.0, 0.0, 0.0, 0.0);
    }

    let blend = |src_channel: f32, dst_channel: f32| {
        ((src_channel * src_alpha + dst_channel * dst_alpha * (1.0 - src_alpha)) / out_alpha)
            .clamp(0.0, 1.0)
    };

    Hsla::from(Rgba {
        r: blend(src_rgba.r, dst_rgba.r),
        g: blend(src_rgba.g, dst_rgba.g),
        b: blend(src_rgba.b, dst_rgba.b),
        a: out_alpha.clamp(0.0, 1.0),
    })
}

/// Return `color` with its alpha replaced (clamped to `0..=1`).
pub fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    hsla(color.h, color.s, color.l, sanitize_alpha(alpha))
}

/// Largest chroma at `l`/`h_deg` whose linear sRGB channels fit the gamut.
///
/// Used by tests to verify the hue-preserving gamut map. Returns `0.0` at the
/// lightness endpoints or for non-finite inputs; otherwise searches up to
/// `MAX_SEARCH_CHROMA`, which is above the maximum possible sRGB chroma.
pub fn max_chroma_in_srgb(l: f32, h_deg: f32) -> f32 {
    if !l.is_finite() || l <= 0.0 || l >= 1.0 {
        return 0.0;
    }

    let hue = normalize_hue(h_deg).to_radians();
    let (cos_h, sin_h) = (hue.cos(), hue.sin());

    let mut lo = 0.0f32;
    let mut hi = MAX_SEARCH_CHROMA;
    for _ in 0..GAMUT_SEARCH_ITERATIONS {
        let mid = 0.5 * (lo + hi);
        let rgb = oklab_to_linear_srgb(l, mid * cos_h, mid * sin_h);
        if in_gamut(rgb) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Wrap a hue into `0..360` and quantise to `0.0001°`.
///
/// Quantisation is visually irrelevant (1/3_600_000 of a turn) but makes
/// equivalent hues such as `262.881` and `982.881` produce bit-identical
/// colours, as required by the theme test vectors.
fn normalize_hue(h_deg: f32) -> f32 {
    if !h_deg.is_finite() {
        return 0.0;
    }
    let wrapped = (h_deg as f64).rem_euclid(360.0);
    ((wrapped * 10_000.0).round() / 10_000.0) as f32
}

fn sanitize_alpha(a: f32) -> f32 {
    if a.is_nan() { 0.0 } else { a.clamp(0.0, 1.0) }
}

fn in_gamut(rgb: (f32, f32, f32)) -> bool {
    let (r, g, b) = rgb;
    (-GAMUT_EPSILON..=1.0 + GAMUT_EPSILON).contains(&r)
        && (-GAMUT_EPSILON..=1.0 + GAMUT_EPSILON).contains(&g)
        && (-GAMUT_EPSILON..=1.0 + GAMUT_EPSILON).contains(&b)
}

fn clamp3(rgb: (f32, f32, f32)) -> (f32, f32, f32) {
    (
        rgb.0.clamp(0.0, 1.0),
        rgb.1.clamp(0.0, 1.0),
        rgb.2.clamp(0.0, 1.0),
    )
}

/// Convert OKLab to linear sRGB, per CSS Color 4 / Björn Ottosson.
fn oklab_to_linear_srgb(lightness: f32, a: f32, b: f32) -> (f32, f32, f32) {
    let l_ = lightness + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = lightness - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = lightness - 0.089_484_18 * a - 1.291_485_5 * b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    (
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    )
}

/// Convert linear sRGB to chroma-preserving gamut-mapped linear sRGB.
fn linear_srgb_gamut_mapped(l: f32, c: f32, hue_radians: f32) -> (f32, f32, f32) {
    let (cos_h, sin_h) = (hue_radians.cos(), hue_radians.sin());
    let raw = oklab_to_linear_srgb(l, c * cos_h, c * sin_h);
    if in_gamut(raw) {
        return clamp3(raw);
    }

    // Hue-preserving chroma reduction: keep L and H fixed, lower C until the
    // linear channels fit. Do not clamp channels first; that would shift hue.
    let mut lo = 0.0f32;
    let mut hi = c;
    for _ in 0..GAMUT_SEARCH_ITERATIONS {
        let mid = 0.5 * (lo + hi);
        if in_gamut(oklab_to_linear_srgb(l, mid * cos_h, mid * sin_h)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    clamp3(oklab_to_linear_srgb(l, lo * cos_h, lo * sin_h))
}

/// Gamma-encode linear sRGB and convert to GPUI HSLA.
fn rgb_to_hsla(r_lin: f32, g_lin: f32, b_lin: f32, alpha: f32) -> Hsla {
    let r = encode_srgb(r_lin);
    let g = encode_srgb(g_lin);
    let b = encode_srgb(b_lin);

    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let lightness = 0.5 * (max + min);

    if delta < ACHROMATIC_DELTA || lightness <= 0.0 || lightness >= 1.0 {
        return hsla(0.0, 0.0, lightness.clamp(0.0, 1.0), alpha);
    }

    let denominator = 1.0 - (2.0 * lightness - 1.0).abs();
    let saturation = if denominator > 0.0 {
        (delta / denominator).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let mut hue_degrees = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    hue_degrees *= 60.0;
    if hue_degrees < 0.0 {
        hue_degrees += 360.0;
    }

    hsla(
        (hue_degrees / 360.0).rem_euclid(1.0),
        saturation,
        lightness.clamp(0.0, 1.0),
        alpha,
    )
}

fn encode_srgb(linear: f32) -> f32 {
    let x = linear.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}
