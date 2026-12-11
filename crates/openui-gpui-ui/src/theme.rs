//! Exact OpenUI visual theme for GPUI.
//!
//! Every value is defined from the OpenUI OKLCH token literals; the CSS
//! variable name is kept in the comment above each field.
//!
//! Light maps to the `:root` block, dark to the explicit
//! `:root[data-openui-theme="dark"]` block (identical to the media-dark block).
//! GPUI has no media queries, so the mode is always explicit.
//!
//! ```ignore
//! use gpui::App;
//! use openui_gpui_ui::{ActiveTheme, OpenUiTheme, ThemeMode};
//!
//! fn init(cx: &mut App) {
//!     OpenUiTheme::init(cx, ThemeMode::Light);
//!     cx.observe_global::<OpenUiTheme>(|cx, _| cx.refresh_windows())
//!         .detach();
//! }
//! ```

use gpui::{
    App, BoxShadow, FontFallbacks, FontWeight, Global, Hsla, Pixels, SharedString, TextStyle,
    WindowAppearance, hsla, point, px, relative,
};

use crate::color::{oklch, oklch_alpha};

/// Which OpenUI token set is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// The `:root` token block (`#F5F5F5` canvas).
    #[default]
    Light,
    /// The explicit dark token block (`#0A0A0A` canvas).
    Dark,
}

impl ThemeMode {
    /// `true` for [`ThemeMode::Dark`].
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// The opposite mode.
    pub fn toggle(self) -> Self {
        if self.is_dark() {
            Self::Light
        } else {
            Self::Dark
        }
    }

    /// Map a native window appearance to a theme mode.
    ///
    /// Only the two dark appearances select dark; every other appearance
    /// (including vibrant light/unknown) selects light.
    pub fn from_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            _ => Self::Light,
        }
    }
}

/// The complete OpenUI design-token set for one mode.
///
/// Construct once at startup or on toggle; never per frame. Read it from a
/// render method with [`ActiveTheme::openui_theme`] so a [`OpenUiTheme::set_mode`]
/// swap re-renders every observer.
#[derive(Clone, Debug)]
pub struct OpenUiTheme {
    /// Active mode.
    pub mode: ThemeMode,
    /// Core surfaces and semantic fills.
    pub surface: SurfaceColors,
    /// Text colours.
    pub text: TextColors,
    /// Interactive control states.
    pub interactive: InteractiveColors,
    /// Chat-specific colours.
    pub chat: ChatColors,
    /// Border colours.
    pub border: BorderColors,
    /// Spacing scale (mode-invariant).
    pub spacing: SpacingScale,
    /// Corner radii (mode-invariant).
    pub radius: RadiusScale,
    /// Font families, sizes, weights, line heights and composite presets.
    pub typography: TypographyScale,
    /// Multi-layer shadow presets.
    pub shadow: ShadowScale,
    /// Chart series palette.
    pub chart: ChartPalette,
}

impl Global for OpenUiTheme {}

impl Default for OpenUiTheme {
    fn default() -> Self {
        Self::light()
    }
}

impl OpenUiTheme {
    /// Build the light token set.
    pub fn light() -> Self {
        Self::for_mode(ThemeMode::Light)
    }

    /// Build the dark token set.
    pub fn dark() -> Self {
        Self::for_mode(ThemeMode::Dark)
    }

    /// Build the token set for an explicit mode.
    pub fn for_mode(mode: ThemeMode) -> Self {
        let dark = mode.is_dark();
        Self {
            mode,
            surface: if dark {
                SurfaceColors::dark()
            } else {
                SurfaceColors::light()
            },
            text: if dark {
                TextColors::dark()
            } else {
                TextColors::light()
            },
            interactive: InteractiveColors::tokens(),
            chat: if dark {
                ChatColors::dark()
            } else {
                ChatColors::light()
            },
            border: if dark {
                BorderColors::dark()
            } else {
                BorderColors::light()
            },
            spacing: SpacingScale::tokens(),
            radius: RadiusScale::tokens(),
            typography: TypographyScale::new(if dark { 420.0 } else { 440.0 }),
            shadow: if dark {
                ShadowScale::dark()
            } else {
                ShadowScale::light()
            },
            chart: if dark {
                ChartPalette::dark()
            } else {
                ChartPalette::light()
            },
        }
    }

    /// Install `mode` as the process-wide [`OpenUiTheme`] global.
    ///
    /// Emits `Effect::NotifyGlobalObservers`; a root view should also
    /// `observe_global::<OpenUiTheme>` and call `cx.notify()`.
    pub fn init(cx: &mut App, mode: ThemeMode) {
        init(cx, mode);
    }

    /// Replace the global theme when `mode` differs from the installed mode.
    pub fn set_mode(cx: &mut App, mode: ThemeMode) {
        set_mode(cx, mode);
    }

    /// `true` when this is a dark token set.
    pub fn is_dark(&self) -> bool {
        self.mode.is_dark()
    }
}

/// Read the installed [`OpenUiTheme`] from any GPUI context.
///
/// Implemented for [`gpui::App`]; `Context<T>` derefs to `App`, so
/// `cx.openui_theme()` works in components. Panics if no theme global has been
/// installed (call [`OpenUiTheme::init`] during app bootstrap).
pub trait ActiveTheme {
    /// The currently installed theme.
    fn openui_theme(&self) -> &OpenUiTheme;
}

impl ActiveTheme for App {
    fn openui_theme(&self) -> &OpenUiTheme {
        self.global::<OpenUiTheme>()
    }
}

/// Install `mode` as the process-wide [`OpenUiTheme`] global.
pub fn init(cx: &mut App, mode: ThemeMode) {
    cx.set_global(OpenUiTheme::for_mode(mode));
}

/// Replace the global theme when `mode` differs from the installed mode.
///
/// Also installs the theme when none has been set yet.
pub fn set_mode(cx: &mut App, mode: ThemeMode) {
    if cx.try_global::<OpenUiTheme>().map(|theme| theme.mode) != Some(mode) {
        cx.set_global(OpenUiTheme::for_mode(mode));
    }
}

// ---------------------------------------------------------------------------
// Surfaces
// ---------------------------------------------------------------------------

/// Core surfaces, semantic fills and the two pre-computed `color-mix` surfaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceColors {
    /// `--openui-background`
    pub background: Hsla,
    /// `--openui-foreground`
    pub foreground: Hsla,
    /// `--openui-popover-background`
    pub popover_background: Hsla,
    /// `--openui-sunk-light`
    pub sunk_light: Hsla,
    /// `--openui-sunk`
    pub sunk: Hsla,
    /// `--openui-sunk-deep`
    pub sunk_deep: Hsla,
    /// `--openui-elevated-light`
    pub elevated_light: Hsla,
    /// `--openui-elevated`
    pub elevated: Hsla,
    /// `--openui-elevated-strong`
    pub elevated_strong: Hsla,
    /// `--openui-elevated-intense`
    pub elevated_intense: Hsla,
    /// `--openui-overlay`
    pub overlay: Hsla,
    /// `--openui-highlight-subtle`
    pub highlight_subtle: Hsla,
    /// `--openui-highlight`
    pub highlight: Hsla,
    /// `--openui-highlight-strong`
    pub highlight_strong: Hsla,
    /// `--openui-highlight-intense`
    pub highlight_intense: Hsla,
    /// `--openui-inverted-background`
    pub inverted_background: Hsla,
    /// `--openui-info-background`
    pub info_background: Hsla,
    /// `--openui-success-background`
    pub success_background: Hsla,
    /// `--openui-alert-background`
    pub alert_background: Hsla,
    /// `--openui-danger-background`
    pub danger_background: Hsla,
    /// `--openui-purple-background`
    pub purple_background: Hsla,
    /// `--openui-pink-background`
    pub pink_background: Hsla,
    /// Derived: `foreground` mixed with white 6% (see docs §3.5).
    pub menu: Hsla,
    /// Derived: `foreground` mixed with white 3% (see docs §3.5).
    pub composer: Hsla,
}

impl SurfaceColors {
    fn light() -> Self {
        Self {
            // --openui-background: oklch(0.97 0 89.876 / 1)  #F5F5F5
            background: oklch(0.97, 0.0, 89.876),
            // --openui-foreground: oklch(0.994 0 89.876 / 1)  #FDFDFD
            foreground: oklch(0.994, 0.0, 89.876),
            // --openui-popover-background: oklch(0.994 0 89.876 / 1)
            popover_background: oklch(0.994, 0.0, 89.876),
            // --openui-sunk-light: oklch(0.097 0 0 / 0.02)
            sunk_light: oklch_alpha(0.097, 0.0, 0.0, 0.02),
            // --openui-sunk: oklch(0.097 0 0 / 0.04)
            sunk: oklch_alpha(0.097, 0.0, 0.0, 0.04),
            // --openui-sunk-deep: oklch(0.097 0 0 / 0.08)
            sunk_deep: oklch_alpha(0.097, 0.0, 0.0, 0.08),
            // --openui-elevated-light: oklch(0.097 0 0 / 0.04)
            elevated_light: oklch_alpha(0.097, 0.0, 0.0, 0.04),
            // --openui-elevated: oklch(0.097 0 0 / 0.08)
            elevated: oklch_alpha(0.097, 0.0, 0.0, 0.08),
            // --openui-elevated-strong: oklch(0.097 0 0 / 0.16)
            elevated_strong: oklch_alpha(0.097, 0.0, 0.0, 0.16),
            // --openui-elevated-intense: oklch(0.097 0 0 / 0.32)
            elevated_intense: oklch_alpha(0.097, 0.0, 0.0, 0.32),
            // --openui-overlay: oklch(0 0 0 / 0.4)
            overlay: oklch_alpha(0.0, 0.0, 0.0, 0.4),
            // --openui-highlight-subtle: oklch(0.097 0 0 / 0.02)
            highlight_subtle: oklch_alpha(0.097, 0.0, 0.0, 0.02),
            // --openui-highlight: oklch(0.097 0 0 / 0.04)
            highlight: oklch_alpha(0.097, 0.0, 0.0, 0.04),
            // --openui-highlight-strong: oklch(0.097 0 0 / 0.08)
            highlight_strong: oklch_alpha(0.097, 0.0, 0.0, 0.08),
            // --openui-highlight-intense: oklch(0.097 0 0 / 0.32)
            highlight_intense: oklch_alpha(0.097, 0.0, 0.0, 0.32),
            // --openui-inverted-background: oklch(0.097 0 0 / 1)  #030303
            inverted_background: oklch(0.097, 0.0, 0.0),
            // --openui-info-background: oklch(0.623 0.188 259.815 / 0.12)
            info_background: oklch_alpha(0.623, 0.188, 259.815, 0.12),
            // --openui-success-background: oklch(0.627 0.17 149.214 / 0.12)
            success_background: oklch_alpha(0.627, 0.17, 149.214, 0.12),
            // --openui-alert-background: oklch(0.795 0.162 86.047 / 0.16)
            alert_background: oklch_alpha(0.795, 0.162, 86.047, 0.16),
            // --openui-danger-background: oklch(0.577 0.215 27.325 / 0.12)
            danger_background: oklch_alpha(0.577, 0.215, 27.325, 0.12),
            // --openui-purple-background: oklch(0.627 0.233 303.9 / 0.12)
            purple_background: oklch_alpha(0.627, 0.233, 303.9, 0.12),
            // --openui-pink-background: oklch(0.592 0.218 0.584 / 0.12)
            pink_background: oklch_alpha(0.592, 0.218, 0.584, 0.12),
            // Derived: foreground + white 6% => oklch(0.99436 0 89.876 / 1)  #FDFDFD
            menu: oklch(0.994_36, 0.0, 89.876),
            // Derived: foreground + white 3% => oklch(0.99418 0 89.876 / 1)  #FDFDFD
            composer: oklch(0.994_18, 0.0, 89.876),
        }
    }

    fn dark() -> Self {
        Self {
            // --openui-background: oklch(0.145 0 0 / 1)  #0A0A0A
            background: oklch(0.145, 0.0, 0.0),
            // --openui-foreground: oklch(0.205 0 0 / 1)  #171717
            foreground: oklch(0.205, 0.0, 0.0),
            // --openui-popover-background: oklch(0.205 0 0 / 1)
            popover_background: oklch(0.205, 0.0, 0.0),
            // --openui-sunk-light: oklch(0.994 0 89.876 / 0.02)
            sunk_light: oklch_alpha(0.994, 0.0, 89.876, 0.02),
            // --openui-sunk: oklch(0.994 0 89.876 / 0.04)
            sunk: oklch_alpha(0.994, 0.0, 89.876, 0.04),
            // --openui-sunk-deep: oklch(0.994 0 89.876 / 0.08)
            sunk_deep: oklch_alpha(0.994, 0.0, 89.876, 0.08),
            // --openui-elevated-light: oklch(0.994 0 89.876 / 0.04)
            elevated_light: oklch_alpha(0.994, 0.0, 89.876, 0.04),
            // --openui-elevated: oklch(0.994 0 89.876 / 0.08)
            elevated: oklch_alpha(0.994, 0.0, 89.876, 0.08),
            // --openui-elevated-strong: oklch(0.994 0 89.876 / 0.16)
            elevated_strong: oklch_alpha(0.994, 0.0, 89.876, 0.16),
            // --openui-elevated-intense: oklch(0.994 0 89.876 / 0.32)
            elevated_intense: oklch_alpha(0.994, 0.0, 89.876, 0.32),
            // --openui-overlay: oklch(0 0 0 / 0.6)
            overlay: oklch_alpha(0.0, 0.0, 0.0, 0.6),
            // --openui-highlight-subtle: oklch(0.994 0 89.876 / 0.02)
            highlight_subtle: oklch_alpha(0.994, 0.0, 89.876, 0.02),
            // --openui-highlight: oklch(0.994 0 89.876 / 0.04)
            highlight: oklch_alpha(0.994, 0.0, 89.876, 0.04),
            // --openui-highlight-strong: oklch(0.994 0 89.876 / 0.08)
            highlight_strong: oklch_alpha(0.994, 0.0, 89.876, 0.08),
            // --openui-highlight-intense: oklch(0.994 0 89.876 / 0.3)  (0.3, not 0.32)
            highlight_intense: oklch_alpha(0.994, 0.0, 89.876, 0.3),
            // --openui-inverted-background: oklch(0.994 0 89.876 / 1)  #FDFDFD
            inverted_background: oklch(0.994, 0.0, 89.876),
            // --openui-info-background: oklch(0.623 0.188 259.815 / 0.12)  (same)
            info_background: oklch_alpha(0.623, 0.188, 259.815, 0.12),
            // --openui-success-background: oklch(0.627 0.17 149.214 / 0.12)  (same)
            success_background: oklch_alpha(0.627, 0.17, 149.214, 0.12),
            // --openui-alert-background: oklch(0.795 0.162 86.047 / 0.16)  (same)
            alert_background: oklch_alpha(0.795, 0.162, 86.047, 0.16),
            // --openui-danger-background: oklch(0.577 0.215 27.325 / 0.12)  (same)
            danger_background: oklch_alpha(0.577, 0.215, 27.325, 0.12),
            // --openui-purple-background: oklch(0.627 0.233 303.9 / 0.12)  (same)
            purple_background: oklch_alpha(0.627, 0.233, 303.9, 0.12),
            // --openui-pink-background: oklch(0.592 0.218 0.584 / 0.12)  (same)
            pink_background: oklch_alpha(0.592, 0.218, 0.584, 0.12),
            // Derived: foreground + white 6% => oklch(0.2527 0 0 / 1)  #222222
            menu: oklch(0.252_7, 0.0, 0.0),
            // Derived: foreground + white 3% => oklch(0.22885 0 0 / 1)  #1D1D1D
            composer: oklch(0.228_85, 0.0, 0.0),
        }
    }
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// Text colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextColors {
    /// `--openui-text-neutral-primary`
    pub neutral_primary: Hsla,
    /// `--openui-text-neutral-secondary`
    pub neutral_secondary: Hsla,
    /// `--openui-text-neutral-tertiary`
    pub neutral_tertiary: Hsla,
    /// `--openui-text-neutral-link`
    pub neutral_link: Hsla,
    /// `--openui-text-brand`
    pub brand: Hsla,
    /// `--openui-text-white`
    pub white: Hsla,
    /// `--openui-text-black`
    pub black: Hsla,
    /// `--openui-text-accent-primary`
    pub accent_primary: Hsla,
    /// `--openui-text-accent-secondary`
    pub accent_secondary: Hsla,
    /// `--openui-text-accent-tertiary`
    pub accent_tertiary: Hsla,
    /// `--openui-text-success-primary`
    pub success_primary: Hsla,
    /// `--openui-text-success-inverted`
    pub success_inverted: Hsla,
    /// `--openui-text-alert-primary`
    pub alert_primary: Hsla,
    /// `--openui-text-alert-inverted`
    pub alert_inverted: Hsla,
    /// `--openui-text-danger-primary`
    pub danger_primary: Hsla,
    /// `--openui-text-danger-secondary`
    pub danger_secondary: Hsla,
    /// `--openui-text-danger-tertiary`
    pub danger_tertiary: Hsla,
    /// `--openui-text-danger-inverted-primary`
    pub danger_inverted_primary: Hsla,
    /// `--openui-text-danger-inverted-secondary`
    pub danger_inverted_secondary: Hsla,
    /// `--openui-text-danger-inverted-tertiary`
    pub danger_inverted_tertiary: Hsla,
    /// `--openui-text-info-primary`
    pub info_primary: Hsla,
    /// `--openui-text-info-inverted`
    pub info_inverted: Hsla,
    /// `--openui-text-pink-primary`
    pub pink_primary: Hsla,
    /// `--openui-text-pink-inverted`
    pub pink_inverted: Hsla,
    /// `--openui-text-purple-primary`
    pub purple_primary: Hsla,
    /// `--openui-text-purple-inverted`
    pub purple_inverted: Hsla,
}

impl TextColors {
    fn light() -> Self {
        Self {
            // --openui-text-neutral-primary: oklch(0.097 0 0 / 1)  #030303
            neutral_primary: oklch(0.097, 0.0, 0.0),
            // --openui-text-neutral-secondary: oklch(0.097 0 0 / 0.6)
            neutral_secondary: oklch_alpha(0.097, 0.0, 0.0, 0.6),
            // --openui-text-neutral-tertiary: oklch(0.097 0 0 / 0.2)
            neutral_tertiary: oklch_alpha(0.097, 0.0, 0.0, 0.2),
            // --openui-text-neutral-link: oklch(0.097 0 0 / 1)
            neutral_link: oklch(0.097, 0.0, 0.0),
            // --openui-text-brand: oklch(0.546 0.215 262.881 / 1)  #2563EB
            brand: oklch(0.546, 0.215, 262.881),
            // --openui-text-white: oklch(1 0 89.876 / 1)
            white: oklch(1.0, 0.0, 89.876),
            // --openui-text-black: oklch(0 0 0 / 1)
            black: oklch(0.0, 0.0, 0.0),
            // --openui-text-accent-primary: oklch(0.994 0 89.876 / 1)
            accent_primary: oklch(0.994, 0.0, 89.876),
            // --openui-text-accent-secondary: oklch(0.994 0 89.876 / 0.5)
            accent_secondary: oklch_alpha(0.994, 0.0, 89.876, 0.5),
            // --openui-text-accent-tertiary: oklch(0.994 0 89.876 / 0.2)
            accent_tertiary: oklch_alpha(0.994, 0.0, 89.876, 0.2),
            // --openui-text-success-primary: oklch(0.448 0.108 151.328 / 1)
            success_primary: oklch(0.448, 0.108, 151.328),
            // --openui-text-success-inverted: oklch(0.962 0.043 156.743 / 1)
            success_inverted: oklch(0.962, 0.043, 156.743),
            // --openui-text-alert-primary: oklch(0.476 0.103 61.907 / 1)
            alert_primary: oklch(0.476, 0.103, 61.907),
            // --openui-text-alert-inverted: oklch(0.973 0.069 103.193 / 1)
            alert_inverted: oklch(0.973, 0.069, 103.193),
            // --openui-text-danger-primary: oklch(0.505 0.19 27.518 / 1)
            danger_primary: oklch(0.505, 0.19, 27.518),
            // --openui-text-danger-secondary: oklch(0.711 0.166 22.216 / 1)
            danger_secondary: oklch(0.711, 0.166, 22.216),
            // --openui-text-danger-tertiary: oklch(0.808 0.103 19.571 / 1)
            danger_tertiary: oklch(0.808, 0.103, 19.571),
            // --openui-text-danger-inverted-primary: oklch(0.982 0.009 17.303 / 1)
            danger_inverted_primary: oklch(0.982, 0.009, 17.303),
            // --openui-text-danger-inverted-secondary: oklch(0.982 0.009 17.303 / 0.5)
            danger_inverted_secondary: oklch_alpha(0.982, 0.009, 17.303, 0.5),
            // --openui-text-danger-inverted-tertiary: oklch(0.982 0.009 17.303 / 0.3)
            danger_inverted_tertiary: oklch_alpha(0.982, 0.009, 17.303, 0.3),
            // --openui-text-info-primary: oklch(0.424 0.181 265.638 / 1)
            info_primary: oklch(0.424, 0.181, 265.638),
            // --openui-text-info-inverted: oklch(0.932 0.032 255.585 / 1)
            info_inverted: oklch(0.932, 0.032, 255.585),
            // --openui-text-pink-primary: oklch(0.459 0.17 3.815 / 1)
            pink_primary: oklch(0.459, 0.17, 3.815),
            // --openui-text-pink-inverted: oklch(0.948 0.028 342.258 / 1)
            pink_inverted: oklch(0.948, 0.028, 342.258),
            // --openui-text-purple-primary: oklch(0.438 0.198 303.724 / 1)
            purple_primary: oklch(0.438, 0.198, 303.724),
            // --openui-text-purple-inverted: oklch(0.946 0.033 307.174 / 1)
            purple_inverted: oklch(0.946, 0.033, 307.174),
        }
    }

    fn dark() -> Self {
        Self {
            // --openui-text-neutral-primary: oklch(0.985 0 89.876 / 1)  #FAFAFA
            neutral_primary: oklch(0.985, 0.0, 89.876),
            // --openui-text-neutral-secondary: oklch(0.985 0 89.876 / 0.6)
            neutral_secondary: oklch_alpha(0.985, 0.0, 89.876, 0.6),
            // --openui-text-neutral-tertiary: oklch(0.985 0 89.876 / 0.2)
            neutral_tertiary: oklch_alpha(0.985, 0.0, 89.876, 0.2),
            // --openui-text-neutral-link: oklch(0.985 0 89.876 / 1)
            neutral_link: oklch(0.985, 0.0, 89.876),
            // --openui-text-brand: oklch(0.546 0.215 262.881 / 1)  (same)
            brand: oklch(0.546, 0.215, 262.881),
            // --openui-text-white: oklch(1 0 89.876 / 1)  (same)
            white: oklch(1.0, 0.0, 89.876),
            // --openui-text-black: oklch(0 0 0 / 1)  (same)
            black: oklch(0.0, 0.0, 0.0),
            // --openui-text-accent-primary: oklch(0.994 0 89.876 / 1)  (same)
            accent_primary: oklch(0.994, 0.0, 89.876),
            // --openui-text-accent-secondary: oklch(0.994 0 89.876 / 0.5)  (same)
            accent_secondary: oklch_alpha(0.994, 0.0, 89.876, 0.5),
            // --openui-text-accent-tertiary: oklch(0.994 0 89.876 / 0.2)  (same)
            accent_tertiary: oklch_alpha(0.994, 0.0, 89.876, 0.2),
            // --openui-text-success-primary: oklch(0.871 0.136 154.449 / 1)
            success_primary: oklch(0.871, 0.136, 154.449),
            // --openui-text-success-inverted: oklch(0.962 0.043 156.743 / 1)  (same)
            success_inverted: oklch(0.962, 0.043, 156.743),
            // --openui-text-alert-primary: oklch(0.905 0.166 98.111 / 1)
            alert_primary: oklch(0.905, 0.166, 98.111),
            // --openui-text-alert-inverted: oklch(0.973 0.069 103.193 / 1)  (same)
            alert_inverted: oklch(0.973, 0.069, 103.193),
            // --openui-text-danger-primary: oklch(0.808 0.103 19.571 / 1)
            danger_primary: oklch(0.808, 0.103, 19.571),
            // --openui-text-danger-secondary: oklch(0.885 0.059 18.334 / 1)
            danger_secondary: oklch(0.885, 0.059, 18.334),
            // --openui-text-danger-tertiary: oklch(0.936 0.031 17.717 / 1)
            danger_tertiary: oklch(0.936, 0.031, 17.717),
            // --openui-text-danger-inverted-primary: oklch(0.982 0.009 17.303 / 1)  (same)
            danger_inverted_primary: oklch(0.982, 0.009, 17.303),
            // --openui-text-danger-inverted-secondary: oklch(0.982 0.009 17.303 / 0.5)
            danger_inverted_secondary: oklch_alpha(0.982, 0.009, 17.303, 0.5),
            // --openui-text-danger-inverted-tertiary: oklch(0.982 0.009 17.303 / 0.3)
            danger_inverted_tertiary: oklch_alpha(0.982, 0.009, 17.303, 0.3),
            // --openui-text-info-primary: oklch(0.809 0.096 251.813 / 1)
            info_primary: oklch(0.809, 0.096, 251.813),
            // --openui-text-info-inverted: oklch(0.932 0.032 255.585 / 1)  (same)
            info_inverted: oklch(0.932, 0.032, 255.585),
            // --openui-text-pink-primary: oklch(0.823 0.11 346.018 / 1)
            pink_primary: oklch(0.823, 0.11, 346.018),
            // --openui-text-pink-inverted: oklch(0.948 0.028 342.258 / 1)  (same)
            pink_inverted: oklch(0.948, 0.028, 342.258),
            // --openui-text-purple-primary: oklch(0.827 0.108 306.383 / 1)
            purple_primary: oklch(0.827, 0.108, 306.383),
            // --openui-text-purple-inverted: oklch(0.946 0.033 307.174 / 1)  (same)
            purple_inverted: oklch(0.946, 0.033, 307.174),
        }
    }
}

// ---------------------------------------------------------------------------
// Interactive, chat, borders
// ---------------------------------------------------------------------------

/// Interactive control state colours. Identical in both modes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InteractiveColors {
    /// `--openui-interactive-accent-default`
    pub accent_default: Hsla,
    /// `--openui-interactive-accent-hover`
    pub accent_hover: Hsla,
    /// `--openui-interactive-accent-disabled`
    pub accent_disabled: Hsla,
    /// `--openui-interactive-accent-pressed`
    pub accent_pressed: Hsla,
    /// `--openui-interactive-destructive-default`
    pub destructive_default: Hsla,
    /// `--openui-interactive-destructive-hover`
    pub destructive_hover: Hsla,
    /// `--openui-interactive-destructive-disabled`
    pub destructive_disabled: Hsla,
    /// `--openui-interactive-destructive-pressed`
    pub destructive_pressed: Hsla,
    /// `--openui-interactive-destructive-accent-default`
    pub destructive_accent_default: Hsla,
    /// `--openui-interactive-destructive-accent-hover`
    pub destructive_accent_hover: Hsla,
    /// `--openui-interactive-destructive-accent-pressed`
    pub destructive_accent_pressed: Hsla,
    /// `--openui-interactive-destructive-accent-disabled`
    pub destructive_accent_disabled: Hsla,
}

impl InteractiveColors {
    fn tokens() -> Self {
        Self {
            // --openui-interactive-accent-default: oklch(0.546 0.215 262.881 / 1)  #2563EB
            accent_default: oklch(0.546, 0.215, 262.881),
            // --openui-interactive-accent-hover: oklch(0.546 0.215 262.881 / 0.8)
            accent_hover: oklch_alpha(0.546, 0.215, 262.881, 0.8),
            // --openui-interactive-accent-disabled: oklch(0.546 0.215 262.881 / 0.4)
            accent_disabled: oklch_alpha(0.546, 0.215, 262.881, 0.4),
            // --openui-interactive-accent-pressed: oklch(0.546 0.215 262.881 / 1)
            accent_pressed: oklch(0.546, 0.215, 262.881),
            // --openui-interactive-destructive-default: oklch(0.577 0.215 27.325 / 0.02)
            destructive_default: oklch_alpha(0.577, 0.215, 27.325, 0.02),
            // --openui-interactive-destructive-hover: oklch(0.577 0.215 27.325 / 0.08)
            destructive_hover: oklch_alpha(0.577, 0.215, 27.325, 0.08),
            // --openui-interactive-destructive-disabled: oklch(0.577 0.215 27.325 / 0.02)
            destructive_disabled: oklch_alpha(0.577, 0.215, 27.325, 0.02),
            // --openui-interactive-destructive-pressed: oklch(0.577 0.215 27.325 / 0.1)
            destructive_pressed: oklch_alpha(0.577, 0.215, 27.325, 0.1),
            // --openui-interactive-destructive-accent-default: oklch(0.577 0.215 27.325 / 1)
            destructive_accent_default: oklch(0.577, 0.215, 27.325),
            // --openui-interactive-destructive-accent-hover: oklch(0.637 0.208 25.331 / 1)
            destructive_accent_hover: oklch(0.637, 0.208, 25.331),
            // --openui-interactive-destructive-accent-pressed: oklch(0.505 0.19 27.518 / 1)
            destructive_accent_pressed: oklch(0.505, 0.19, 27.518),
            // --openui-interactive-destructive-accent-disabled: oklch(0.577 0.215 27.325 / 0.4)
            destructive_accent_disabled: oklch_alpha(0.577, 0.215, 27.325, 0.4),
        }
    }
}

/// Chat-specific colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChatColors {
    /// `--openui-chat-user-response-bg` (attachment chip; optional tinted bubble).
    pub user_response_bg: Hsla,
    /// `--openui-chat-user-response-text`.
    pub user_response_text: Hsla,
}

impl ChatColors {
    fn light() -> Self {
        Self {
            // --openui-chat-user-response-bg: oklch(0.097 0 0 / 0.08)
            user_response_bg: oklch_alpha(0.097, 0.0, 0.0, 0.08),
            // --openui-chat-user-response-text: oklch(0.097 0 0 / 1)
            user_response_text: oklch(0.097, 0.0, 0.0),
        }
    }

    fn dark() -> Self {
        Self {
            // --openui-chat-user-response-bg: oklch(0.994 0 89.876 / 0.08)
            user_response_bg: oklch_alpha(0.994, 0.0, 89.876, 0.08),
            // --openui-chat-user-response-text: oklch(0.985 0 89.876 / 1)
            user_response_text: oklch(0.985, 0.0, 89.876),
        }
    }
}

/// Border colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderColors {
    /// `--openui-border-default`
    pub default: Hsla,
    /// `--openui-border-interactive`
    pub interactive: Hsla,
    /// `--openui-border-interactive-emphasis`
    pub interactive_emphasis: Hsla,
    /// `--openui-border-interactive-selected`
    pub interactive_selected: Hsla,
    /// `--openui-border-accent`
    pub accent: Hsla,
    /// `--openui-border-accent-emphasis`
    pub accent_emphasis: Hsla,
    /// `--openui-border-info`
    pub info: Hsla,
    /// `--openui-border-info-emphasis`
    pub info_emphasis: Hsla,
    /// `--openui-border-alert`
    pub alert: Hsla,
    /// `--openui-border-alert-emphasis`
    pub alert_emphasis: Hsla,
    /// `--openui-border-success`
    pub success: Hsla,
    /// `--openui-border-success-emphasis`
    pub success_emphasis: Hsla,
    /// `--openui-border-danger`
    pub danger: Hsla,
    /// `--openui-border-danger-emphasis`
    pub danger_emphasis: Hsla,
}

impl BorderColors {
    fn light() -> Self {
        Self {
            // --openui-border-default: oklch(0.097 0 0 / 0.06)
            default: oklch_alpha(0.097, 0.0, 0.0, 0.06),
            // --openui-border-interactive: oklch(0.097 0 0 / 0.12)
            interactive: oklch_alpha(0.097, 0.0, 0.0, 0.12),
            // --openui-border-interactive-emphasis: oklch(0.097 0 0 / 0.3)
            interactive_emphasis: oklch_alpha(0.097, 0.0, 0.0, 0.3),
            // --openui-border-interactive-selected: oklch(0.097 0 0 / 1)
            interactive_selected: oklch(0.097, 0.0, 0.0),
            // --openui-border-accent: oklch(0.546 0.215 262.881 / 0.08)
            accent: oklch_alpha(0.546, 0.215, 262.881, 0.08),
            // --openui-border-accent-emphasis: oklch(0.546 0.215 262.881 / 0.3)
            accent_emphasis: oklch_alpha(0.546, 0.215, 262.881, 0.3),
            // --openui-border-info: oklch(0.623 0.188 259.815 / 0.08)
            info: oklch_alpha(0.623, 0.188, 259.815, 0.08),
            // --openui-border-info-emphasis: oklch(0.546 0.215 262.881 / 1)
            info_emphasis: oklch(0.546, 0.215, 262.881),
            // --openui-border-alert: oklch(0.861 0.173 91.936 / 0.08)
            alert: oklch_alpha(0.861, 0.173, 91.936, 0.08),
            // --openui-border-alert-emphasis: oklch(0.681 0.142 75.834 / 1)
            alert_emphasis: oklch(0.681, 0.142, 75.834),
            // --openui-border-success: oklch(0.627 0.17 149.214 / 0.08)
            success: oklch_alpha(0.627, 0.17, 149.214, 0.08),
            // --openui-border-success-emphasis: oklch(0.627 0.17 149.214 / 1)
            success_emphasis: oklch(0.627, 0.17, 149.214),
            // --openui-border-danger: oklch(0.577 0.215 27.325 / 0.08)
            danger: oklch_alpha(0.577, 0.215, 27.325, 0.08),
            // --openui-border-danger-emphasis: oklch(0.577 0.215 27.325 / 1)
            danger_emphasis: oklch(0.577, 0.215, 27.325),
        }
    }

    fn dark() -> Self {
        Self {
            // --openui-border-default: oklch(0.994 0 89.876 / 0.06)
            default: oklch_alpha(0.994, 0.0, 89.876, 0.06),
            // --openui-border-interactive: oklch(0.994 0 89.876 / 0.12)
            interactive: oklch_alpha(0.994, 0.0, 89.876, 0.12),
            // --openui-border-interactive-emphasis: oklch(0.994 0 89.876 / 0.4)
            interactive_emphasis: oklch_alpha(0.994, 0.0, 89.876, 0.4),
            // --openui-border-interactive-selected: oklch(0.985 0 89.876 / 1)
            interactive_selected: oklch(0.985, 0.0, 89.876),
            // --openui-border-accent: oklch(0.546 0.215 262.881 / 0.2)
            accent: oklch_alpha(0.546, 0.215, 262.881, 0.2),
            // --openui-border-accent-emphasis: oklch(0.546 0.215 262.881 / 0.4)
            accent_emphasis: oklch_alpha(0.546, 0.215, 262.881, 0.4),
            // --openui-border-info: oklch(0.623 0.188 259.815 / 0.08)  (same)
            info: oklch_alpha(0.623, 0.188, 259.815, 0.08),
            // --openui-border-info-emphasis: oklch(0.546 0.215 262.881 / 1)  (same)
            info_emphasis: oklch(0.546, 0.215, 262.881),
            // --openui-border-alert: oklch(0.861 0.173 91.936 / 0.08)  (same)
            alert: oklch_alpha(0.861, 0.173, 91.936, 0.08),
            // --openui-border-alert-emphasis: oklch(0.681 0.142 75.834 / 1)  (same)
            alert_emphasis: oklch(0.681, 0.142, 75.834),
            // --openui-border-success: oklch(0.627 0.17 149.214 / 0.08)  (same)
            success: oklch_alpha(0.627, 0.17, 149.214, 0.08),
            // --openui-border-success-emphasis: oklch(0.627 0.17 149.214 / 1)  (same)
            success_emphasis: oklch(0.627, 0.17, 149.214),
            // --openui-border-danger: oklch(0.577 0.215 27.325 / 0.08)  (same)
            danger: oklch_alpha(0.577, 0.215, 27.325, 0.08),
            // --openui-border-danger-emphasis: oklch(0.577 0.215 27.325 / 1)  (same)
            danger_emphasis: oklch(0.577, 0.215, 27.325),
        }
    }
}

// ---------------------------------------------------------------------------
// Scales
// ---------------------------------------------------------------------------

/// Spacing scale in logical pixels (`--openui-space-*`). Mode-invariant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpacingScale {
    /// `--openui-space-000` (0px)
    pub zero: Pixels,
    /// `--openui-space-3xs` (2px)
    pub three_xs: Pixels,
    /// `--openui-space-2xs` (4px)
    pub two_xs: Pixels,
    /// `--openui-space-xs` (6px)
    pub xs: Pixels,
    /// `--openui-space-s` (8px)
    pub s: Pixels,
    /// `--openui-space-s-m` (10px)
    pub s_m: Pixels,
    /// `--openui-space-m` (12px)
    pub m: Pixels,
    /// `--openui-space-m-l` (16px)
    pub m_l: Pixels,
    /// `--openui-space-l` (18px)
    pub l: Pixels,
    /// `--openui-space-xl` (24px)
    pub xl: Pixels,
    /// `--openui-space-2xl` (36px)
    pub two_xl: Pixels,
    /// `--openui-space-3xl` (48px)
    pub three_xl: Pixels,
}

impl SpacingScale {
    fn tokens() -> Self {
        Self {
            zero: px(0.0),      // --openui-space-000: 0
            three_xs: px(2.0),  // --openui-space-3xs: 2px
            two_xs: px(4.0),    // --openui-space-2xs: 4px
            xs: px(6.0),        // --openui-space-xs: 6px
            s: px(8.0),         // --openui-space-s: 8px
            s_m: px(10.0),      // --openui-space-s-m: 10px
            m: px(12.0),        // --openui-space-m: 12px
            m_l: px(16.0),      // --openui-space-m-l: 16px
            l: px(18.0),        // --openui-space-l: 18px
            xl: px(24.0),       // --openui-space-xl: 24px
            two_xl: px(36.0),   // --openui-space-2xl: 36px
            three_xl: px(48.0), // --openui-space-3xl: 48px
        }
    }
}

/// Corner radii in logical pixels (`--openui-radius-*`). Mode-invariant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiusScale {
    /// `--openui-radius-none` (0px)
    pub none: Pixels,
    /// `--openui-radius-3xs` (1px)
    pub three_xs: Pixels,
    /// `--openui-radius-2xs` (2px)
    pub two_xs: Pixels,
    /// `--openui-radius-xs` (4px)
    pub xs: Pixels,
    /// `--openui-radius-s` (6px)
    pub s: Pixels,
    /// `--openui-radius-m` (8px)
    pub m: Pixels,
    /// `--openui-radius-l` (10px)
    pub l: Pixels,
    /// `--openui-radius-xl` (12px)
    pub xl: Pixels,
    /// `--openui-radius-2xl` (14px)
    pub two_xl: Pixels,
    /// `--openui-radius-3xl` (16px)
    pub three_xl: Pixels,
    /// `--openui-radius-4xl` (20px)
    pub four_xl: Pixels,
    /// `--openui-radius-5xl` (24px)
    pub five_xl: Pixels,
    /// `--openui-radius-6xl` (28px)
    pub six_xl: Pixels,
    /// `--openui-radius-7xl` (32px)
    pub seven_xl: Pixels,
    /// `--openui-radius-8xl` (40px)
    pub eight_xl: Pixels,
    /// `--openui-radius-9xl` (48px)
    pub nine_xl: Pixels,
    /// `--openui-radius-full` (9999px)
    pub full: Pixels,
}

impl RadiusScale {
    fn tokens() -> Self {
        Self {
            none: px(0.0),      // --openui-radius-none: 0
            three_xs: px(1.0),  // --openui-radius-3xs: 1px
            two_xs: px(2.0),    // --openui-radius-2xs: 2px
            xs: px(4.0),        // --openui-radius-xs: 4px
            s: px(6.0),         // --openui-radius-s: 6px
            m: px(8.0),         // --openui-radius-m: 8px
            l: px(10.0),        // --openui-radius-l: 10px
            xl: px(12.0),       // --openui-radius-xl: 12px
            two_xl: px(14.0),   // --openui-radius-2xl: 14px
            three_xl: px(16.0), // --openui-radius-3xl: 16px
            four_xl: px(20.0),  // --openui-radius-4xl: 20px
            five_xl: px(24.0),  // --openui-radius-5xl: 24px
            six_xl: px(28.0),   // --openui-radius-6xl: 28px
            seven_xl: px(32.0), // --openui-radius-7xl: 32px
            eight_xl: px(40.0), // --openui-radius-8xl: 40px
            nine_xl: px(48.0),  // --openui-radius-9xl: 48px
            full: px(9999.0),   // --openui-radius-full: 9999px
        }
    }
}

// ---------------------------------------------------------------------------
// Typography
// ---------------------------------------------------------------------------

/// Unit of a composite style's CSS `letter-spacing` token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LetterSpacing {
    /// Relative to the font size, e.g. `-0.01em`.
    Em(f32),
    /// Logical pixels, e.g. `-0.1px`.
    Px(f32),
}

impl LetterSpacing {
    /// Numeric magnitude in the unit reported by this value.
    pub fn value(self) -> f32 {
        match self {
            Self::Em(value) | Self::Px(value) => value,
        }
    }

    /// Resolve the tracking to logical pixels for a font size.
    pub fn to_pixels(self, font_size: Pixels) -> Pixels {
        match self {
            Self::Em(value) => px(value * f32::from(font_size)),
            Self::Px(value) => px(value),
        }
    }
}

/// One of the 37 OpenUI composite text styles (`--openui-text-*`).
///
/// Used to look up tracking metadata and to build a [`TextStyle`] by preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextPreset {
    /// `--openui-text-body-xs`
    BodyXs,
    /// `--openui-text-body-xs-heavy`
    BodyXsHeavy,
    /// `--openui-text-body-sm`
    BodySm,
    /// `--openui-text-body-sm-heavy`
    BodySmHeavy,
    /// `--openui-text-body-default`
    BodyDefault,
    /// `--openui-text-body-default-heavy`
    BodyDefaultHeavy,
    /// `--openui-text-body-lg`
    BodyLg,
    /// `--openui-text-body-lg-heavy`
    BodyLgHeavy,
    /// `--openui-text-heading-xs`
    HeadingXs,
    /// `--openui-text-heading-sm`
    HeadingSm,
    /// `--openui-text-heading-md`
    HeadingMd,
    /// `--openui-text-heading-lg`
    HeadingLg,
    /// `--openui-text-heading-xl`
    HeadingXl,
    /// `--openui-text-label-xs`
    LabelXs,
    /// `--openui-text-label-xs-heavy`
    LabelXsHeavy,
    /// `--openui-text-label-sm`
    LabelSm,
    /// `--openui-text-label-sm-heavy`
    LabelSmHeavy,
    /// `--openui-text-label-default`
    LabelDefault,
    /// `--openui-text-label-default-heavy`
    LabelDefaultHeavy,
    /// `--openui-text-label-lg`
    LabelLg,
    /// `--openui-text-label-lg-heavy`
    LabelLgHeavy,
    /// `--openui-text-numbers-xs`
    NumbersXs,
    /// `--openui-text-numbers-xs-heavy`
    NumbersXsHeavy,
    /// `--openui-text-numbers-sm`
    NumbersSm,
    /// `--openui-text-numbers-sm-heavy`
    NumbersSmHeavy,
    /// `--openui-text-numbers-default`
    NumbersDefault,
    /// `--openui-text-numbers-default-heavy`
    NumbersDefaultHeavy,
    /// `--openui-text-numbers-lg`
    NumbersLg,
    /// `--openui-text-numbers-lg-heavy`
    NumbersLgHeavy,
    /// `--openui-text-numbers-heading-sm`
    NumbersHeadingSm,
    /// `--openui-text-numbers-heading-md`
    NumbersHeadingMd,
    /// `--openui-text-numbers-heading-lg`
    NumbersHeadingLg,
    /// `--openui-text-numbers-heading-xl`
    NumbersHeadingXl,
    /// `--openui-text-code-sm`
    CodeSm,
    /// `--openui-text-code-sm-heavy`
    CodeSmHeavy,
    /// `--openui-text-code-default`
    CodeDefault,
    /// `--openui-text-code-default-heavy`
    CodeDefaultHeavy,
}

impl TextPreset {
    /// All 37 presets in source order.
    pub const ALL: [Self; 37] = [
        Self::BodyXs,
        Self::BodyXsHeavy,
        Self::BodySm,
        Self::BodySmHeavy,
        Self::BodyDefault,
        Self::BodyDefaultHeavy,
        Self::BodyLg,
        Self::BodyLgHeavy,
        Self::HeadingXs,
        Self::HeadingSm,
        Self::HeadingMd,
        Self::HeadingLg,
        Self::HeadingXl,
        Self::LabelXs,
        Self::LabelXsHeavy,
        Self::LabelSm,
        Self::LabelSmHeavy,
        Self::LabelDefault,
        Self::LabelDefaultHeavy,
        Self::LabelLg,
        Self::LabelLgHeavy,
        Self::NumbersXs,
        Self::NumbersXsHeavy,
        Self::NumbersSm,
        Self::NumbersSmHeavy,
        Self::NumbersDefault,
        Self::NumbersDefaultHeavy,
        Self::NumbersLg,
        Self::NumbersLgHeavy,
        Self::NumbersHeadingSm,
        Self::NumbersHeadingMd,
        Self::NumbersHeadingLg,
        Self::NumbersHeadingXl,
        Self::CodeSm,
        Self::CodeSmHeavy,
        Self::CodeDefault,
        Self::CodeDefaultHeavy,
    ];

    /// The matching `--openui-text-*` SCSS variable name.
    pub fn scss_token(self) -> &'static str {
        match self {
            Self::BodyXs => "--openui-text-body-xs",
            Self::BodyXsHeavy => "--openui-text-body-xs-heavy",
            Self::BodySm => "--openui-text-body-sm",
            Self::BodySmHeavy => "--openui-text-body-sm-heavy",
            Self::BodyDefault => "--openui-text-body-default",
            Self::BodyDefaultHeavy => "--openui-text-body-default-heavy",
            Self::BodyLg => "--openui-text-body-lg",
            Self::BodyLgHeavy => "--openui-text-body-lg-heavy",
            Self::HeadingXs => "--openui-text-heading-xs",
            Self::HeadingSm => "--openui-text-heading-sm",
            Self::HeadingMd => "--openui-text-heading-md",
            Self::HeadingLg => "--openui-text-heading-lg",
            Self::HeadingXl => "--openui-text-heading-xl",
            Self::LabelXs => "--openui-text-label-xs",
            Self::LabelXsHeavy => "--openui-text-label-xs-heavy",
            Self::LabelSm => "--openui-text-label-sm",
            Self::LabelSmHeavy => "--openui-text-label-sm-heavy",
            Self::LabelDefault => "--openui-text-label-default",
            Self::LabelDefaultHeavy => "--openui-text-label-default-heavy",
            Self::LabelLg => "--openui-text-label-lg",
            Self::LabelLgHeavy => "--openui-text-label-lg-heavy",
            Self::NumbersXs => "--openui-text-numbers-xs",
            Self::NumbersXsHeavy => "--openui-text-numbers-xs-heavy",
            Self::NumbersSm => "--openui-text-numbers-sm",
            Self::NumbersSmHeavy => "--openui-text-numbers-sm-heavy",
            Self::NumbersDefault => "--openui-text-numbers-default",
            Self::NumbersDefaultHeavy => "--openui-text-numbers-default-heavy",
            Self::NumbersLg => "--openui-text-numbers-lg",
            Self::NumbersLgHeavy => "--openui-text-numbers-lg-heavy",
            Self::NumbersHeadingSm => "--openui-text-numbers-heading-sm",
            Self::NumbersHeadingMd => "--openui-text-numbers-heading-md",
            Self::NumbersHeadingLg => "--openui-text-numbers-heading-lg",
            Self::NumbersHeadingXl => "--openui-text-numbers-heading-xl",
            Self::CodeSm => "--openui-text-code-sm",
            Self::CodeSmHeavy => "--openui-text-code-sm-heavy",
            Self::CodeDefault => "--openui-text-code-default",
            Self::CodeDefaultHeavy => "--openui-text-code-default-heavy",
        }
    }
}

/// Font families, sizes, weights, line heights and composite text presets.
///
/// `gpui 0.2.2`'s [`TextStyle`] has no letter-spacing field, so the tracking
/// tokens are stored for parity/tests only. Components render with default
/// tracking (≤1% width difference).
#[derive(Clone, Debug, PartialEq)]
pub struct TypographyScale {
    /// `--openui-font-body` (`"Inter", sans-serif`)
    pub font_body: SharedString,
    /// `--openui-font-code` (`"SFMono-Regular", Menlo, monospace`)
    pub font_code: SharedString,
    /// `--openui-font-heading` (`"Inter", sans-serif`)
    pub font_heading: SharedString,
    /// `--openui-font-label` (`"Inter", sans-serif`)
    pub font_label: SharedString,
    /// `--openui-font-numbers` (`"Inter", sans-serif`)
    pub font_numbers: SharedString,
    /// `--openui-font-size-2xs` (10px)
    pub size_two_xs: Pixels,
    /// `--openui-font-size-xs` (12px)
    pub size_xs: Pixels,
    /// `--openui-font-size-sm` (14px)
    pub size_sm: Pixels,
    /// `--openui-font-size-md` (16px)
    pub size_md: Pixels,
    /// `--openui-font-size-lg` (18px)
    pub size_lg: Pixels,
    /// `--openui-font-size-xl` (20px)
    pub size_xl: Pixels,
    /// `--openui-font-size-2xl` (24px)
    pub size_two_xl: Pixels,
    /// `--openui-font-size-3xl` (28px)
    pub size_three_xl: Pixels,
    /// `--openui-font-size-4xl` (32px)
    pub size_four_xl: Pixels,
    /// `--openui-font-size-5xl` (36px)
    pub size_five_xl: Pixels,
    /// `--openui-font-weight-regular` (400)
    pub weight_regular: FontWeight,
    /// `--openui-font-weight-medium` (560)
    pub weight_medium: FontWeight,
    /// `--openui-font-weight-bold` (600)
    pub weight_bold: FontWeight,
    /// `--openui-font-weight-heavy` (700)
    pub weight_heavy: FontWeight,
    /// `--openui-font-variation-regular` (`"wght" 440` light, `420` dark)
    pub variation_regular: f32,
    /// `--openui-font-variation-medium` (`"wght" 560`)
    pub variation_medium: f32,
    /// `--openui-line-height-body` (1.5)
    pub line_height_body: f32,
    /// `--openui-line-height-heading` (1.25)
    pub line_height_heading: f32,
    /// `--openui-line-height-heading-large` (1.1)
    pub line_height_heading_large: f32,
    /// `--openui-line-height-label` (1.25)
    pub line_height_label: f32,
    /// `--openui-line-height-code` (1.5)
    pub line_height_code: f32,
    /// `--openui-letter-spacing-normal` (-0.01em)
    pub letter_spacing_normal: f32,
    /// `--openui-letter-spacing-tight` (-0.1px)
    pub letter_spacing_tight: f32,
    /// `--openui-letter-spacing-tighter` (-0.2px)
    pub letter_spacing_tighter: f32,
}

impl TypographyScale {
    fn new(variation_regular: f32) -> Self {
        Self {
            font_body: "Inter".into(),          // --openui-font-body
            font_code: "SFMono-Regular".into(), // --openui-font-code
            font_heading: "Inter".into(),       // --openui-font-heading
            font_label: "Inter".into(),         // --openui-font-label
            font_numbers: "Inter".into(),       // --openui-font-numbers
            size_two_xs: px(10.0),              // --openui-font-size-2xs
            size_xs: px(12.0),                  // --openui-font-size-xs
            size_sm: px(14.0),                  // --openui-font-size-sm
            size_md: px(16.0),                  // --openui-font-size-md
            size_lg: px(18.0),                  // --openui-font-size-lg
            size_xl: px(20.0),                  // --openui-font-size-xl
            size_two_xl: px(24.0),              // --openui-font-size-2xl
            size_three_xl: px(28.0),            // --openui-font-size-3xl
            size_four_xl: px(32.0),             // --openui-font-size-4xl
            size_five_xl: px(36.0),             // --openui-font-size-5xl
            weight_regular: FontWeight(400.0),  // --openui-font-weight-regular
            weight_medium: FontWeight(560.0),   // --openui-font-weight-medium
            weight_bold: FontWeight(600.0),     // --openui-font-weight-bold
            weight_heavy: FontWeight(700.0),    // --openui-font-weight-heavy
            variation_regular,                  // --openui-font-variation-regular
            variation_medium: 560.0,            // --openui-font-variation-medium
            line_height_body: 1.5,              // --openui-line-height-body
            line_height_heading: 1.25,          // --openui-line-height-heading
            line_height_heading_large: 1.1,     // --openui-line-height-heading-large
            line_height_label: 1.25,            // --openui-line-height-label
            line_height_code: 1.5,              // --openui-line-height-code
            letter_spacing_normal: -0.01,       // --openui-letter-spacing-normal (em)
            letter_spacing_tight: -0.1,         // --openui-letter-spacing-tight (px)
            letter_spacing_tighter: -0.2,       // --openui-letter-spacing-tighter (px)
        }
    }

    /// Weight used by regular composite styles.
    ///
    /// Uses `weight_regular` (400) rather than `variation_regular` (440/420)
    /// because macOS CoreText snaps intermediate weights above 400 to Medium
    /// on fallback sans-serif fonts when variable Inter is not installed.
    pub fn regular_weight(&self) -> FontWeight {
        self.weight_regular
    }

    /// Weight used by heavy composite styles.
    pub fn heavy_weight(&self) -> FontWeight {
        FontWeight(self.variation_medium)
    }

    /// Tracking token for a composite style.
    ///
    /// Metadata only: GPUI 0.2.2's [`TextStyle`] has no letter-spacing field, so
    /// components render with default tracking. Code styles use `0`.
    pub fn letter_spacing(&self, preset: TextPreset) -> LetterSpacing {
        match preset {
            TextPreset::HeadingLg | TextPreset::HeadingXl => {
                LetterSpacing::Px(self.letter_spacing_tight)
            }
            TextPreset::CodeSm
            | TextPreset::CodeSmHeavy
            | TextPreset::CodeDefault
            | TextPreset::CodeDefaultHeavy => LetterSpacing::Px(0.0),
            _ => LetterSpacing::Em(self.letter_spacing_normal),
        }
    }

    /// Build the [`TextStyle`] for any of the 37 composite presets.
    pub fn text_style_for(&self, preset: TextPreset) -> TextStyle {
        match preset {
            TextPreset::BodyXs => self.body_xs(),
            TextPreset::BodyXsHeavy => self.body_xs_heavy(),
            TextPreset::BodySm => self.body_sm(),
            TextPreset::BodySmHeavy => self.body_sm_heavy(),
            TextPreset::BodyDefault => self.body_default(),
            TextPreset::BodyDefaultHeavy => self.body_default_heavy(),
            TextPreset::BodyLg => self.body_lg(),
            TextPreset::BodyLgHeavy => self.body_lg_heavy(),
            TextPreset::HeadingXs => self.heading_xs(),
            TextPreset::HeadingSm => self.heading_sm(),
            TextPreset::HeadingMd => self.heading_md(),
            TextPreset::HeadingLg => self.heading_lg(),
            TextPreset::HeadingXl => self.heading_xl(),
            TextPreset::LabelXs => self.label_xs(),
            TextPreset::LabelXsHeavy => self.label_xs_heavy(),
            TextPreset::LabelSm => self.label_sm(),
            TextPreset::LabelSmHeavy => self.label_sm_heavy(),
            TextPreset::LabelDefault => self.label_default(),
            TextPreset::LabelDefaultHeavy => self.label_default_heavy(),
            TextPreset::LabelLg => self.label_lg(),
            TextPreset::LabelLgHeavy => self.label_lg_heavy(),
            TextPreset::NumbersXs => self.numbers_xs(),
            TextPreset::NumbersXsHeavy => self.numbers_xs_heavy(),
            TextPreset::NumbersSm => self.numbers_sm(),
            TextPreset::NumbersSmHeavy => self.numbers_sm_heavy(),
            TextPreset::NumbersDefault => self.numbers_default(),
            TextPreset::NumbersDefaultHeavy => self.numbers_default_heavy(),
            TextPreset::NumbersLg => self.numbers_lg(),
            TextPreset::NumbersLgHeavy => self.numbers_lg_heavy(),
            TextPreset::NumbersHeadingSm => self.numbers_heading_sm(),
            TextPreset::NumbersHeadingMd => self.numbers_heading_md(),
            TextPreset::NumbersHeadingLg => self.numbers_heading_lg(),
            TextPreset::NumbersHeadingXl => self.numbers_heading_xl(),
            TextPreset::CodeSm => self.code_sm(),
            TextPreset::CodeSmHeavy => self.code_sm_heavy(),
            TextPreset::CodeDefault => self.code_default(),
            TextPreset::CodeDefaultHeavy => self.code_default_heavy(),
        }
    }

    fn sans_style(
        &self,
        family: &SharedString,
        size: Pixels,
        weight: FontWeight,
        line_height: f32,
    ) -> TextStyle {
        TextStyle {
            font_family: family.clone(),
            font_fallbacks: Some(FontFallbacks::from_fonts(vec!["sans-serif".into()])),
            font_size: size.into(),
            line_height: relative(line_height),
            font_weight: weight,
            ..Default::default()
        }
    }

    fn code_style(&self, size: Pixels, weight: FontWeight) -> TextStyle {
        TextStyle {
            font_family: self.font_code.clone(),
            font_fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Menlo".into(),
                "monospace".into(),
            ])),
            font_size: size.into(),
            line_height: relative(self.line_height_code),
            font_weight: weight,
            ..Default::default()
        }
    }

    // -- body ---------------------------------------------------------------

    /// `--openui-text-body-xs`: 400 12px/1.5 Inter (wght 440/420).
    pub fn body_xs(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_xs,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-xs-heavy`: 560 12px/1.5 Inter.
    pub fn body_xs_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_xs,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-sm`: 400 14px/1.5 Inter (wght 440/420).
    pub fn body_sm(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_sm,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-sm-heavy`: 560 14px/1.5 Inter.
    pub fn body_sm_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_sm,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-default`: 400 16px/1.5 Inter (wght 440/420).
    pub fn body_default(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_md,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-default-heavy`: 560 16px/1.5 Inter.
    pub fn body_default_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_md,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-lg`: 400 18px/1.5 Inter (wght 440/420).
    pub fn body_lg(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_lg,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-body-lg-heavy`: 560 18px/1.5 Inter.
    pub fn body_lg_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_body,
            self.size_lg,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    // -- headings -----------------------------------------------------------

    /// `--openui-text-heading-xs`: 600 16px/1.25 Inter.
    pub fn heading_xs(&self) -> TextStyle {
        self.sans_style(
            &self.font_heading,
            self.size_md,
            self.weight_bold,
            self.line_height_heading,
        )
    }

    /// `--openui-text-heading-sm`: 600 18px/1.25 Inter.
    pub fn heading_sm(&self) -> TextStyle {
        self.sans_style(
            &self.font_heading,
            self.size_lg,
            self.weight_bold,
            self.line_height_heading,
        )
    }

    /// `--openui-text-heading-md`: 600 24px/1.1 Inter.
    pub fn heading_md(&self) -> TextStyle {
        self.sans_style(
            &self.font_heading,
            self.size_two_xl,
            self.weight_bold,
            self.line_height_heading_large,
        )
    }

    /// `--openui-text-heading-lg`: 600 28px/1.1 Inter.
    pub fn heading_lg(&self) -> TextStyle {
        self.sans_style(
            &self.font_heading,
            self.size_three_xl,
            self.weight_bold,
            self.line_height_heading_large,
        )
    }

    /// `--openui-text-heading-xl`: 700 32px/1.1 Inter.
    pub fn heading_xl(&self) -> TextStyle {
        self.sans_style(
            &self.font_heading,
            self.size_four_xl,
            self.weight_heavy,
            self.line_height_heading_large,
        )
    }

    // -- labels -------------------------------------------------------------

    /// `--openui-text-label-xs`: 400 12px/1.25 Inter (wght 440/420).
    pub fn label_xs(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_xs,
            self.regular_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-xs-heavy`: 560 12px/1.25 Inter.
    pub fn label_xs_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_xs,
            self.heavy_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-sm`: 400 14px/1.25 Inter (wght 440/420).
    pub fn label_sm(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_sm,
            self.regular_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-sm-heavy`: 560 14px/1.25 Inter.
    pub fn label_sm_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_sm,
            self.heavy_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-default`: 400 16px/1.25 Inter (wght 440/420).
    pub fn label_default(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_md,
            self.regular_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-default-heavy`: 560 16px/1.25 Inter.
    pub fn label_default_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_md,
            self.heavy_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-lg`: 400 18px/1.25 Inter (wght 440/420).
    pub fn label_lg(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_lg,
            self.regular_weight(),
            self.line_height_label,
        )
    }

    /// `--openui-text-label-lg-heavy`: 560 18px/1.25 Inter.
    pub fn label_lg_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_label,
            self.size_lg,
            self.heavy_weight(),
            self.line_height_label,
        )
    }

    // -- numbers ------------------------------------------------------------

    /// `--openui-text-numbers-xs`: 400 12px/1.5 Inter (wght 440/420).
    pub fn numbers_xs(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_xs,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-xs-heavy`: 560 12px/1.5 Inter.
    pub fn numbers_xs_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_xs,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-sm`: 400 14px/1.5 Inter (wght 440/420).
    pub fn numbers_sm(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_sm,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-sm-heavy`: 560 14px/1.5 Inter.
    pub fn numbers_sm_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_sm,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-default`: 400 16px/1.5 Inter (wght 440/420).
    pub fn numbers_default(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_md,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-default-heavy`: 560 16px/1.5 Inter.
    pub fn numbers_default_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_md,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-lg`: 400 18px/1.5 Inter (wght 440/420).
    pub fn numbers_lg(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_lg,
            self.regular_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-lg-heavy`: 560 18px/1.5 Inter.
    pub fn numbers_lg_heavy(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_lg,
            self.heavy_weight(),
            self.line_height_body,
        )
    }

    /// `--openui-text-numbers-heading-sm`: 600 18px/1.25 Inter.
    pub fn numbers_heading_sm(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_lg,
            self.weight_bold,
            self.line_height_heading,
        )
    }

    /// `--openui-text-numbers-heading-md`: 600 24px/1.1 Inter.
    pub fn numbers_heading_md(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_two_xl,
            self.weight_bold,
            self.line_height_heading_large,
        )
    }

    /// `--openui-text-numbers-heading-lg`: 600 28px/1.1 Inter.
    pub fn numbers_heading_lg(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_three_xl,
            self.weight_bold,
            self.line_height_heading_large,
        )
    }

    /// `--openui-text-numbers-heading-xl`: 600 32px/1.1 Inter.
    pub fn numbers_heading_xl(&self) -> TextStyle {
        self.sans_style(
            &self.font_numbers,
            self.size_four_xl,
            self.weight_bold,
            self.line_height_heading_large,
        )
    }

    // -- code ---------------------------------------------------------------

    /// `--openui-text-code-sm`: 400 12px/1.5 SFMono-Regular.
    pub fn code_sm(&self) -> TextStyle {
        self.code_style(self.size_xs, self.weight_regular)
    }

    /// `--openui-text-code-sm-heavy`: 700 12px/1.5 SFMono-Regular.
    pub fn code_sm_heavy(&self) -> TextStyle {
        self.code_style(self.size_xs, self.weight_heavy)
    }

    /// `--openui-text-code-default`: 400 14px/1.5 SFMono-Regular.
    pub fn code_default(&self) -> TextStyle {
        self.code_style(self.size_sm, self.weight_regular)
    }

    /// `--openui-text-code-default-heavy`: 700 14px/1.5 SFMono-Regular.
    pub fn code_default_heavy(&self) -> TextStyle {
        self.code_style(self.size_sm, self.weight_heavy)
    }
}

// ---------------------------------------------------------------------------
// Shadows
// ---------------------------------------------------------------------------

/// Multi-layer shadow presets in CSS order (`x y blur spread colour`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShadowScale {
    /// `--openui-shadow-0` (empty)
    pub none: Vec<BoxShadow>,
    /// `--openui-shadow-s`
    pub s: Vec<BoxShadow>,
    /// `--openui-shadow-m`
    pub m: Vec<BoxShadow>,
    /// `--openui-shadow-l`
    pub l: Vec<BoxShadow>,
    /// `--openui-shadow-xl`
    pub xl: Vec<BoxShadow>,
    /// `--openui-shadow-2xl`
    pub two_xl: Vec<BoxShadow>,
    /// `--openui-shadow-3xl`
    pub three_xl: Vec<BoxShadow>,
}

impl ShadowScale {
    fn light() -> Self {
        Self {
            none: Vec::new(), // --openui-shadow-0: none
            // --openui-shadow-s: 0 1px 3px -2px /.02, 0 2px 5px -2px /.04
            s: shadow_layers(&[(0.0, 1.0, 3.0, -2.0, 0.02), (0.0, 2.0, 5.0, -2.0, 0.04)]),
            // --openui-shadow-m: 0 4px 6px -2px /.025, 0 2px 2px -2px /.05
            m: shadow_layers(&[(0.0, 4.0, 6.0, -2.0, 0.025), (0.0, 2.0, 2.0, -2.0, 0.05)]),
            // --openui-shadow-l: 0 4px 4px -2px /.05, 0 4px 8px -2px /.04
            l: shadow_layers(&[(0.0, 4.0, 4.0, -2.0, 0.05), (0.0, 4.0, 8.0, -2.0, 0.04)]),
            // --openui-shadow-xl: 0 8px 16px -4px /.08, 0 16px 32px -6px /.12
            xl: shadow_layers(&[(0.0, 8.0, 16.0, -4.0, 0.08), (0.0, 16.0, 32.0, -6.0, 0.12)]),
            // --openui-shadow-2xl: 0 12px 24px -6px /.12, 0 24px 48px -8px /.16
            two_xl: shadow_layers(&[(0.0, 12.0, 24.0, -6.0, 0.12), (0.0, 24.0, 48.0, -8.0, 0.16)]),
            // --openui-shadow-3xl: 0 16px 32px -8px /.16, 0 32px 64px -12px /.22
            three_xl: shadow_layers(&[
                (0.0, 16.0, 32.0, -8.0, 0.16),
                (0.0, 32.0, 64.0, -12.0, 0.22),
            ]),
        }
    }

    fn dark() -> Self {
        Self {
            none: Vec::new(), // --openui-shadow-0: none
            // --openui-shadow-s: 0 1px 3px -2px /.06, 0 2px 5px -2px /.10
            s: shadow_layers(&[(0.0, 1.0, 3.0, -2.0, 0.06), (0.0, 2.0, 5.0, -2.0, 0.10)]),
            // --openui-shadow-m: 0 4px 6px -2px /.08, 0 2px 2px -2px /.12
            m: shadow_layers(&[(0.0, 4.0, 6.0, -2.0, 0.08), (0.0, 2.0, 2.0, -2.0, 0.12)]),
            // --openui-shadow-l: 0 4px 4px -2px /.12, 0 4px 8px -2px /.10
            l: shadow_layers(&[(0.0, 4.0, 4.0, -2.0, 0.12), (0.0, 4.0, 8.0, -2.0, 0.10)]),
            // --openui-shadow-xl: 0 8px 16px -4px /.16, 0 16px 32px -6px /.20
            xl: shadow_layers(&[(0.0, 8.0, 16.0, -4.0, 0.16), (0.0, 16.0, 32.0, -6.0, 0.20)]),
            // --openui-shadow-2xl: 0 12px 24px -6px /.20, 0 24px 48px -8px /.24
            two_xl: shadow_layers(&[(0.0, 12.0, 24.0, -6.0, 0.20), (0.0, 24.0, 48.0, -8.0, 0.24)]),
            // --openui-shadow-3xl: 0 16px 32px -8px /.24, 0 32px 64px -12px /.28
            three_xl: shadow_layers(&[
                (0.0, 16.0, 32.0, -8.0, 0.24),
                (0.0, 32.0, 64.0, -12.0, 0.28),
            ]),
        }
    }
}

fn shadow_layers(specs: &[(f32, f32, f32, f32, f32)]) -> Vec<BoxShadow> {
    specs
        .iter()
        .map(|&(x, y, blur, spread, alpha)| BoxShadow {
            color: hsla(0.0, 0.0, 0.0, alpha),
            offset: point(px(x), px(y)),
            blur_radius: px(blur),
            spread_radius: px(spread),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Charts
// ---------------------------------------------------------------------------

/// Chart series roles in stable presentation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeriesHue {
    /// Cobalt (primary accent family).
    Cobalt,
    /// Amber/warm yellow.
    Amber,
    /// Cyan.
    Cyan,
    /// Pink.
    Pink,
    /// Emerald.
    Emerald,
    /// Purple.
    Purple,
    /// Orange.
    Orange,
    /// Neutral grey ("Other").
    Neutral,
}

/// Eight-colour chart series palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartPalette {
    /// Series 1: cobalt.
    pub cobalt: Hsla,
    /// Series 2: amber.
    pub amber: Hsla,
    /// Series 3: cyan.
    pub cyan: Hsla,
    /// Series 4: pink.
    pub pink: Hsla,
    /// Series 5: emerald.
    pub emerald: Hsla,
    /// Series 6: purple.
    pub purple: Hsla,
    /// Series 7: orange.
    pub orange: Hsla,
    /// Series 8: neutral.
    pub neutral: Hsla,
}

impl ChartPalette {
    fn light() -> Self {
        Self {
            // Cobalt: oklch(0.546 0.215 262.881)  #2563EB
            cobalt: oklch(0.546, 0.215, 262.881),
            // Amber: oklch(0.62 0.15 75)  #B97600
            amber: oklch(0.62, 0.15, 75.0),
            // Cyan: oklch(0.58 0.11 215.221)  #008AA3
            cyan: oklch(0.58, 0.11, 215.221),
            // Pink: oklch(0.592 0.218 0.584)  #DB2777
            pink: oklch(0.592, 0.218, 0.584),
            // Emerald: oklch(0.596 0.145 149.214)  #2D964C
            emerald: oklch(0.596, 0.145, 149.214),
            // Purple: oklch(0.627 0.233 303.9)  #A855F7
            purple: oklch(0.627, 0.233, 303.9),
            // Orange: oklch(0.64 0.18 41.116)  #E25C21
            orange: oklch(0.64, 0.18, 41.116),
            // Neutral: oklch(0.45 0 0)  #555555
            neutral: oklch(0.45, 0.0, 0.0),
        }
    }

    fn dark() -> Self {
        Self {
            // Cobalt: oklch(0.68 0.17 262.881)  #5E94FF
            cobalt: oklch(0.68, 0.17, 262.881),
            // Amber: oklch(0.83 0.15 86.047)  #F2BF3F
            amber: oklch(0.83, 0.15, 86.047),
            // Cyan: oklch(0.78 0.12 215.221)  #44CAE7
            cyan: oklch(0.78, 0.12, 215.221),
            // Pink: oklch(0.72 0.18 0.584)  #FB6C9F
            pink: oklch(0.72, 0.18, 0.584),
            // Emerald: oklch(0.76 0.15 149.214)  #63CB7B
            emerald: oklch(0.76, 0.15, 149.214),
            // Purple: oklch(0.73 0.18 303.9)  #C187FF
            purple: oklch(0.73, 0.18, 303.9),
            // Orange: oklch(0.72 0.17 41.116)  #FA7A48
            orange: oklch(0.72, 0.17, 41.116),
            // Neutral: oklch(0.72 0 0)  #A4A4A4
            neutral: oklch(0.72, 0.0, 0.0),
        }
    }

    /// Stable presentation order, index `0..8`.
    ///
    /// Cobalt → Amber → Cyan → Pink → Emerald → Purple → Orange → Neutral.
    pub fn series(&self) -> [Hsla; 8] {
        [
            self.cobalt,
            self.amber,
            self.cyan,
            self.pink,
            self.emerald,
            self.purple,
            self.orange,
            self.neutral,
        ]
    }

    /// Colour for series `index`, wrapping every eight series.
    pub fn series_for(&self, index: usize) -> Hsla {
        self.series()[index % 8]
    }

    /// Colour for a semantic series role.
    pub fn color_for(&self, hue: SeriesHue) -> Hsla {
        match hue {
            SeriesHue::Cobalt => self.cobalt,
            SeriesHue::Amber => self.amber,
            SeriesHue::Cyan => self.cyan,
            SeriesHue::Pink => self.pink,
            SeriesHue::Emerald => self.emerald,
            SeriesHue::Purple => self.purple,
            SeriesHue::Orange => self.orange,
            SeriesHue::Neutral => self.neutral,
        }
    }
}
