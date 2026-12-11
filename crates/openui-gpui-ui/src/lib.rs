#![forbid(unsafe_code)]
//! OpenUI-styled GPUI component library.
//!
//! Implements the OpenUI visual language (OKLCH tokens, spacing, radii,
//! typography, shadows) and the standard component catalog in four tiers,
//! including native `gpui::canvas` charts.

pub mod color;
pub mod components;
pub(crate) mod icons_catalog;
pub mod library;
pub mod primitives;
pub mod props;
pub mod theme;

pub use color::{composite_over, max_chroma_in_srgb, oklch, oklch_alpha, with_alpha};
pub use library::{chat_library, chat_prompt_options, default_library, default_prompt};
pub use primitives::{MotionReveal, PopupPositioner, PopupSide, shimmer_text};
pub use theme::{
    ActiveTheme, BorderColors, ChartPalette, ChatColors, InteractiveColors, LetterSpacing,
    OpenUiTheme, RadiusScale, SeriesHue, ShadowScale, SpacingScale, SurfaceColors, TextColors,
    TextPreset, ThemeMode, TypographyScale, init, set_mode,
};
