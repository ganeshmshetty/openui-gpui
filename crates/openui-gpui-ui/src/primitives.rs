//! Reusable low-level GPUI 0.2.2 primitives inspired by `gpui-kit`.
//!
//! - [`PopupPositioner`]: viewport-aware anchored popup that flips `Bottom` ↔
//!   `Top`, clamps into window margins, and optionally blocks mouse hits
//!   behind the surface.
//! - [`MotionReveal`]: measured, height-clipped vertical reveal driven by a
//!   normalized `0.0..=1.0` progress value.
//! - [`ShimmerText`]: glyph-level animated highlight band with automatic
//!   light/dark contrast adaptation and reduced-motion support.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, AvailableSpace, Bounds, ContentMask, Display,
    Element, ElementId, GlobalElementId, HitboxBehavior, Hsla, InspectorElementId, IntoElement,
    LayoutId, ParentElement, Pixels, Point, Position, ShapedLine, SharedString, Size, Style,
    TextRun, Window, div, point, px, relative, size,
};

use crate::theme::ActiveTheme;

// ---------------------------------------------------------------------------
// PopupPositioner
// ---------------------------------------------------------------------------

/// Preferred vertical side for an anchored popup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopupSide {
    /// Open below the trigger, flipping above when room runs out.
    #[default]
    Bottom,
    /// Open above the trigger, flipping below when room runs out.
    Top,
}

/// Resolves popup bounds relative to `trigger_bounds` inside `viewport_size`.
///
/// Picks `preferred` when it fits, otherwise the opposite side, otherwise
/// whichever side has more vertical room, then clamps horizontally and
/// vertically within `margin`.
pub fn resolve_popup_bounds(
    trigger_bounds: Bounds<Pixels>,
    popup_size: Size<Pixels>,
    viewport_size: Size<Pixels>,
    preferred: PopupSide,
    offset: Pixels,
    margin: Pixels,
) -> (Bounds<Pixels>, PopupSide) {
    let bottom_limit = (viewport_size.height - margin).max(margin);
    let right_limit = (viewport_size.width - margin).max(margin);
    let available_above = (trigger_bounds.top() - margin - offset).max(px(0.0));
    let available_below = (bottom_limit - trigger_bounds.bottom() - offset).max(px(0.0));

    let side = match preferred {
        PopupSide::Bottom if popup_size.height <= available_below => PopupSide::Bottom,
        PopupSide::Bottom if popup_size.height <= available_above => PopupSide::Top,
        PopupSide::Bottom if available_below >= available_above => PopupSide::Bottom,
        PopupSide::Bottom => PopupSide::Top,
        PopupSide::Top if popup_size.height <= available_above => PopupSide::Top,
        PopupSide::Top if popup_size.height <= available_below => PopupSide::Bottom,
        PopupSide::Top if available_above >= available_below => PopupSide::Top,
        PopupSide::Top => PopupSide::Bottom,
    };

    let mut origin = match side {
        PopupSide::Bottom => point(trigger_bounds.left(), trigger_bounds.bottom() + offset),
        PopupSide::Top => point(
            trigger_bounds.left(),
            trigger_bounds.top() - popup_size.height - offset,
        ),
    };

    if origin.x + popup_size.width > right_limit {
        origin.x -= (origin.x + popup_size.width) - right_limit;
    }
    if origin.x < margin {
        origin.x = margin;
    }
    if origin.y + popup_size.height > bottom_limit {
        origin.y -= (origin.y + popup_size.height) - bottom_limit;
    }
    if origin.y < margin {
        origin.y = margin;
    }

    (Bounds::new(origin, popup_size), side)
}

/// Anchored popup container that flips and clamps within the window viewport.
pub struct PopupPositioner {
    trigger_bounds: Bounds<Pixels>,
    preferred: PopupSide,
    offset: Pixels,
    margin: Pixels,
    match_trigger_width: bool,
    occlude: bool,
    children: Vec<AnyElement>,
}

#[doc(hidden)]
pub struct PopupPositionerLayout {
    child_layout_ids: Vec<LayoutId>,
}

impl PopupPositioner {
    /// Creates a positioner anchored to `trigger_bounds` in window coordinates.
    pub fn new(trigger_bounds: Bounds<Pixels>) -> Self {
        Self {
            trigger_bounds,
            preferred: PopupSide::Bottom,
            offset: px(4.0),
            margin: px(8.0),
            match_trigger_width: false,
            occlude: false,
            children: Vec::new(),
        }
    }

    /// Sets the preferred vertical side (`Bottom` by default).
    pub fn preferred(mut self, side: PopupSide) -> Self {
        self.preferred = side;
        self
    }

    /// Sets the gap between the trigger and the popup.
    pub fn offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    /// Sets the minimum margin kept from window edges.
    pub fn margin(mut self, margin: Pixels) -> Self {
        self.margin = margin;
        self
    }

    /// Constrains the popup width to match the trigger's measured width.
    pub fn match_trigger_width(mut self) -> Self {
        self.match_trigger_width = true;
        self
    }

    /// Inserts a `BlockMouse` hitbox behind the popup so clicks do not leak
    /// into controls underneath it.
    pub fn occlude(mut self) -> Self {
        self.occlude = true;
        self
    }
}

impl ParentElement for PopupPositioner {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl IntoElement for PopupPositioner {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PopupPositioner {
    type RequestLayoutState = PopupPositionerLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_layout_ids = self
            .children
            .iter_mut()
            .map(|child| child.request_layout(window, cx))
            .collect::<Vec<_>>();
        let mut style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            ..Style::default()
        };
        if self.match_trigger_width && self.trigger_bounds.size.width > px(0.0) {
            style.size.width = self.trigger_bounds.size.width.into();
        }
        let layout_id = window.request_layout(style, child_layout_ids.iter().copied(), cx);
        (layout_id, PopupPositionerLayout { child_layout_ids })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if request_layout.child_layout_ids.is_empty() {
            return;
        }
        let mut child_min = point(Pixels::MAX, Pixels::MAX);
        let mut child_max = Point::default();
        for child_layout_id in &request_layout.child_layout_ids {
            let child_bounds = window.layout_bounds(*child_layout_id);
            child_min = child_min.min(&child_bounds.origin);
            child_max = child_max.max(&child_bounds.bottom_right());
        }
        let popup_size: Size<Pixels> = (child_max - child_min).into();
        let viewport = window.viewport_size();
        let (resolved, _side) = resolve_popup_bounds(
            self.trigger_bounds,
            popup_size,
            viewport,
            self.preferred,
            self.offset,
            self.margin,
        );
        if self.occlude {
            window.insert_hitbox(resolved, HitboxBehavior::BlockMouse);
        }
        let delta = resolved.origin - bounds.origin;
        let offset = point(delta.x.round(), delta.y.round());
        window.with_element_offset(offset, |window| {
            for child in &mut self.children {
                child.prepaint(window, cx);
            }
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}

// ---------------------------------------------------------------------------
// MotionReveal
// ---------------------------------------------------------------------------

/// Measured, height-clipped vertical reveal driven by normalized `progress`.
pub struct MotionReveal {
    id: ElementId,
    progress: f32,
    child: AnyElement,
}

#[derive(Clone, Copy, Default)]
struct RevealState {
    height: Option<Pixels>,
}

impl MotionReveal {
    /// Wraps `child` so its visible height scales with `progress` (`0.0..=1.0`).
    pub fn new(id: impl Into<ElementId>, progress: f32, child: AnyElement) -> Self {
        Self {
            id: id.into(),
            progress: progress.clamp(0.0, 1.0),
            child,
        }
    }

    /// Updates the normalized vertical reveal progress (`0.0..=1.0`).
    pub fn set_progress(&mut self, progress: f32) {
        self.progress = progress.clamp(0.0, 1.0);
    }
}

impl IntoElement for MotionReveal {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for MotionReveal {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let height = window.with_element_state(
            global_id.expect("MotionReveal requires an ElementId"),
            |state: Option<RevealState>, _| {
                let state = state.unwrap_or_default();
                (state.height, state)
            },
        );
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        match height {
            None if self.progress > 0.0 => {}
            None => style.size.height = px(0.0).into(),
            Some(height) => style.size.height = (height * self.progress).into(),
        }
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let measured = self.child.layout_as_root(
            size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            ),
            window,
            cx,
        );
        let changed = window.with_element_state(
            global_id.expect("MotionReveal requires an ElementId"),
            |state: Option<RevealState>, _| {
                let mut state = state.unwrap_or_default();
                let changed = state.height != Some(measured.height);
                state.height = Some(measured.height);
                (changed, state)
            },
        );
        if changed {
            window.request_animation_frame();
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint_at(bounds.origin, window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx);
        });
    }
}

// ---------------------------------------------------------------------------
// ShimmerText
// ---------------------------------------------------------------------------

const SHIMMER_LAYER_COUNT: usize = 12;
const DEFAULT_SHIMMER_SPREAD: f32 = 0.22;
const MIN_HIGHLIGHT_LIGHTNESS_GAP: f32 = 0.1;

/// Computes the highlight band bounds for layer `layer` at `phase` (`0.0..=1.0`).
pub fn shimmer_band_bounds(
    bounds: Bounds<Pixels>,
    phase: f32,
    spread: f32,
    layer: usize,
) -> Option<Bounds<Pixels>> {
    let width = f32::from(bounds.size.width);
    if width <= 0.0 || bounds.size.height <= px(0.0) || layer >= SHIMMER_LAYER_COUNT {
        return None;
    }
    let spread = spread.clamp(0.05, 1.0);
    let half_width = width * spread;
    let padding = spread + 0.05;
    let center = phase.mul_add(1.0 + padding * 2.0, -padding) * width;
    let radius = half_width * (1.0 - layer as f32 / SHIMMER_LAYER_COUNT as f32);
    let left = (center - radius).max(0.0);
    let right = (center + radius).min(width);
    (right > left).then(|| {
        Bounds::new(
            point(bounds.origin.x + px(left), bounds.origin.y),
            size(px(right - left), bounds.size.height),
        )
    })
}

/// Picks a highlight color with sufficient lightness separation in both light
/// and dark themes, pre-scaled for 12-layer additive blending.
pub fn shimmer_highlight_color(text: Hsla, background: Hsla, foreground: Hsla, dark: bool) -> Hsla {
    // Use the high-contrast foreground as the glint in both themes: a light
    // glint on dark, a dark glint on light. Mixing toward the background in
    // light mode washed the band out.
    let (primary_target, fallback_target) = (foreground, background);
    let target = if (primary_target.l - text.l).abs() < MIN_HIGHLIGHT_LIGHTNESS_GAP {
        fallback_target
    } else {
        primary_target
    };
    let blended = Hsla {
        h: text.h,
        s: text.s * 0.8 + target.s * 0.2,
        l: text.l * 0.35 + target.l * 0.65,
        a: text.a,
    };
    let peak_opacity: f32 = if dark { 0.82 } else { 0.90 };
    let layer_opacity = 1.0 - (1.0 - peak_opacity).powf(1.0 / SHIMMER_LAYER_COUNT as f32);
    blended.opacity(layer_opacity)
}

struct ShimmerLineElement {
    text: SharedString,
    base_color: Hsla,
    background: Hsla,
    foreground: Hsla,
    dark: bool,
    spread: f32,
    phase: f32,
}

struct ShimmerLinePrepaint {
    base: ShapedLine,
    highlight: ShapedLine,
    line_height: Pixels,
}

impl IntoElement for ShimmerLineElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ShimmerLineElement {
    type RequestLayoutState = ();
    type PrepaintState = ShimmerLinePrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height_in_pixels(window.rem_size()).max(px(16.0));
        let run = TextRun {
            len: self.text.len(),
            font: style.font(),
            color: self.base_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(self.text.clone(), font_size, &[run], None);
        let mut layout_style = Style::default();
        layout_style.size.width = shaped.width.ceil().into();
        layout_style.size.height = line_height.into();
        (window.request_layout(layout_style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height_in_pixels(window.rem_size()).max(px(16.0));
        let base_run = TextRun {
            len: self.text.len(),
            font: style.font(),
            color: self.base_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let highlight_color =
            shimmer_highlight_color(self.base_color, self.background, self.foreground, self.dark);
        let highlight_run = TextRun {
            len: self.text.len(),
            font: style.font(),
            color: highlight_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let base = window
            .text_system()
            .shape_line(self.text.clone(), font_size, &[base_run], None);
        let highlight =
            window
                .text_system()
                .shape_line(self.text.clone(), font_size, &[highlight_run], None);
        ShimmerLinePrepaint {
            base,
            highlight,
            line_height,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = prepaint
            .base
            .paint(bounds.origin, prepaint.line_height, window, cx);
        for layer in 0..SHIMMER_LAYER_COUNT {
            if let Some(band) = shimmer_band_bounds(bounds, self.phase, self.spread, layer) {
                window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
                    let _ =
                        prepaint
                            .highlight
                            .paint(bounds.origin, prepaint.line_height, window, cx);
                });
            }
        }
    }
}

/// Renders single-line text with a smooth, theme-aware glyph-level shimmer.
///
/// Falls back to static muted text when `reduced` is true.
pub fn shimmer_text(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    text_size: Pixels,
    reduced: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.openui_theme();
    let text = text.into();
    let base_color = theme.text.neutral_secondary;
    if reduced {
        return div()
            .text_size(text_size)
            .text_color(base_color)
            .child(text)
            .into_any_element();
    }
    let background = theme.surface.background;
    let foreground = theme.text.neutral_primary;
    let dark = theme.is_dark();

    div()
        .text_size(text_size)
        .text_color(base_color)
        .child(
            ShimmerLineElement {
                text,
                base_color,
                background,
                foreground,
                dark,
                spread: DEFAULT_SHIMMER_SPREAD,
                phase: 0.0,
            }
            .with_animation(
                id.into(),
                Animation::new(Duration::from_millis(1_500)).repeat(),
                |mut el, phase| {
                    el.phase = phase;
                    el
                },
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_prefers_bottom_and_flips_top_near_bottom_edge() {
        let viewport = size(px(800.0), px(600.0));
        let popup = size(px(200.0), px(180.0));

        let mid_trigger = Bounds::new(point(px(100.0), px(200.0)), size(px(200.0), px(36.0)));
        let (bounds, side) = resolve_popup_bounds(
            mid_trigger,
            popup,
            viewport,
            PopupSide::Bottom,
            px(4.0),
            px(8.0),
        );
        assert_eq!(side, PopupSide::Bottom);
        assert_eq!(bounds.top(), px(240.0));

        let low_trigger = Bounds::new(point(px(100.0), px(520.0)), size(px(200.0), px(36.0)));
        let (bounds, side) = resolve_popup_bounds(
            low_trigger,
            popup,
            viewport,
            PopupSide::Bottom,
            px(4.0),
            px(8.0),
        );
        assert_eq!(side, PopupSide::Top);
        assert_eq!(bounds.bottom(), px(516.0));
    }

    #[test]
    fn popup_clamps_within_viewport_margins() {
        let viewport = size(px(400.0), px(300.0));
        let trigger = Bounds::new(point(px(320.0), px(100.0)), size(px(120.0), px(32.0)));
        let popup = size(px(200.0), px(100.0));
        let (bounds, _) = resolve_popup_bounds(
            trigger,
            popup,
            viewport,
            PopupSide::Bottom,
            px(4.0),
            px(8.0),
        );
        assert_eq!(bounds.right(), px(392.0));
    }

    #[test]
    fn shimmer_band_progresses_left_to_right_and_narrows_inward() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(120.0), px(18.0)));
        assert!(shimmer_band_bounds(bounds, 0.0, 0.3, 0).is_none());
        assert!(shimmer_band_bounds(bounds, 1.0, 0.3, 0).is_none());
        let early = shimmer_band_bounds(bounds, 0.35, 0.3, 0).unwrap();
        let late = shimmer_band_bounds(bounds, 0.65, 0.3, 0).unwrap();
        assert!(early.origin.x < late.origin.x);
        let outer = shimmer_band_bounds(bounds, 0.5, 0.3, 0).unwrap();
        let inner = shimmer_band_bounds(bounds, 0.5, 0.3, SHIMMER_LAYER_COUNT - 1).unwrap();
        assert!(inner.origin.x > outer.origin.x);
        assert!(inner.size.width < outer.size.width);
    }
}
