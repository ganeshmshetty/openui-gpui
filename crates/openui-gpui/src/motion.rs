//! Motion tokens and micro-animation helpers.
//!
//! GPUI 0.2.2 has a single animation primitive: [`AnimationExt::with_animation`]
//! plus wall-clock easing. There is no implicit transition, no delay, no
//! transform on normal elements, and no completion callback. This module keeps
//! the small, shared vocabulary the renderer uses so timings and easings do not
//! scatter across component modules.
//!
//! The enter animation is deliberately narrow: it applies only to statement
//! roots (depth 2 in the rendered [`NodePath`]), once per node per message. The
//! per-message [`EnterTracker`] is the source of truth for "once"; GPUI's own
//! element state is not trusted to keep a node from replaying after a remount.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Div, Global, SharedString, Styled, div, px,
};

pub use gpui::ease_out_quint;

use crate::render::RenderScope;

/// Quick state feedback: press, selection settle, hover-adjacent changes.
pub const FAST: Duration = Duration::from_millis(120);
/// General-purpose transition where a slightly softer curve reads better.
pub const BASE: Duration = Duration::from_millis(160);
/// Statement enter duration.
pub const ENTER: Duration = Duration::from_millis(200);
/// Delay between sibling statement entrances.
pub const STAGGER: Duration = Duration::from_millis(24);
/// Maximum number of staggered siblings; later siblings enter together.
pub const MAX_STAGGER: usize = 6;
/// Vertical rise applied during an enter, in logical pixels.
pub const RISE_PX: f32 = 4.0;
/// Node depth at which a statement root lives (root container = 1).
pub const STATEMENT_DEPTH: usize = 2;

/// Whether decorative motion should play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MotionPreference {
    /// Animate enters, press feedback and the streaming caret.
    #[default]
    Full,
    /// No enters, no loops, no fades; every state change is instant.
    Reduced,
}

impl Global for MotionPreference {}

impl MotionPreference {
    /// `true` when motion is reduced.
    pub fn is_reduced(self) -> bool {
        matches!(self, Self::Reduced)
    }

    /// Parses a host environment flag (`1`, `true`, `yes`, `on` → reduced).
    pub fn from_env_value(value: Option<&str>) -> Self {
        match value.map(|value| value.trim().to_ascii_lowercase()) {
            Some(value) if matches!(value.as_str(), "1" | "true" | "yes" | "on") => Self::Reduced,
            _ => Self::Full,
        }
    }
}

/// Cubic ease-in-out (`0` and `1` flat at the ends).
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// The shared 120ms ease-out animation used for press/selection feedback.
pub fn fast_animation() -> Animation {
    Animation::new(FAST).with_easing(ease_out_quint())
}

/// Installs the process-wide motion preference used by newly created views.
pub fn init_motion(cx: &mut App, preference: MotionPreference) {
    cx.set_global(preference);
}

/// Reads the installed motion preference, defaulting to [`MotionPreference::Full`].
pub fn motion_preference(cx: &App) -> MotionPreference {
    cx.try_global::<MotionPreference>()
        .copied()
        .unwrap_or_default()
}

/// Tracks which statement roots have already entered in the current message.
#[derive(Debug, Default)]
pub struct EnterTracker {
    started: HashMap<String, Instant>,
}

impl EnterTracker {
    /// Starts a new message: every node may enter again.
    pub fn clear(&mut self) {
        self.started.clear();
    }

    /// Number of tracked nodes.
    pub fn len(&self) -> usize {
        self.started.len()
    }

    /// Whether no node has entered yet.
    pub fn is_empty(&self) -> bool {
        self.started.is_empty()
    }

    /// Returns the stagger delay when `key` should animate at `now`.
    ///
    /// The first call records the start and returns the delay. Later calls
    /// within the animation window keep returning it so the animation can
    /// finish across re-renders; after the window they return `None`, which
    /// guarantees no replay on later chunks or a remount.
    pub fn delay_for(&mut self, key: &str, index: usize, now: Instant) -> Option<Duration> {
        let delay = STAGGER * index.min(MAX_STAGGER) as u32;
        let total = delay + ENTER;
        match self.started.get(key) {
            Some(start) if now.duration_since(*start) < total => Some(delay),
            Some(_) => None,
            None => {
                self.started.insert(key.to_owned(), now);
                Some(delay)
            }
        }
    }
}

/// Applies the statement-enter animation to a component root.
///
/// Returns `element` unchanged for reduced motion and for nodes that are not
/// statement roots (depth 2). Siblings stagger by array index, capped at
/// [`MAX_STAGGER`]. The wrapper is the component's own root `Div`, so no extra
/// layout node is introduced.
pub fn enter(element: Div, scope: &RenderScope<'_>) -> AnyElement {
    let segments = scope.path().segments();
    if scope.motion_reduced() || segments.len() != STATEMENT_DEPTH {
        return element.into_any_element();
    }
    let index = segments[1].index.unwrap_or(0);
    let key = scope.node_key();
    let Some(delay) = scope.begin_enter(&key, index) else {
        return element.into_any_element();
    };

    let total = delay + ENTER;
    let delay_fraction = delay.as_secs_f32() / total.as_secs_f32();
    let easing = ease_out_quint();
    let animation = Animation::new(total).with_easing(move |t| {
        if t <= delay_fraction {
            0.0
        } else {
            easing((t - delay_fraction) / (1.0 - delay_fraction))
        }
    });

    element
        .with_animation(SharedString::from(key), animation, |element, t| {
            element.opacity(t).relative().top(px(RISE_PX * (1.0 - t)))
        })
        .into_any_element()
}

/// Applies the statement-enter animation to an [`AnyElement`] root.
///
/// Equivalent to [`enter`] for drawables that already return `AnyElement`; the
/// wrapper is only introduced when this node is actually a statement root and
/// motion is enabled, so nested output stays byte-for-byte unchanged.
pub fn enter_any(element: AnyElement, scope: &RenderScope<'_>) -> AnyElement {
    if scope.motion_reduced() || scope.path().segments().len() != STATEMENT_DEPTH {
        return element;
    }
    enter(div().w_full().child(element), scope)
}

/// A short opacity settle for button presses and option toggles.
///
/// The caller supplies a key that changes when the interaction happens, so the
/// animation plays once and then stays at its final value without any timers.
pub fn settle<E>(element: E, key: impl Into<SharedString>, reduced: bool) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    if reduced {
        return element.into_any_element();
    }
    element
        .with_animation(key.into(), fast_animation(), |element, t| {
            element.opacity(0.9 + 0.1 * t)
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{ENTER, EnterTracker, MAX_STAGGER, MotionPreference, STAGGER, ease_in_out_cubic};
    use std::time::{Duration, Instant};

    #[test]
    fn reduced_motion_parses_from_host_flag() {
        assert_eq!(
            MotionPreference::from_env_value(Some("1")),
            MotionPreference::Reduced
        );
        assert_eq!(
            MotionPreference::from_env_value(Some(" TRUE ")),
            MotionPreference::Reduced
        );
        assert_eq!(
            MotionPreference::from_env_value(Some("yes")),
            MotionPreference::Reduced
        );
        assert_eq!(
            MotionPreference::from_env_value(None),
            MotionPreference::Full
        );
        assert_eq!(
            MotionPreference::from_env_value(Some("0")),
            MotionPreference::Full
        );
        assert_eq!(MotionPreference::default(), MotionPreference::Full);
    }

    #[test]
    fn enter_tracker_plays_once_and_survives_repeated_updates() {
        let start = Instant::now();
        let mut tracker = EnterTracker::default();
        let key = "root.Card/children.2.TextContent";

        let delay = tracker.delay_for(key, 2, start);
        assert_eq!(delay, Some(STAGGER * 2));
        assert_eq!(tracker.len(), 1);

        // A chunk update mid-animation keeps the original delay and does not
        // restart or add a second entry.
        assert_eq!(
            tracker.delay_for(key, 2, start + Duration::from_millis(100)),
            Some(STAGGER * 2)
        );
        assert_eq!(tracker.len(), 1);

        // After the delay + enter window the node is settled.
        assert_eq!(
            tracker.delay_for(key, 2, start + delay.unwrap() + ENTER),
            None
        );
        assert_eq!(tracker.len(), 1);
    }

    #[test]
    fn enter_tracker_stagger_is_capped_and_clears_with_a_new_message() {
        let start = Instant::now();
        let mut tracker = EnterTracker::default();
        let late = MAX_STAGGER + 4;
        assert_eq!(
            tracker.delay_for("late", late, start),
            Some(STAGGER * MAX_STAGGER as u32)
        );
        assert!(!tracker.is_empty());
        tracker.clear();
        assert!(tracker.is_empty());
        assert_eq!(
            tracker.delay_for("late", late, start),
            Some(STAGGER * MAX_STAGGER as u32)
        );
    }

    #[test]
    fn cubic_easing_is_clamped_and_symmetric() {
        assert!((ease_in_out_cubic(0.0) - 0.0).abs() < f32::EPSILON);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 0.01);
        assert!((ease_in_out_cubic(1.0) - 1.0).abs() < f32::EPSILON);
        assert!((ease_in_out_cubic(-1.0) - 0.0).abs() < f32::EPSILON);
        assert!((ease_in_out_cubic(2.0) - 1.0).abs() < f32::EPSILON);
    }
}
