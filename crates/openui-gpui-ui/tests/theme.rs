//! Token, conversion and palette tests for the OpenUI GPUI theme.
//!
//! These verify colour conversion, chart palette and theme token invariants
//! across every colour field in both modes without requiring a rendered window.

use gpui::{AbsoluteLength, DefiniteLength, FontWeight, Hsla, Rgba, WindowAppearance, px};
use openui_gpui_ui::{
    ActiveTheme, BorderColors, ChartPalette, ChatColors, InteractiveColors, LetterSpacing,
    OpenUiTheme, RadiusScale, SeriesHue, ShadowScale, SpacingScale, SurfaceColors, TextColors,
    TextPreset, ThemeMode, TypographyScale, composite_over, max_chroma_in_srgb, oklch, oklch_alpha,
    with_alpha,
};

const COLOR_TOL: f32 = 5e-4;
const HEX_SLOP: f32 = 0.5 / 255.0;
const CHART_HEX_SLOP: f32 = 8.0 / 255.0;

fn assert_close(got: f32, want: f32, tol: f32, what: &str) {
    assert!(
        (got - want).abs() <= tol,
        "{what}: got {got}, want {want} (tolerance {tol})"
    );
}

fn assert_hsla(got: Hsla, want: (f32, f32, f32, f32), what: &str) {
    let (h, s, l, a) = want;
    assert_close(got.h, h, COLOR_TOL, &format!("{what}.h"));
    assert_close(got.s, s, COLOR_TOL, &format!("{what}.s"));
    assert_close(got.l, l, COLOR_TOL, &format!("{what}.l"));
    assert_close(got.a, a, 1e-6, &format!("{what}.a"));
}

fn assert_hex(color: Hsla, expected: [u8; 3], what: &str) {
    assert_hex_with_slop(color, expected, HEX_SLOP, what);
}

fn assert_hex_with_slop(color: Hsla, expected: [u8; 3], slop: f32, what: &str) {
    let rgba = Rgba::from(color);
    let got = [rgba.r, rgba.g, rgba.b];
    for (channel, byte) in expected.iter().enumerate() {
        let want = f32::from(*byte) / 255.0;
        assert!(
            (got[channel] - want).abs() <= slop,
            "{what}: channel {channel} got {}, want {} (hex {expected:02X?})",
            got[channel],
            want,
        );
    }
}

fn relative_luminance(color: Hsla) -> f32 {
    let rgba = Rgba::from(color);
    let linear = |x: f32| {
        if x <= 0.040_45 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgba.r) + 0.7152 * linear(rgba.g) + 0.0722 * linear(rgba.b)
}

fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

// ---------------------------------------------------------------------------
// OKLCH -> Hsla conversion
// ---------------------------------------------------------------------------

#[test]
fn conversion_vectors() {
    // White / black shortcuts.
    assert_hsla(oklch(1.0, 0.0, 89.876), (0.0, 0.0, 1.0, 1.0), "white");
    assert_hsla(oklch(0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0), "black");

    // Cobalt: #2563EB, hsla(0.614474, 0.830604, 0.533106, 1.0).
    let cobalt = oklch(0.546, 0.215, 262.881);
    assert_hsla(cobalt, (0.614_474, 0.830_604, 0.533_106, 1.0), "cobalt");
    assert_hex(cobalt, [0x25, 0x63, 0xEB], "cobalt");

    // Light canvas/foreground: #F5F5F5 / #FDFDFD.
    let canvas = oklch(0.97, 0.0, 89.876);
    assert_hsla(canvas, (0.0, 0.0, 0.960_587, 1.0), "canvas");
    assert_hex(canvas, [0xF5, 0xF5, 0xF5], "canvas");

    let foreground = oklch(0.994, 0.0, 89.876);
    assert_hsla(foreground, (0.0, 0.0, 0.992_093, 1.0), "foreground");
    assert_hex(foreground, [0xFD, 0xFD, 0xFD], "foreground");

    // Dark canvas: #0A0A0A, hsla(0.0, 0.0, 0.039388, 1.0).
    let dark_canvas = oklch(0.145, 0.0, 0.0);
    assert_hsla(dark_canvas, (0.0, 0.0, 0.039_388, 1.0), "dark canvas");
    assert_hex(dark_canvas, [0x0A, 0x0A, 0x0A], "dark canvas");

    // Neutral secondary: #030303 at 60% alpha.
    assert_hsla(
        oklch_alpha(0.097, 0.0, 0.0, 0.6),
        (0.0, 0.0, 0.011_792, 0.6),
        "neutral secondary",
    );

    // Overlay: straight alpha, no pre-blending.
    assert_hsla(
        oklch_alpha(0.0, 0.0, 0.0, 0.4),
        (0.0, 0.0, 0.0, 0.4),
        "overlay",
    );
}

#[test]
fn out_of_gamut_vector_and_chroma_search() {
    // oklch(0.7 0.4 150) maps to #00BE58 with chroma reduced to ~0.192779.
    let mapped = oklch(0.7, 0.4, 150.0);
    assert_hsla(mapped, (0.410_384, 1.0, 0.372_175, 1.0), "mapped green");
    assert_hex(mapped, [0x00, 0xBE, 0x58], "mapped green");
    assert_close(
        max_chroma_in_srgb(0.7, 150.0),
        0.192_779,
        1e-4,
        "mapped chroma",
    );

    // Hue-preserving reduction: the mapped colour equals the in-gamut chroma.
    let reduced = oklch(0.7, max_chroma_in_srgb(0.7, 150.0), 150.0);
    assert_close(mapped.h, reduced.h, 1e-6, "mapped hue");
    assert_close(mapped.s, reduced.s, 1e-6, "mapped saturation");
    assert_close(mapped.l, reduced.l, 1e-6, "mapped lightness");
}

#[test]
fn hue_wrap_is_bit_identical() {
    let plain = oklch(0.546, 0.215, 262.881);
    let wrapped = oklch(0.546, 0.215, 982.881);
    let negative = oklch(0.546, 0.215, 262.881 - 720.0);
    assert_eq!(plain, wrapped);
    assert_eq!(plain, negative);
}

#[test]
fn achromatic_tokens_have_no_hue_noise() {
    for (l, h) in [
        (0.97, 89.876),
        (0.994, 89.876),
        (0.985, 89.876),
        (0.145, 0.0),
    ] {
        let color = oklch(l, 0.0, h);
        assert_eq!(color.h, 0.0, "hue for achromatic L={l}");
        assert_eq!(color.s, 0.0, "saturation for achromatic L={l}");
    }
}

#[test]
fn edge_cases_do_not_panic() {
    // Chroma is powerless at the lightness endpoints.
    assert_hsla(oklch(0.0, 1.0, 123.0), (0.0, 0.0, 0.0, 1.0), "L=0");
    assert_hsla(oklch(1.0, 1.0, 123.0), (0.0, 0.0, 1.0, 1.0), "L=1");

    // Negative chroma clamps to zero.
    assert_eq!(oklch(0.5, -0.2, 40.0), oklch(0.5, 0.0, 40.0));

    // Non-finite inputs degrade without panicking.
    assert_hsla(oklch(f32::NAN, 0.1, 20.0), (0.0, 0.0, 0.0, 1.0), "NaN L");
    assert_hsla(
        oklch(f32::INFINITY, 0.1, 20.0),
        (0.0, 0.0, 0.0, 1.0),
        "infinite L",
    );
    let nan_chroma = oklch(0.5, f32::NAN, 20.0);
    assert_eq!(nan_chroma.s, 0.0);
    assert_eq!(oklch(0.5, 0.1, f32::NAN), oklch(0.5, 0.1, 0.0));

    // Alpha clamps, NaN alpha becomes transparent.
    assert_eq!(oklch_alpha(0.5, 0.1, 20.0, 2.0).a, 1.0);
    assert_eq!(oklch_alpha(0.5, 0.1, 20.0, -1.0).a, 0.0);
    assert_eq!(oklch_alpha(0.5, 0.1, 20.0, f32::NAN).a, 0.0);
    assert_eq!(with_alpha(oklch(0.5, 0.1, 20.0), 7.0).a, 1.0);
}

#[test]
fn hsla_rgba_round_trips() {
    let colors = [
        oklch(0.546, 0.215, 262.881),
        oklch(0.627, 0.17, 149.214),
        oklch(0.577, 0.215, 27.325),
        oklch(0.62, 0.15, 75.0),
        oklch(0.58, 0.11, 215.221),
        oklch(0.45, 0.0, 0.0),
        oklch(0.97, 0.0, 89.876),
    ];
    for color in colors {
        let round_trip = Hsla::from(Rgba::from(color));
        assert_close(round_trip.l, color.l, 1e-5, "round-trip lightness");
        if color.s > 1e-6 {
            assert_close(round_trip.h, color.h, 1e-4, "round-trip hue");
            assert_close(round_trip.s, color.s, 1e-4, "round-trip saturation");
        } else {
            assert_eq!(round_trip.h, 0.0);
            assert_eq!(round_trip.s, 0.0);
        }
        assert_close(round_trip.a, color.a, 1e-6, "round-trip alpha");
    }
}

#[test]
fn alpha_compositing_is_source_over_in_srgb() {
    let half_black = oklch_alpha(0.0, 0.0, 0.0, 0.5);
    let white = oklch(1.0, 0.0, 0.0);
    let grey = composite_over(half_black, white);
    let rgba = Rgba::from(grey);
    assert_close(rgba.r, 0.5, 1e-3, "composite r");
    assert_close(rgba.g, 0.5, 1e-3, "composite g");
    assert_close(rgba.b, 0.5, 1e-3, "composite b");
    assert_close(rgba.a, 1.0, 1e-6, "composite a");

    // Fully transparent source leaves the destination untouched.
    let transparent = oklch_alpha(0.0, 0.0, 0.0, 0.0);
    let unchanged = composite_over(transparent, grey);
    assert_close(unchanged.l, grey.l, 1e-6, "transparent composite");
    assert_close(unchanged.a, 1.0, 1e-6, "transparent composite alpha");
}

// ---------------------------------------------------------------------------
// Theme construction and token coverage
// ---------------------------------------------------------------------------

fn color_fields(theme: &OpenUiTheme) -> Vec<(&'static str, Hsla)> {
    let s = &theme.surface;
    let t = &theme.text;
    let i = &theme.interactive;
    let c = &theme.chat;
    let b = &theme.border;
    let ch = &theme.chart;

    vec![
        ("surface.background", s.background),
        ("surface.foreground", s.foreground),
        ("surface.popover_background", s.popover_background),
        ("surface.sunk_light", s.sunk_light),
        ("surface.sunk", s.sunk),
        ("surface.sunk_deep", s.sunk_deep),
        ("surface.elevated_light", s.elevated_light),
        ("surface.elevated", s.elevated),
        ("surface.elevated_strong", s.elevated_strong),
        ("surface.elevated_intense", s.elevated_intense),
        ("surface.overlay", s.overlay),
        ("surface.highlight_subtle", s.highlight_subtle),
        ("surface.highlight", s.highlight),
        ("surface.highlight_strong", s.highlight_strong),
        ("surface.highlight_intense", s.highlight_intense),
        ("surface.inverted_background", s.inverted_background),
        ("surface.info_background", s.info_background),
        ("surface.success_background", s.success_background),
        ("surface.alert_background", s.alert_background),
        ("surface.danger_background", s.danger_background),
        ("surface.purple_background", s.purple_background),
        ("surface.pink_background", s.pink_background),
        ("surface.menu", s.menu),
        ("surface.composer", s.composer),
        ("text.neutral_primary", t.neutral_primary),
        ("text.neutral_secondary", t.neutral_secondary),
        ("text.neutral_tertiary", t.neutral_tertiary),
        ("text.neutral_link", t.neutral_link),
        ("text.brand", t.brand),
        ("text.white", t.white),
        ("text.black", t.black),
        ("text.accent_primary", t.accent_primary),
        ("text.accent_secondary", t.accent_secondary),
        ("text.accent_tertiary", t.accent_tertiary),
        ("text.success_primary", t.success_primary),
        ("text.success_inverted", t.success_inverted),
        ("text.alert_primary", t.alert_primary),
        ("text.alert_inverted", t.alert_inverted),
        ("text.danger_primary", t.danger_primary),
        ("text.danger_secondary", t.danger_secondary),
        ("text.danger_tertiary", t.danger_tertiary),
        ("text.danger_inverted_primary", t.danger_inverted_primary),
        (
            "text.danger_inverted_secondary",
            t.danger_inverted_secondary,
        ),
        ("text.danger_inverted_tertiary", t.danger_inverted_tertiary),
        ("text.info_primary", t.info_primary),
        ("text.info_inverted", t.info_inverted),
        ("text.pink_primary", t.pink_primary),
        ("text.pink_inverted", t.pink_inverted),
        ("text.purple_primary", t.purple_primary),
        ("text.purple_inverted", t.purple_inverted),
        ("interactive.accent_default", i.accent_default),
        ("interactive.accent_hover", i.accent_hover),
        ("interactive.accent_disabled", i.accent_disabled),
        ("interactive.accent_pressed", i.accent_pressed),
        ("interactive.destructive_default", i.destructive_default),
        ("interactive.destructive_hover", i.destructive_hover),
        ("interactive.destructive_disabled", i.destructive_disabled),
        ("interactive.destructive_pressed", i.destructive_pressed),
        (
            "interactive.destructive_accent_default",
            i.destructive_accent_default,
        ),
        (
            "interactive.destructive_accent_hover",
            i.destructive_accent_hover,
        ),
        (
            "interactive.destructive_accent_pressed",
            i.destructive_accent_pressed,
        ),
        (
            "interactive.destructive_accent_disabled",
            i.destructive_accent_disabled,
        ),
        ("chat.user_response_bg", c.user_response_bg),
        ("chat.user_response_text", c.user_response_text),
        ("border.default", b.default),
        ("border.interactive", b.interactive),
        ("border.interactive_emphasis", b.interactive_emphasis),
        ("border.interactive_selected", b.interactive_selected),
        ("border.accent", b.accent),
        ("border.accent_emphasis", b.accent_emphasis),
        ("border.info", b.info),
        ("border.info_emphasis", b.info_emphasis),
        ("border.alert", b.alert),
        ("border.alert_emphasis", b.alert_emphasis),
        ("border.success", b.success),
        ("border.success_emphasis", b.success_emphasis),
        ("border.danger", b.danger),
        ("border.danger_emphasis", b.danger_emphasis),
        ("chart.cobalt", ch.cobalt),
        ("chart.amber", ch.amber),
        ("chart.cyan", ch.cyan),
        ("chart.pink", ch.pink),
        ("chart.emerald", ch.emerald),
        ("chart.purple", ch.purple),
        ("chart.orange", ch.orange),
        ("chart.neutral", ch.neutral),
    ]
}

#[test]
fn mode_selection_and_toggles() {
    for (mode, is_dark) in [(ThemeMode::Light, false), (ThemeMode::Dark, true)] {
        let theme = OpenUiTheme::for_mode(mode);
        assert_eq!(theme.mode, mode);
        assert_eq!(theme.is_dark(), is_dark);
    }
    assert_eq!(ThemeMode::Light.toggle(), ThemeMode::Dark);
    assert_eq!(ThemeMode::Dark.toggle(), ThemeMode::Light);
    assert_eq!(ThemeMode::default(), ThemeMode::Light);

    for (appearance, mode) in [
        (WindowAppearance::Light, ThemeMode::Light),
        (WindowAppearance::VibrantLight, ThemeMode::Light),
        (WindowAppearance::Dark, ThemeMode::Dark),
        (WindowAppearance::VibrantDark, ThemeMode::Dark),
    ] {
        assert_eq!(ThemeMode::from_appearance(appearance), mode);
    }
}

#[test]
fn every_color_token_is_present_and_in_range() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();
    let light_fields = color_fields(&light);
    let dark_fields = color_fields(&dark);

    // 24 surfaces + 26 text + 12 interactive + 2 chat + 14 borders + 8 chart.
    assert_eq!(light_fields.len(), 86);
    assert_eq!(dark_fields.len(), 86);
    let light_names: Vec<_> = light_fields.iter().map(|(name, _)| *name).collect();
    let dark_names: Vec<_> = dark_fields.iter().map(|(name, _)| *name).collect();
    assert_eq!(light_names, dark_names);

    for (name, color) in light_fields.iter().chain(dark_fields.iter()) {
        for (field, value) in [
            ("h", color.h),
            ("s", color.s),
            ("l", color.l),
            ("a", color.a),
        ] {
            assert!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "{name}.{field} out of range: {value}"
            );
        }

        let rgba = Rgba::from(*color);
        for (field, value) in [("r", rgba.r), ("g", rgba.g), ("b", rgba.b), ("a", rgba.a)] {
            assert!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "{name}: rgba.{field} out of range: {value}"
            );
        }
    }
}

#[test]
fn surface_values_match_scss() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();

    assert_hex(light.surface.background, [0xF5, 0xF5, 0xF5], "light bg");
    assert_hex(light.surface.foreground, [0xFD, 0xFD, 0xFD], "light fg");
    assert_hex(
        light.surface.popover_background,
        [0xFD, 0xFD, 0xFD],
        "light popover",
    );
    assert_hex(
        light.surface.inverted_background,
        [0x03, 0x03, 0x03],
        "light inverted",
    );
    assert_hex(light.surface.menu, [0xFD, 0xFD, 0xFD], "light menu");
    assert_hex(light.surface.composer, [0xFD, 0xFD, 0xFD], "light composer");
    assert_close(light.surface.overlay.a, 0.4, 1e-6, "light overlay alpha");
    assert_hex(light.surface.overlay, [0x00, 0x00, 0x00], "light overlay");

    assert_hex(dark.surface.background, [0x0A, 0x0A, 0x0A], "dark bg");
    assert_hex(dark.surface.foreground, [0x17, 0x17, 0x17], "dark fg");
    assert_hex(
        dark.surface.popover_background,
        [0x17, 0x17, 0x17],
        "dark popover",
    );
    assert_hex(
        dark.surface.inverted_background,
        [0xFD, 0xFD, 0xFD],
        "dark inverted",
    );
    assert_hex(dark.surface.menu, [0x22, 0x22, 0x22], "dark menu");
    assert_hex(dark.surface.composer, [0x1D, 0x1D, 0x1D], "dark composer");
    assert_close(dark.surface.overlay.a, 0.6, 1e-6, "dark overlay alpha");

    // highlight-intense differs: 0.32 light, 0.30 dark.
    assert_close(light.surface.highlight_intense.a, 0.32, 1e-6, "light hi");
    assert_close(dark.surface.highlight_intense.a, 0.30, 1e-6, "dark hi");

    // Wash alphas.
    for (name, color, alpha) in [
        ("sunk_light", light.surface.sunk_light, 0.02),
        ("sunk", light.surface.sunk, 0.04),
        ("sunk_deep", light.surface.sunk_deep, 0.08),
        ("elevated", light.surface.elevated, 0.08),
        ("elevated_strong", light.surface.elevated_strong, 0.16),
        ("elevated_intense", light.surface.elevated_intense, 0.32),
        ("highlight_subtle", light.surface.highlight_subtle, 0.02),
        ("highlight", light.surface.highlight, 0.04),
        ("highlight_strong", light.surface.highlight_strong, 0.08),
    ] {
        assert_close(color.a, alpha, 1e-6, name);
    }
}

#[test]
fn semantic_fills_are_identical_in_both_modes() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();

    let pairs = [
        (
            "info",
            light.surface.info_background,
            dark.surface.info_background,
            0.12,
            [0x3B, 0x82, 0xF6],
        ),
        (
            "success",
            light.surface.success_background,
            dark.surface.success_background,
            0.12,
            [0x16, 0xA3, 0x4A],
        ),
        (
            "alert",
            light.surface.alert_background,
            dark.surface.alert_background,
            0.16,
            [0xEA, 0xB3, 0x05],
        ),
        (
            "danger",
            light.surface.danger_background,
            dark.surface.danger_background,
            0.12,
            [0xDC, 0x26, 0x26],
        ),
        (
            "purple",
            light.surface.purple_background,
            dark.surface.purple_background,
            0.12,
            [0xA8, 0x55, 0xF7],
        ),
        (
            "pink",
            light.surface.pink_background,
            dark.surface.pink_background,
            0.12,
            [0xDB, 0x27, 0x77],
        ),
    ];

    for (name, l, d, alpha, hex) in pairs {
        assert_eq!(l, d, "{name} fill differs between modes");
        assert_close(l.a, alpha, 1e-6, name);
        assert_hex(l, hex, name);
    }
}

#[test]
fn text_and_interactive_values_match_scss() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();

    assert_hex(
        light.text.neutral_primary,
        [0x03, 0x03, 0x03],
        "light text primary",
    );
    assert_hex(
        dark.text.neutral_primary,
        [0xFA, 0xFA, 0xFA],
        "dark text primary",
    );
    assert_close(light.text.neutral_secondary.a, 0.6, 1e-6, "secondary");
    assert_close(light.text.neutral_tertiary.a, 0.2, 1e-6, "tertiary");
    assert_eq!(light.text.neutral_link, light.text.neutral_primary);

    assert_hex(light.text.brand, [0x25, 0x63, 0xEB], "text brand");
    assert_eq!(light.text.brand, dark.text.brand);
    assert_eq!(light.text.white, oklch(1.0, 0.0, 0.0));
    assert_eq!(light.text.black, oklch(0.0, 0.0, 0.0));

    // Interactive colours are mode-invariant.
    for (name, l, d) in [
        (
            "accent_default",
            light.interactive.accent_default,
            dark.interactive.accent_default,
        ),
        (
            "accent_hover",
            light.interactive.accent_hover,
            dark.interactive.accent_hover,
        ),
        (
            "accent_pressed",
            light.interactive.accent_pressed,
            dark.interactive.accent_pressed,
        ),
        (
            "destructive_accent_default",
            light.interactive.destructive_accent_default,
            dark.interactive.destructive_accent_default,
        ),
    ] {
        assert_eq!(l, d, "{name} should be mode-invariant");
    }

    assert_hex(
        light.interactive.accent_default,
        [0x25, 0x63, 0xEB],
        "accent",
    );
    assert_eq!(
        light.interactive.accent_default,
        light.interactive.accent_pressed,
    );
    assert_close(light.interactive.accent_hover.a, 0.8, 1e-6, "hover");
    assert_close(light.interactive.accent_disabled.a, 0.4, 1e-6, "disabled");

    // Destructive accent pressed reuses danger-primary's OKLCH literal.
    assert_eq!(
        light.interactive.destructive_accent_pressed,
        light.text.danger_primary,
    );

    // Semantic text differs between modes; inverted variants do not.
    assert_ne!(light.text.success_primary, dark.text.success_primary);
    assert_ne!(light.text.alert_primary, dark.text.alert_primary);
    assert_ne!(light.text.danger_primary, dark.text.danger_primary);
    assert_ne!(light.text.info_primary, dark.text.info_primary);
    assert_ne!(light.text.pink_primary, dark.text.pink_primary);
    assert_ne!(light.text.purple_primary, dark.text.purple_primary);
    for (l, d) in [
        (light.text.success_inverted, dark.text.success_inverted),
        (light.text.alert_inverted, dark.text.alert_inverted),
        (
            light.text.danger_inverted_primary,
            dark.text.danger_inverted_primary,
        ),
        (
            light.text.danger_inverted_secondary,
            dark.text.danger_inverted_secondary,
        ),
        (
            light.text.danger_inverted_tertiary,
            dark.text.danger_inverted_tertiary,
        ),
        (light.text.info_inverted, dark.text.info_inverted),
        (light.text.pink_inverted, dark.text.pink_inverted),
        (light.text.purple_inverted, dark.text.purple_inverted),
    ] {
        assert_eq!(l, d);
    }

    // Light danger text is Tailwind red-700 #B91C1C.
    assert_hex(light.text.danger_primary, [0xB9, 0x1C, 0x1C], "danger text");
    assert_hex(light.text.info_primary, [0x1E, 0x40, 0xAF], "info text");
    assert_hex(
        light.text.success_primary,
        [0x16, 0x65, 0x34],
        "success text",
    );
}

#[test]
fn chat_and_border_values_match_scss() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();

    assert_close(light.chat.user_response_bg.a, 0.08, 1e-6, "chat bg");
    assert_hex(light.chat.user_response_bg, [0x03, 0x03, 0x03], "chat bg");
    assert_hex(
        light.chat.user_response_text,
        [0x03, 0x03, 0x03],
        "chat text",
    );

    assert_close(dark.chat.user_response_bg.a, 0.08, 1e-6, "dark chat bg");
    assert_hex(
        dark.chat.user_response_bg,
        [0xFD, 0xFD, 0xFD],
        "dark chat bg",
    );
    assert_hex(
        dark.chat.user_response_text,
        [0xFA, 0xFA, 0xFA],
        "dark chat text",
    );

    assert_close(light.border.default.a, 0.06, 1e-6, "border default light");
    assert_hex(light.border.default, [0x03, 0x03, 0x03], "border default");
    assert_close(dark.border.default.a, 0.06, 1e-6, "border default dark");
    assert_hex(
        dark.border.default,
        [0xFD, 0xFD, 0xFD],
        "border default dark",
    );

    assert_close(light.border.interactive.a, 0.12, 1e-6, "interactive");
    assert_close(
        light.border.interactive_emphasis.a,
        0.3,
        1e-6,
        "interactive emphasis light",
    );
    assert_close(
        dark.border.interactive_emphasis.a,
        0.4,
        1e-6,
        "interactive emphasis dark",
    );
    assert_hex(
        light.border.interactive_selected,
        [0x03, 0x03, 0x03],
        "selected light",
    );
    assert_hex(
        dark.border.interactive_selected,
        [0xFA, 0xFA, 0xFA],
        "selected dark",
    );

    assert_close(light.border.accent.a, 0.08, 1e-6, "accent border light");
    assert_close(dark.border.accent.a, 0.2, 1e-6, "accent border dark");
    assert_close(
        light.border.accent_emphasis.a,
        0.3,
        1e-6,
        "accent emphasis light",
    );
    assert_close(
        dark.border.accent_emphasis.a,
        0.4,
        1e-6,
        "accent emphasis dark",
    );

    // Semantic hairline/emphasis alpha pairs, identical in both modes.
    for (name, hairline, emphasis) in [
        ("info", light.border.info, light.border.info_emphasis),
        ("alert", light.border.alert, light.border.alert_emphasis),
        (
            "success",
            light.border.success,
            light.border.success_emphasis,
        ),
        ("danger", light.border.danger, light.border.danger_emphasis),
    ] {
        assert_close(hairline.a, 0.08, 1e-6, name);
        assert_close(emphasis.a, 1.0, 1e-6, name);
        assert_eq!(
            hairline,
            match name {
                "info" => dark.border.info,
                "alert" => dark.border.alert,
                "success" => dark.border.success,
                _ => dark.border.danger,
            }
        );
    }
}

// ---------------------------------------------------------------------------
// Scales, typography, shadows
// ---------------------------------------------------------------------------

#[test]
fn spacing_and_radius_scales_are_exact() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();
    assert_eq!(light.spacing, dark.spacing);
    assert_eq!(light.radius, dark.radius);

    let sp = &light.spacing;
    let spacing = [
        sp.zero,
        sp.three_xs,
        sp.two_xs,
        sp.xs,
        sp.s,
        sp.s_m,
        sp.m,
        sp.m_l,
        sp.l,
        sp.xl,
        sp.two_xl,
        sp.three_xl,
    ];
    let spacing_expected = [
        0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 16.0, 18.0, 24.0, 36.0, 48.0,
    ];
    for (got, want) in spacing.into_iter().zip(spacing_expected) {
        assert_eq!(f32::from(got), want);
    }

    let r = &light.radius;
    let radii = [
        r.none, r.three_xs, r.two_xs, r.xs, r.s, r.m, r.l, r.xl, r.two_xl, r.three_xl, r.four_xl,
        r.five_xl, r.six_xl, r.seven_xl, r.eight_xl, r.nine_xl, r.full,
    ];
    let radii_expected = [
        0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0,
        9999.0,
    ];
    for (got, want) in radii.into_iter().zip(radii_expected) {
        assert_eq!(f32::from(got), want);
    }
}

#[test]
fn typography_base_tokens_are_exact() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();
    let t = &light.typography;

    assert_eq!(t.font_body.as_ref(), "Inter");
    assert_eq!(t.font_code.as_ref(), "SFMono-Regular");
    assert_eq!(t.font_heading.as_ref(), "Inter");
    assert_eq!(t.font_label.as_ref(), "Inter");
    assert_eq!(t.font_numbers.as_ref(), "Inter");

    let sizes = [
        t.size_two_xs,
        t.size_xs,
        t.size_sm,
        t.size_md,
        t.size_lg,
        t.size_xl,
        t.size_two_xl,
        t.size_three_xl,
        t.size_four_xl,
        t.size_five_xl,
    ];
    let expected_sizes = [10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0];
    for (got, want) in sizes.into_iter().zip(expected_sizes) {
        assert_eq!(f32::from(got), want);
    }

    assert_eq!(t.weight_regular, FontWeight(400.0));
    assert_eq!(t.weight_medium, FontWeight(560.0));
    assert_eq!(t.weight_bold, FontWeight(600.0));
    assert_eq!(t.weight_heavy, FontWeight(700.0));
    assert_eq!(t.variation_regular, 440.0);
    assert_eq!(dark.typography.variation_regular, 420.0);
    assert_eq!(t.variation_medium, 560.0);
    assert_eq!(t.line_height_body, 1.5);
    assert_eq!(t.line_height_heading, 1.25);
    assert_eq!(t.line_height_heading_large, 1.1);
    assert_eq!(t.line_height_label, 1.25);
    assert_eq!(t.line_height_code, 1.5);
    assert_eq!(t.letter_spacing_normal, -0.01);
    assert_eq!(t.letter_spacing_tight, -0.1);
    assert_eq!(t.letter_spacing_tighter, -0.2);

    // Everything but the regular axis is mode-invariant.
    assert_eq!(light.typography.size_md, dark.typography.size_md);
    assert_eq!(light.typography.font_body, dark.typography.font_body);
}

fn font_size_px(style: &gpui::TextStyle) -> f32 {
    match style.font_size {
        AbsoluteLength::Pixels(pixels) => f32::from(pixels),
        AbsoluteLength::Rems(rems) => panic!("expected pixel font size, got {rems:?}"),
    }
}

fn line_height_fraction(style: &gpui::TextStyle) -> f32 {
    match style.line_height {
        DefiniteLength::Fraction(fraction) => fraction,
        DefiniteLength::Absolute(length) => {
            panic!("expected fractional line height, got {length:?}")
        }
    }
}

fn assert_text_preset(
    style: &gpui::TextStyle,
    size: f32,
    line_height: f32,
    weight: f32,
    family: &str,
) {
    assert_eq!(font_size_px(style), size);
    assert_eq!(line_height_fraction(style), line_height);
    assert_eq!(style.font_weight, FontWeight(weight));
    assert_eq!(style.font_family.as_ref(), family);

    let fallbacks = style
        .font_fallbacks
        .as_ref()
        .expect("text preset must carry fallbacks")
        .fallback_list();
    if family == "SFMono-Regular" {
        assert_eq!(fallbacks, ["Menlo", "monospace"]);
    } else {
        assert_eq!(fallbacks, ["sans-serif"]);
    }
}

#[test]
fn all_thirty_seven_text_presets_are_exact() {
    for (theme, regular) in [(OpenUiTheme::light(), 400.0), (OpenUiTheme::dark(), 400.0)] {
        let t = &theme.typography;
        let presets = [
            ("body_xs", t.body_xs(), 12.0, 1.5, regular, "Inter"),
            (
                "body_xs_heavy",
                t.body_xs_heavy(),
                12.0,
                1.5,
                560.0,
                "Inter",
            ),
            ("body_sm", t.body_sm(), 14.0, 1.5, regular, "Inter"),
            (
                "body_sm_heavy",
                t.body_sm_heavy(),
                14.0,
                1.5,
                560.0,
                "Inter",
            ),
            (
                "body_default",
                t.body_default(),
                16.0,
                1.5,
                regular,
                "Inter",
            ),
            (
                "body_default_heavy",
                t.body_default_heavy(),
                16.0,
                1.5,
                560.0,
                "Inter",
            ),
            ("body_lg", t.body_lg(), 18.0, 1.5, regular, "Inter"),
            (
                "body_lg_heavy",
                t.body_lg_heavy(),
                18.0,
                1.5,
                560.0,
                "Inter",
            ),
            ("heading_xs", t.heading_xs(), 16.0, 1.25, 600.0, "Inter"),
            ("heading_sm", t.heading_sm(), 18.0, 1.25, 600.0, "Inter"),
            ("heading_md", t.heading_md(), 24.0, 1.1, 600.0, "Inter"),
            ("heading_lg", t.heading_lg(), 28.0, 1.1, 600.0, "Inter"),
            ("heading_xl", t.heading_xl(), 32.0, 1.1, 700.0, "Inter"),
            ("label_xs", t.label_xs(), 12.0, 1.25, regular, "Inter"),
            (
                "label_xs_heavy",
                t.label_xs_heavy(),
                12.0,
                1.25,
                560.0,
                "Inter",
            ),
            ("label_sm", t.label_sm(), 14.0, 1.25, regular, "Inter"),
            (
                "label_sm_heavy",
                t.label_sm_heavy(),
                14.0,
                1.25,
                560.0,
                "Inter",
            ),
            (
                "label_default",
                t.label_default(),
                16.0,
                1.25,
                regular,
                "Inter",
            ),
            (
                "label_default_heavy",
                t.label_default_heavy(),
                16.0,
                1.25,
                560.0,
                "Inter",
            ),
            ("label_lg", t.label_lg(), 18.0, 1.25, regular, "Inter"),
            (
                "label_lg_heavy",
                t.label_lg_heavy(),
                18.0,
                1.25,
                560.0,
                "Inter",
            ),
            ("numbers_xs", t.numbers_xs(), 12.0, 1.5, regular, "Inter"),
            (
                "numbers_xs_heavy",
                t.numbers_xs_heavy(),
                12.0,
                1.5,
                560.0,
                "Inter",
            ),
            ("numbers_sm", t.numbers_sm(), 14.0, 1.5, regular, "Inter"),
            (
                "numbers_sm_heavy",
                t.numbers_sm_heavy(),
                14.0,
                1.5,
                560.0,
                "Inter",
            ),
            (
                "numbers_default",
                t.numbers_default(),
                16.0,
                1.5,
                regular,
                "Inter",
            ),
            (
                "numbers_default_heavy",
                t.numbers_default_heavy(),
                16.0,
                1.5,
                560.0,
                "Inter",
            ),
            ("numbers_lg", t.numbers_lg(), 18.0, 1.5, regular, "Inter"),
            (
                "numbers_lg_heavy",
                t.numbers_lg_heavy(),
                18.0,
                1.5,
                560.0,
                "Inter",
            ),
            (
                "numbers_heading_sm",
                t.numbers_heading_sm(),
                18.0,
                1.25,
                600.0,
                "Inter",
            ),
            (
                "numbers_heading_md",
                t.numbers_heading_md(),
                24.0,
                1.1,
                600.0,
                "Inter",
            ),
            (
                "numbers_heading_lg",
                t.numbers_heading_lg(),
                28.0,
                1.1,
                600.0,
                "Inter",
            ),
            (
                "numbers_heading_xl",
                t.numbers_heading_xl(),
                32.0,
                1.1,
                600.0,
                "Inter",
            ),
            ("code_sm", t.code_sm(), 12.0, 1.5, 400.0, "SFMono-Regular"),
            (
                "code_sm_heavy",
                t.code_sm_heavy(),
                12.0,
                1.5,
                700.0,
                "SFMono-Regular",
            ),
            (
                "code_default",
                t.code_default(),
                14.0,
                1.5,
                400.0,
                "SFMono-Regular",
            ),
            (
                "code_default_heavy",
                t.code_default_heavy(),
                14.0,
                1.5,
                700.0,
                "SFMono-Regular",
            ),
        ];

        assert_eq!(presets.len(), 37);
        for (name, style, size, line_height, weight, family) in &presets {
            assert_text_preset(style, *size, *line_height, *weight, family);
            let _ = name;
        }
    }
}

#[test]
fn text_preset_metadata_covers_all_37_styles() {
    assert_eq!(TextPreset::ALL.len(), 37);

    let theme = OpenUiTheme::light();
    let typography = &theme.typography;
    let mut tokens = Vec::new();
    for preset in TextPreset::ALL {
        let token = preset.scss_token();
        assert!(token.starts_with("--openui-text-"));
        assert!(!tokens.contains(&token), "duplicate token {token}");
        tokens.push(token);

        match preset {
            TextPreset::HeadingLg | TextPreset::HeadingXl => {
                assert_eq!(typography.letter_spacing(preset), LetterSpacing::Px(-0.1));
            }
            TextPreset::CodeSm
            | TextPreset::CodeSmHeavy
            | TextPreset::CodeDefault
            | TextPreset::CodeDefaultHeavy => {
                assert_eq!(typography.letter_spacing(preset), LetterSpacing::Px(0.0));
            }
            _ => {
                assert_eq!(typography.letter_spacing(preset), LetterSpacing::Em(-0.01));
            }
        }

        let style = typography.text_style_for(preset);
        assert!(font_size_px(&style) > 0.0);
        assert!(line_height_fraction(&style) >= 1.0);
        assert!(style.font_weight.0 >= 400.0);
        assert!(!style.font_family.is_empty());
    }

    // The preset dispatcher agrees with the named constructors.
    assert_eq!(
        typography.text_style_for(TextPreset::HeadingMd),
        typography.heading_md()
    );
    assert_eq!(
        typography.text_style_for(TextPreset::CodeDefaultHeavy),
        typography.code_default_heavy()
    );

    // Em tracking resolves against the font size.
    let body = typography.body_default();
    let size = px(font_size_px(&body));
    assert_eq!(f32::from(LetterSpacing::Em(-0.01).to_pixels(size)), -0.16);
    assert_eq!(f32::from(LetterSpacing::Px(-0.1).to_pixels(size)), -0.1);
}

#[test]
fn shadow_presets_have_exact_layers() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();

    for theme in [&light, &dark] {
        assert!(theme.shadow.none.is_empty());
        for preset in [
            &theme.shadow.s,
            &theme.shadow.m,
            &theme.shadow.l,
            &theme.shadow.xl,
            &theme.shadow.two_xl,
            &theme.shadow.three_xl,
        ] {
            assert_eq!(preset.len(), 2);
            for layer in preset {
                assert_eq!(layer.color.h, 0.0);
                assert_eq!(layer.color.s, 0.0);
                assert_eq!(layer.color.l, 0.0);
                assert!((0.0..=1.0).contains(&layer.color.a));
            }
        }
    }

    let light_alphas = [
        (&light.shadow.s, [0.02, 0.04]),
        (&light.shadow.m, [0.025, 0.05]),
        (&light.shadow.l, [0.05, 0.04]),
        (&light.shadow.xl, [0.08, 0.12]),
        (&light.shadow.two_xl, [0.12, 0.16]),
        (&light.shadow.three_xl, [0.16, 0.22]),
    ];
    let dark_alphas = [
        (&dark.shadow.s, [0.06, 0.10]),
        (&dark.shadow.m, [0.08, 0.12]),
        (&dark.shadow.l, [0.12, 0.10]),
        (&dark.shadow.xl, [0.16, 0.20]),
        (&dark.shadow.two_xl, [0.20, 0.24]),
        (&dark.shadow.three_xl, [0.24, 0.28]),
    ];
    for (layers, alphas) in light_alphas.into_iter().chain(dark_alphas) {
        for (layer, alpha) in layers.iter().zip(alphas) {
            assert_close(layer.color.a, alpha, 1e-6, "shadow alpha");
        }
    }

    // Exact xl geometry: 0 8px 16px -4px / 0 16px 32px -6px.
    let xl = &light.shadow.xl;
    assert_eq!(f32::from(xl[0].offset.x), 0.0);
    assert_eq!(f32::from(xl[0].offset.y), 8.0);
    assert_eq!(f32::from(xl[0].blur_radius), 16.0);
    assert_eq!(f32::from(xl[0].spread_radius), -4.0);
    assert_eq!(f32::from(xl[1].offset.y), 16.0);
    assert_eq!(f32::from(xl[1].blur_radius), 32.0);
    assert_eq!(f32::from(xl[1].spread_radius), -6.0);
}

// ---------------------------------------------------------------------------
// Charts
// ---------------------------------------------------------------------------

#[test]
fn chart_palette_has_eight_series_in_order() {
    let light = OpenUiTheme::light();
    let dark = OpenUiTheme::dark();

    for chart in [light.chart, dark.chart] {
        let series = chart.series();
        assert_eq!(series.len(), 8);
        assert_eq!(series[0], chart.cobalt);
        assert_eq!(series[1], chart.amber);
        assert_eq!(series[2], chart.cyan);
        assert_eq!(series[3], chart.pink);
        assert_eq!(series[4], chart.emerald);
        assert_eq!(series[5], chart.purple);
        assert_eq!(series[6], chart.orange);
        assert_eq!(series[7], chart.neutral);
        assert_eq!(chart.series_for(8), chart.cobalt);
        assert_eq!(chart.series_for(9), chart.amber);
        assert_eq!(chart.series_for(16), chart.cobalt);
        assert_eq!(chart.color_for(SeriesHue::Cobalt), chart.cobalt);
        assert_eq!(chart.color_for(SeriesHue::Amber), chart.amber);
        assert_eq!(chart.color_for(SeriesHue::Cyan), chart.cyan);
        assert_eq!(chart.color_for(SeriesHue::Pink), chart.pink);
        assert_eq!(chart.color_for(SeriesHue::Emerald), chart.emerald);
        assert_eq!(chart.color_for(SeriesHue::Purple), chart.purple);
        assert_eq!(chart.color_for(SeriesHue::Orange), chart.orange);
        assert_eq!(chart.color_for(SeriesHue::Neutral), chart.neutral);
    }
}

#[test]
fn chart_palette_values_match_the_spec() {
    let light = OpenUiTheme::light().chart;
    let dark = OpenUiTheme::dark().chart;

    // Reference 8-bit chart hex values use per-channel clamping for the few
    // out-of-gamut chart colours, while OKLCH conversion uses hue-preserving
    // chroma reduction; the difference is < 6/255.
    let light_hexes = [
        [0x25, 0x63, 0xEB], // cobalt
        [0xB9, 0x76, 0x00], // amber
        [0x00, 0x8A, 0xA3], // cyan
        [0xDB, 0x27, 0x77], // pink
        [0x2D, 0x96, 0x4C], // emerald
        [0xA8, 0x55, 0xF7], // purple
        [0xE2, 0x5C, 0x21], // orange
        [0x55, 0x55, 0x55], // neutral
    ];
    let dark_hexes = [
        [0x5E, 0x94, 0xFF], // cobalt
        [0xF2, 0xBF, 0x3F], // amber
        [0x44, 0xCA, 0xE7], // cyan
        [0xFB, 0x6C, 0x9F], // pink
        [0x63, 0xCB, 0x7B], // emerald
        [0xC1, 0x87, 0xFF], // purple
        [0xFA, 0x7A, 0x48], // orange
        [0xA4, 0xA4, 0xA4], // neutral
    ];

    for (series, hex) in light.series().into_iter().zip(light_hexes) {
        assert_hex_with_slop(series, hex, CHART_HEX_SLOP, "light chart");
    }
    for (series, hex) in dark.series().into_iter().zip(dark_hexes) {
        assert_hex_with_slop(series, hex, CHART_HEX_SLOP, "dark chart");
    }

    // Cobalt/pink/purple reuse the semantic token OKLCH literals in light mode.
    assert_eq!(light.cobalt, oklch(0.546, 0.215, 262.881));
    assert_eq!(light.pink, oklch(0.592, 0.218, 0.584));
    assert_eq!(light.purple, oklch(0.627, 0.233, 303.9));
}

#[test]
fn chart_strokes_clear_three_to_one_contrast() {
    for theme in [OpenUiTheme::light(), OpenUiTheme::dark()] {
        for series in theme.chart.series() {
            let on_background = contrast_ratio(series, theme.surface.background);
            let on_foreground = contrast_ratio(series, theme.surface.foreground);
            assert!(
                on_background >= 3.0,
                "{:?} on background: {on_background:.3}:1",
                theme.mode
            );
            assert!(
                on_foreground >= 3.0,
                "{:?} on foreground: {on_foreground:.3}:1",
                theme.mode
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Global accessor
// ---------------------------------------------------------------------------

#[test]
fn theme_types_are_constructible_and_reexported() {
    // Compile-time coverage of every re-exported group constructor.
    let _: SurfaceColors = OpenUiTheme::light().surface;
    let _: TextColors = OpenUiTheme::light().text;
    let _: InteractiveColors = OpenUiTheme::light().interactive;
    let _: ChatColors = OpenUiTheme::light().chat;
    let _: BorderColors = OpenUiTheme::light().border;
    let _: SpacingScale = OpenUiTheme::light().spacing;
    let _: RadiusScale = OpenUiTheme::light().radius;
    let _: TypographyScale = OpenUiTheme::light().typography;
    let _: ShadowScale = OpenUiTheme::light().shadow;
    let _: ChartPalette = OpenUiTheme::light().chart;

    // `ActiveTheme` is implemented for `App`; a generic bound proves it.
    fn assert_active_theme<T: ActiveTheme>() {}
    assert_active_theme::<gpui::App>();
}
