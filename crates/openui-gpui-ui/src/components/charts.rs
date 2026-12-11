//! Native GPUI canvas charts: `BarChart`, `LineChart`, `AreaChart`,
//! `PieChart`, plus the `Series`, `Slice` and `Point` data models.
//!
//! Everything is tessellated and painted in one [`gpui::canvas`]: grid lines,
//! ticks, labels, legend, series geometry and the hover tooltip. Data is read
//! from evaluated props on every frame, so a chart updates live while `Series`
//! statements stream in. Prepaint shapes text once per frame and paint only
//! emits primitives, keeping the frame path allocation-light.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, App, Background, BorderStyle, Bounds, ColorSpace, ContentMask,
    DispatchPhase, Entity, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Path, PathBuilder,
    Pixels, Point, SharedString, TextStyle, WeakEntity, Window, canvas, div, ease_out_quint,
    linear_color_stop, linear_gradient, point, px, quad, size, transparent_black,
};
use openui_gpui::core::js;
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::typed::{ComponentSpec, TypedProp, choice_schema, typed_schema};
use openui_gpui::{ElementNode, OrderedJson, OrderedObject, RenderScope, Value};

use crate::props;
use crate::theme::ActiveTheme;

pub(crate) const MAX_SERIES: usize = 8;
pub(crate) const DEFAULT_HEIGHT: f32 = 220.0;
const TOOLTIP_LINE_HEIGHT: f32 = 16.0;

/// The chart variant selected by the registered component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    /// Grouped or stacked vertical bars.
    Bar,
    /// Polyline series with optional point markers.
    Line,
    /// Filled area series with a stroke.
    Area,
    /// Circular slices.
    Pie,
    /// Circular slices with a center hole and total.
    Donut,
}

/// Interpolation mode for `LineChart` and `AreaChart`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineVariant {
    /// Straight segments between adjacent points.
    #[default]
    Linear,
    /// Smooth Catmull-Rom curve sampled into segments.
    Natural,
    /// Horizontal-then-vertical step interpolation.
    Step,
}

impl LineVariant {
    /// Parses the `variant` prop value, defaulting to [`LineVariant::Linear`].
    pub fn from_prop(value: Option<&str>) -> Self {
        match value {
            Some("natural") => Self::Natural,
            Some("step") => Self::Step,
            _ => Self::Linear,
        }
    }
}

/// Expands a series of `(x, y)` screen coordinates according to `variant`.
pub fn interpolate_line_points(points: &[(f32, f32)], variant: LineVariant) -> Vec<(f32, f32)> {
    if points.len() < 2 {
        return points.to_vec();
    }
    match variant {
        LineVariant::Linear => points.to_vec(),
        LineVariant::Step => {
            let mut out = Vec::with_capacity(points.len() * 2);
            out.push(points[0]);
            for pair in points.windows(2) {
                let (_, y0) = pair[0];
                let (x1, y1) = pair[1];
                out.push((x1, y0));
                out.push((x1, y1));
            }
            out
        }
        LineVariant::Natural => {
            const STEPS: usize = 8;
            let n = points.len();
            let mut out = Vec::with_capacity((n - 1) * STEPS + 1);
            out.push(points[0]);
            for i in 0..n - 1 {
                let p0 = points[i.saturating_sub(1)];
                let p1 = points[i];
                let p2 = points[i + 1];
                let p3 = points[(i + 2).min(n - 1)];
                let min_y = p1.1.min(p2.1);
                let max_y = p1.1.max(p2.1);
                for step in 1..=STEPS {
                    let t = step as f32 / STEPS as f32;
                    let t2 = t * t;
                    let t3 = t2 * t;
                    let x = 0.5
                        * ((2.0 * p1.0)
                            + (-p0.0 + p2.0) * t
                            + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
                            + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
                    let y = 0.5
                        * ((2.0 * p1.1)
                            + (-p0.1 + p2.1) * t
                            + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
                            + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
                    let span = (max_y - min_y) * 0.15;
                    out.push((x, y.clamp(min_y - span, max_y + span)));
                }
            }
            out
        }
    }
}

/// One named chart series.
#[derive(Clone, Debug)]
pub struct ChartSeries {
    /// Legend name.
    pub name: SharedString,
    /// Values aligned with the chart labels; `None` is a gap.
    pub values: Vec<Option<f64>>,
}

/// Category labels plus one or more series.
#[derive(Clone, Debug, Default)]
pub struct ChartData {
    /// X-axis category labels.
    pub labels: Vec<SharedString>,
    /// Series in legend order.
    pub series: Vec<ChartSeries>,
}

/// One pie/donut slice.
#[derive(Clone, Debug)]
pub struct PieSlice {
    /// Slice label.
    pub label: SharedString,
    /// Non-negative slice value.
    pub value: f64,
}

/// Pie/donut data.
#[derive(Clone, Debug, Default)]
pub struct PieData {
    /// Slices in paint order.
    pub slices: Vec<PieSlice>,
}

// ---------------------------------------------------------------------------
// Pure geometry helpers (unit tested without a window)
// ---------------------------------------------------------------------------

/// Rounds a positive value to a 1/2/2.5/5/10 "nice" number.
pub fn nice_number(value: f64) -> f64 {
    if !value.is_finite() || value == 0.0 {
        return 1.0;
    }
    let exponent = value.abs().log10().floor().clamp(-300.0, 300.0);
    let pow = 10f64.powf(exponent);
    if !pow.is_finite() || pow <= 0.0 {
        return 1.0;
    }
    let fraction = value.abs() / pow;
    let nice = if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 2.5 {
        2.5
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };
    let result = nice * pow;
    if result.is_finite() { result } else { pow }
}

/// Rounds to the nearest 1/2/5/10 step instead of always upward. Used for
/// zero-anchored axes so the top tick sits close to the data (1.18k -> 1.2k)
/// rather than a full step above it (1.5k).
fn nice_step(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 1.0;
    }
    let exponent = value.abs().log10().floor().clamp(-300.0, 300.0);
    let pow = 10f64.powf(exponent);
    if !pow.is_finite() || pow <= 0.0 {
        return 1.0;
    }
    let fraction = value.abs() / pow;
    let nice = if fraction < 1.5 {
        1.0
    } else if fraction < 3.0 {
        2.0
    } else if fraction < 7.0 {
        5.0
    } else {
        10.0
    };
    let result = nice * pow;
    if result.is_finite() { result } else { pow }
}

/// Axis bounds plus the step between their ticks.
pub(crate) fn chart_axis(min: f64, max: f64, include_zero: bool) -> (f64, f64, f64) {
    let mut low = if min.is_finite() { min } else { 0.0 };
    let mut high = if max.is_finite() { max } else { 0.0 };
    if low > high {
        std::mem::swap(&mut low, &mut high);
    }
    if include_zero {
        low = low.min(0.0);
        high = high.max(0.0);
    }
    if (high - low).abs() <= f64::EPSILON {
        if include_zero && high == 0.0 {
            low = 0.0;
            high = 1.0;
        } else {
            let pad = (high.abs() * 0.1).max(1.0);
            low -= pad;
            high += pad;
        }
    } else if !include_zero {
        let pad = (high - low) * 0.08;
        low -= pad;
        high += pad;
    }
    let step = if include_zero {
        nice_step((high - low) / 5.0)
    } else {
        nice_number((high - low) / 4.0)
    };
    if !step.is_finite() || step <= 0.0 {
        return (low, high, 0.0);
    }
    (
        clean_zero((low / step).floor() * step, step),
        clean_zero((high / step).ceil() * step, step),
        step,
    )
}

/// Rounds an axis range outward to nice step boundaries, optionally including
/// zero. Non-finite inputs and zero-width ranges are expanded safely.
pub fn chart_bounds(min: f64, max: f64, include_zero: bool) -> (f64, f64) {
    let (low, high, _) = chart_axis(min, max, include_zero);
    (low, high)
}

pub(crate) fn ticks_with_step(low: f64, high: f64, step: f64) -> Vec<f64> {
    if !step.is_finite() || step <= 0.0 {
        return vec![clean_zero(low, 1.0), clean_zero(high, 1.0)];
    }
    let mut ticks = Vec::new();
    let mut value = (low / step).ceil() * step;
    let limit = high + step * 1e-6;
    while value <= limit && ticks.len() < 64 {
        ticks.push(clean_zero((value / step).round() * step, step));
        value += step;
    }
    if ticks.len() < 2 {
        ticks = vec![clean_zero(low, step), clean_zero(high, step)];
    }
    ticks
}

fn clean_zero(value: f64, step: f64) -> f64 {
    let threshold = if step.is_finite() && step > 0.0 {
        (step * 1e-9).min(1e-12)
    } else {
        1e-12
    };
    if value.abs() < threshold { 0.0 } else { value }
}

pub(crate) fn ticks_between(low: f64, high: f64, target: usize) -> Vec<f64> {
    let target = target.clamp(2, 12);
    let step = nice_number((high - low) / target as f64);
    if !step.is_finite() || step <= 0.0 {
        return vec![low, high];
    }
    let mut ticks = Vec::new();
    let mut value = (low / step).ceil() * step;
    let limit = high + step * 1e-6;
    while value <= limit && ticks.len() < 64 {
        ticks.push(clean_zero((value / step).round() * step, step));
        value += step;
    }
    if ticks.len() < 2 {
        ticks = vec![clean_zero(low, step), clean_zero(high, step)];
    }
    ticks
}

/// Nice, ascending ticks covering `[min, max]` after rounding the bounds.
pub fn nice_ticks(min: f64, max: f64, target: usize) -> Vec<f64> {
    let (low, high) = chart_bounds(min, max, true);
    ticks_between(low, high, target)
}

/// Formats an axis tick compactly: `1.2k`, `3M`, or a rounded decimal.
pub fn format_tick_label(value: f64) -> String {
    if !value.is_finite() {
        return "\u{2014}".to_owned();
    }
    let negative = value < 0.0;
    let magnitude = value.abs();
    let (scaled, suffix) = if magnitude >= 1_000_000_000_000.0 {
        (magnitude / 1_000_000_000_000.0, "T")
    } else if magnitude >= 1_000_000_000.0 {
        (magnitude / 1_000_000_000.0, "B")
    } else if magnitude >= 1_000_000.0 {
        (magnitude / 1_000_000.0, "M")
    } else if magnitude >= 1_000.0 {
        (magnitude / 1_000.0, "k")
    } else {
        (magnitude, "")
    };
    let mut text = if (scaled - scaled.round()).abs() < 1e-9 {
        format!("{scaled:.0}")
    } else if scaled >= 10.0 {
        trim_decimal(format!("{scaled:.1}"))
    } else if scaled > 0.0 && scaled < 0.05 && suffix.is_empty() {
        trim_decimal(format!("{scaled:.4}"))
    } else {
        trim_decimal(format!("{scaled:.2}"))
    };
    if negative && text != "0" {
        text.insert(0, '-');
    }
    text.push_str(suffix);
    text
}

fn trim_decimal(mut value: String) -> String {
    while value.ends_with('0') {
        value.pop();
    }
    if value.ends_with('.') {
        value.pop();
    }
    if value == "-0" {
        value = "0".to_owned();
    }
    value
}

/// Slices as fractions of the total, clamped non-negative; empty when the
/// total is zero or the input is empty.
pub fn slice_fractions(values: &[f64]) -> Vec<f32> {
    let total: f64 = values
        .iter()
        .map(|value| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        })
        .sum();
    if total <= 0.0 {
        return Vec::new();
    }
    values
        .iter()
        .map(|value| {
            let value = if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            };
            (value / total) as f32
        })
        .collect()
}

/// Horizontal center of category `index` inside a plot, in logical pixels.
pub fn category_x(index: usize, count: usize, left: f32, width: f32) -> f32 {
    if count == 0 {
        return left + width * 0.5;
    }
    left + width * ((index as f32 + 0.5) / count as f32)
}

/// Vertical position of `value` inside a plot, in logical pixels.
pub fn value_y(value: f64, min: f64, max: f64, top: f32, height: f32) -> f32 {
    let span = (max - min).abs();
    let span = if span <= f64::EPSILON { 1.0 } else { span };
    let fraction = ((value - min) / span).clamp(0.0, 1.0) as f32;
    top + height * (1.0 - fraction)
}

// ---------------------------------------------------------------------------
// Data reading
// ---------------------------------------------------------------------------

pub(crate) fn label_text(value: &Value) -> SharedString {
    match value {
        Value::String(text) => SharedString::from(text.clone()),
        Value::Number(number) => SharedString::from(js::number_to_string(*number)),
        Value::Bool(flag) => SharedString::from(flag.to_string()),
        _ => SharedString::default(),
    }
}

pub(crate) fn numeric_value(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) if number.is_finite() => Some(*number),
        Value::String(text) => text.parse::<f64>().ok().filter(|value| value.is_finite()),
        _ => None,
    }
}

fn read_series(value: &Value, index: usize) -> Option<ChartSeries> {
    let (name, values) = match value {
        Value::Element(element) if element.type_name.as_ref() == "Series" => {
            let name = props::text(&element.props, "category")
                .or_else(|| props::text(&element.props, "name"))
                .or_else(|| props::text(&element.props, "label"))
                .unwrap_or_else(|| format!("Series {}", index + 1));
            let values = props::array(&element.props, "values").unwrap_or(&[]);
            (name, values.to_vec())
        }
        Value::Object(object) => {
            let name = object
                .get("category")
                .or_else(|| object.get("name"))
                .or_else(|| object.get("label"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Series {}", index + 1));
            let values = object
                .get("values")
                .and_then(Value::as_array)
                .map(<[Value]>::to_vec)
                .unwrap_or_default();
            (name, values)
        }
        _ => return None,
    };
    Some(ChartSeries {
        name: SharedString::from(name),
        values: values.iter().map(numeric_value).collect(),
    })
}

pub(crate) fn read_chart_data(element: &ElementNode) -> ChartData {
    let mut labels: Vec<SharedString> = props::array(&element.props, "labels")
        .unwrap_or(&[])
        .iter()
        .map(label_text)
        .collect();
    let mut series: Vec<ChartSeries> = props::array(&element.props, "series")
        .unwrap_or(&[])
        .iter()
        .enumerate()
        .take(MAX_SERIES)
        .filter_map(|(index, value)| read_series(value, index))
        .collect();

    let value_count = series
        .iter()
        .map(|entry| entry.values.len())
        .max()
        .unwrap_or(0);
    let count = labels.len().max(value_count);
    for entry in &mut series {
        if entry.values.len() < count {
            entry.values.resize(count, None);
        }
    }
    while labels.len() < count {
        labels.push(SharedString::from((labels.len() + 1).to_string()));
    }
    ChartData { labels, series }
}

fn slice_from_value(value: &Value) -> Option<PieSlice> {
    match value {
        Value::Element(element) if matches!(element.type_name.as_ref(), "Slice" | "Series") => {
            let label = props::text(&element.props, "category")
                .or_else(|| props::text(&element.props, "name"))
                .or_else(|| props::text(&element.props, "label"))
                .unwrap_or_default();
            let mut value = props::number(&element.props, "value");
            if value.is_none() {
                let values = props::array(&element.props, "values").unwrap_or(&[]);
                value = values.iter().find_map(numeric_value);
            }
            value.map(|value| PieSlice {
                label: SharedString::from(label),
                value: value.max(0.0),
            })
        }
        Value::Object(object) => {
            let label = object
                .get("category")
                .or_else(|| object.get("name"))
                .or_else(|| object.get("label"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            object
                .get("value")
                .and_then(numeric_value)
                .map(|value| PieSlice {
                    label: SharedString::from(label),
                    value: value.max(0.0),
                })
        }
        other => numeric_value(other).map(|value| PieSlice {
            label: SharedString::default(),
            value: value.max(0.0),
        }),
    }
}

pub(crate) fn read_pie_data(element: &ElementNode) -> PieData {
    let labels = props::array(&element.props, "labels").unwrap_or(&[]);
    let values = props::array(&element.props, "values").unwrap_or(&[]);
    let mut slices = Vec::new();

    let count = labels.len().max(values.len());
    for index in 0..count {
        if let Some(item) = labels.get(index) {
            match item {
                Value::String(_) | Value::Number(_) | Value::Bool(_) => {
                    let label = label_text(item);
                    let value = values.get(index).and_then(numeric_value).unwrap_or(0.0);
                    slices.push(PieSlice {
                        label,
                        value: value.max(0.0),
                    });
                    continue;
                }
                Value::Element(_) | Value::Object(_) => {
                    if let Some(mut slice) = slice_from_value(item) {
                        if slice.value == 0.0
                            && let Some(value) = values.get(index).and_then(numeric_value)
                        {
                            slice.value = value.max(0.0);
                        }
                        if slice.label.is_empty() {
                            slice.label = SharedString::from((index + 1).to_string());
                        }
                        slices.push(slice);
                        continue;
                    }
                }
                _ => {}
            }
        }
        if let Some(value) = values.get(index)
            && let Some(mut slice) = slice_from_value(value)
        {
            if slice.label.is_empty() {
                slice.label = SharedString::from((index + 1).to_string());
            }
            slices.push(slice);
        }
    }

    let total: f64 = slices.iter().map(|slice| slice.value).sum();
    if total <= 0.0 {
        slices.clear();
        if let Some(series) = props::array(&element.props, "series") {
            for (index, value) in series.iter().enumerate() {
                let Some(read) = read_series(value, index) else {
                    continue;
                };
                let values: Vec<f64> = read.values.into_iter().flatten().collect();
                if values.is_empty() {
                    continue;
                }
                let value = if values.len() == 1 {
                    values[0]
                } else {
                    values.iter().sum()
                };
                slices.push(PieSlice {
                    label: read.name,
                    value: value.max(0.0),
                });
            }
        }
    }

    slices.retain(|slice| slice.value.is_finite());
    PieData { slices }
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) struct ChartStyle {
    pub surface: Hsla,
    pub track: Hsla,
    pub grid: Hsla,
    pub axis: Hsla,
    pub menu: Hsla,
    pub border: Hsla,
    pub palette: [Hsla; MAX_SERIES],
    pub axis_text: TextStyle,
    pub tooltip_title: TextStyle,
    pub tooltip_label: TextStyle,
    pub tooltip_value: TextStyle,
    pub radius: Pixels,
}

impl ChartStyle {
    pub fn from_theme(theme: &crate::theme::OpenUiTheme) -> Self {
        let mut axis_text = theme.typography.label_xs();
        axis_text.color = theme.text.neutral_secondary;
        let mut tooltip_title = theme.typography.label_xs_heavy();
        tooltip_title.color = theme.text.neutral_primary;
        let mut tooltip_label = theme.typography.label_xs();
        tooltip_label.color = theme.text.neutral_secondary;
        let mut tooltip_value = theme.typography.numbers_xs();
        tooltip_value.color = theme.text.neutral_primary;
        Self {
            surface: theme.surface.elevated,
            track: theme.surface.sunk,
            grid: theme.border.default,
            axis: theme.border.interactive,
            menu: theme.surface.menu,
            border: theme.border.interactive,
            palette: theme.chart.series(),
            axis_text,
            tooltip_title,
            tooltip_label,
            tooltip_value,
            radius: theme.radius.m,
        }
    }
}

#[derive(Clone)]
struct ChartConfig {
    kind: ChartKind,
    stacked: bool,
    line_variant: LineVariant,
    semi_circular: bool,
    show_points: bool,
    x_label: Option<SharedString>,
    y_label: Option<SharedString>,
    reference_line: Option<f64>,
    interactive: bool,
}

#[derive(Clone, Default)]
pub(crate) struct ChartHoverSnapshot {
    pub index: Option<usize>,
    pub hovered_legend: Option<usize>,
    pub hidden: Vec<bool>,
}

impl ChartHoverSnapshot {
    pub fn is_hidden(&self, index: usize) -> bool {
        self.hidden.get(index).copied().unwrap_or(false)
    }
}

#[derive(Default)]
pub(crate) struct ChartHover {
    pub index: Option<usize>,
    pub hovered_legend: Option<usize>,
    pub hidden: Vec<bool>,
}

impl ChartHover {
    pub fn snapshot(&self, interactive: bool) -> ChartHoverSnapshot {
        ChartHoverSnapshot {
            index: if interactive { self.index } else { None },
            hovered_legend: if interactive {
                self.hovered_legend
            } else {
                None
            },
            hidden: self.hidden.clone(),
        }
    }

    pub fn toggle_hidden(&mut self, index: usize, total_items: usize) -> bool {
        if index >= total_items || total_items == 0 {
            return false;
        }
        if self.hidden.len() < total_items {
            self.hidden.resize(total_items, false);
        }
        let currently_hidden = self.hidden[index];
        if !currently_hidden {
            let visible_count = (0..total_items).filter(|&i| !self.hidden[i]).count();
            if visible_count <= 1 {
                return false;
            }
        }
        self.hidden[index] = !currently_hidden;
        true
    }
}

/// Registers charts and their data models.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(bar_spec(), |element, scope, window, cx| {
            render_chart(ChartKind::Bar, element, scope, window, cx)
        })
        .component_spec(line_spec(), |element, scope, window, cx| {
            render_chart(ChartKind::Line, element, scope, window, cx)
        })
        .component_spec(area_spec(), |element, scope, window, cx| {
            render_chart(ChartKind::Area, element, scope, window, cx)
        })
        .component_spec(pie_spec(), |element, scope, window, cx| {
            let donut =
                props::text(&element.props, "variant").is_some_and(|variant| variant == "donut");
            render_chart(
                if donut {
                    ChartKind::Donut
                } else {
                    ChartKind::Pie
                },
                element,
                scope,
                window,
                cx,
            )
        })
        .component_spec(series_spec(), |_element, _scope, _window, _cx| {
            div().into_any_element()
        })
        .component_spec(slice_spec(), |_element, _scope, _window, _cx| {
            div().into_any_element()
        })
        .component_spec(point_spec(), |_element, _scope, _window, _cx| {
            div().into_any_element()
        })
}

fn render_chart(
    kind: ChartKind,
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let theme = cx.openui_theme().clone();
    let default_height = if matches!(kind, ChartKind::Pie | ChartKind::Donut) {
        300.0
    } else {
        DEFAULT_HEIGHT
    };
    let height = props::number(&element.props, "height")
        .filter(|height| height.is_finite())
        .map(|height| (height as f32).clamp(80.0, 640.0))
        .unwrap_or(default_height);

    let variant_text = props::text(&element.props, "variant");
    let stacked = props::boolean(&element.props, "stacked").unwrap_or(false)
        || variant_text.as_deref() == Some("stacked");
    let line_variant = LineVariant::from_prop(variant_text.as_deref());
    let semi_circular =
        props::text(&element.props, "appearance").as_deref() == Some("semiCircular");
    let show_points = props::boolean(&element.props, "show_points").unwrap_or(true);
    let interactive = !scope.streaming();

    let style = ChartStyle::from_theme(&theme);

    let reference_line =
        props::number(&element.props, "referenceLine").filter(|value| value.is_finite());

    let config = ChartConfig {
        kind,
        stacked,
        line_variant,
        semi_circular,
        show_points,
        x_label: props::text(&element.props, "xLabel").map(SharedString::from),
        y_label: props::text(&element.props, "yLabel").map(SharedString::from),
        reference_line,
        interactive,
    };

    if matches!(kind, ChartKind::Pie | ChartKind::Donut) {
        let pie = Arc::new(read_pie_data(element));
        let hover = scope.widget(cx, |_| ChartHover::default());
        let interaction = hover.read(cx).snapshot(interactive);
        let weak_view = scope.weak_view();
        motion::enter_any(
            render_pie_canvas(
                height,
                pie,
                config,
                style,
                hover,
                interaction,
                weak_view,
                window,
            ),
            scope,
        )
    } else {
        let data = Arc::new(read_chart_data(element));
        let hover = scope.widget(cx, |_| ChartHover::default());
        let interaction = hover.read(cx).snapshot(interactive);
        let weak_view = scope.weak_view();
        let reveal_key = SharedString::from(format!("chart-reveal-{}", scope.node_key()));
        let animate_reveal = !scope.motion_reduced() && !scope.streaming();
        motion::enter_any(
            render_series_canvas(
                height,
                data,
                config,
                style,
                hover,
                interaction,
                weak_view,
                reveal_key,
                animate_reveal,
                window,
            ),
            scope,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_series_canvas(
    height: f32,
    data: Arc<ChartData>,
    config: ChartConfig,
    style: ChartStyle,
    hover: Entity<ChartHover>,
    interaction: ChartHoverSnapshot,
    weak_view: WeakEntity<openui_gpui::OpenUiView>,
    reveal_key: SharedString,
    animate_reveal: bool,
    _window: &mut Window,
) -> gpui::AnyElement {
    let interactive = config.interactive;
    let build_layer = move |reveal_progress: f32| {
        let data = Arc::clone(&data);
        let config = config.clone();
        let style = style.clone();
        let hover = hover.clone();
        let interaction = interaction.clone();
        let weak_view = weak_view.clone();
        canvas(
            move |bounds, window, _cx| {
                build_scene(
                    SceneInput {
                        bounds,
                        data: &data,
                        pie: &PieData::default(),
                        config: &config,
                        style: &style,
                        hovered: interaction.index,
                        hovered_legend: interaction.hovered_legend,
                        hidden: &interaction.hidden,
                        reveal_progress,
                    },
                    window,
                )
            },
            move |_bounds, scene, window, cx| {
                paint_scene(&scene, window, cx);
                register_hover(&scene, &hover, &weak_view, interactive, window, cx);
            },
        )
        .size_full()
    };
    if animate_reveal {
        div()
            .w_full()
            .h(px(height))
            .with_animation(
                reveal_key,
                Animation::new(Duration::from_millis(420)).with_easing(ease_out_quint()),
                move |el, progress| el.child(build_layer(progress)),
            )
            .into_any_element()
    } else {
        div()
            .w_full()
            .h(px(height))
            .child(build_layer(1.0))
            .into_any_element()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_pie_canvas(
    height: f32,
    pie: Arc<PieData>,
    config: ChartConfig,
    style: ChartStyle,
    hover: Entity<ChartHover>,
    interaction: ChartHoverSnapshot,
    weak_view: WeakEntity<openui_gpui::OpenUiView>,
    _window: &mut Window,
) -> gpui::AnyElement {
    let interactive = config.interactive;
    div()
        .w_full()
        .h(px(height))
        .child(
            canvas(
                move |bounds, window, _cx| {
                    build_scene(
                        SceneInput {
                            bounds,
                            data: &ChartData::default(),
                            pie: &pie,
                            config: &config,
                            style: &style,
                            hovered: interaction.index,
                            hovered_legend: interaction.hovered_legend,
                            hidden: &interaction.hidden,
                            reveal_progress: 1.0,
                        },
                        window,
                    )
                },
                move |_bounds, scene, window, cx| {
                    paint_scene(&scene, window, cx);
                    register_hover(&scene, &hover, &weak_view, interactive, window, cx);
                },
            )
            .size_full(),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Scene
// ---------------------------------------------------------------------------

struct SceneInput<'a> {
    bounds: Bounds<Pixels>,
    data: &'a ChartData,
    pie: &'a PieData,
    config: &'a ChartConfig,
    style: &'a ChartStyle,
    hovered: Option<usize>,
    hovered_legend: Option<usize>,
    hidden: &'a [bool],
    reveal_progress: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct LegendHit {
    pub index: usize,
    pub bounds: Bounds<Pixels>,
}

pub(crate) fn legend_index_at(hits: &[LegendHit], position: Point<Pixels>) -> Option<usize> {
    hits.iter()
        .find(|hit| {
            position.x >= hit.bounds.left()
                && position.x <= hit.bounds.right()
                && position.y >= hit.bounds.top()
                && position.y <= hit.bounds.bottom()
        })
        .map(|hit| hit.index)
}

pub(crate) struct SceneQuad {
    pub bounds: Bounds<Pixels>,
    pub radius: Pixels,
    pub fill: Hsla,
    pub border: Option<Hsla>,
}

pub(crate) enum SceneItem {
    Quad(SceneQuad),
    Path {
        path: Path<Pixels>,
        color: Background,
    },
}

pub(crate) struct SceneText {
    pub origin: Point<Pixels>,
    pub line: gpui::ShapedLine,
    pub line_height: Pixels,
}

#[derive(Clone)]
enum HitRegion {
    Category {
        plot: Bounds<Pixels>,
        count: usize,
    },
    Pie {
        center: Point<Pixels>,
        radius: Pixels,
        inner_radius: Pixels,
        start: f32,
        total_sweep: f32,
        slices: Vec<(usize, f32)>,
    },
}

impl HitRegion {
    fn index_at(&self, position: Point<Pixels>) -> Option<usize> {
        match self {
            HitRegion::Category { plot, count } => {
                if *count == 0
                    || position.x < plot.left()
                    || position.x > plot.right()
                    || position.y < plot.top()
                    || position.y > plot.bottom()
                {
                    return None;
                }
                let width: f32 = plot.size.width.into();
                let slot = width / *count as f32;
                if slot <= 0.0 {
                    return None;
                }
                let x: f32 = (position.x - plot.left()).into();
                Some(((x / slot).floor() as usize).min(count - 1))
            }
            HitRegion::Pie {
                center,
                radius,
                inner_radius,
                start,
                total_sweep,
                slices,
            } => {
                let dx: f32 = (position.x - center.x).into();
                let dy: f32 = (position.y - center.y).into();
                let distance = (dx * dx + dy * dy).sqrt();
                let limit: f32 = (*radius).into();
                let inner_limit: f32 = (*inner_radius).into();
                if distance > limit || distance < inner_limit || slices.is_empty() {
                    return None;
                }
                let angle = (dy.atan2(dx) - *start).rem_euclid(TAU);
                if angle > *total_sweep {
                    return None;
                }
                let mut cumulative = 0.0_f32;
                for &(slice_idx, fraction) in slices {
                    cumulative += fraction * *total_sweep;
                    if angle <= cumulative {
                        return Some(slice_idx);
                    }
                }
                slices.last().map(|(idx, _)| *idx)
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ChartScene {
    pub items: Vec<SceneItem>,
    pub series_items: Vec<SceneItem>,
    pub overlay_items: Vec<SceneItem>,
    pub reveal_bounds: Option<Bounds<Pixels>>,
    pub texts: Vec<SceneText>,
    pub overlay_texts: Vec<SceneText>,
    pub legend_hits: Vec<LegendHit>,
    pub legend_count: usize,
    hit: Option<HitRegion>,
}

fn build_scene(input: SceneInput<'_>, window: &mut Window) -> ChartScene {
    let mut scene = ChartScene::default();
    let config = input.config;
    match config.kind {
        ChartKind::Pie | ChartKind::Donut => {
            build_pie_scene(&input, window, &mut scene);
        }
        ChartKind::Bar | ChartKind::Line | ChartKind::Area => {
            build_series_scene(&input, window, &mut scene);
        }
    }
    scene
}

fn build_series_scene(input: &SceneInput<'_>, window: &mut Window, scene: &mut ChartScene) {
    let bounds = input.bounds;
    let data = input.data;
    let config = input.config;
    let style = input.style;

    if f32::from(bounds.size.width) < 8.0 || f32::from(bounds.size.height) < 8.0 {
        return;
    }

    let legend_items = data.series.len();
    let legend_height = if legend_items > 0 { 20.0 } else { 0.0 };
    let y_label_height = if config.y_label.is_some() { 26.0 } else { 0.0 };
    let x_label_height = if config.x_label.is_some() { 16.0 } else { 0.0 };

    let hidden = input.hidden;
    let is_series_visible = |idx: usize| !hidden.get(idx).copied().unwrap_or(false);
    let visible_series: Vec<(usize, &ChartSeries)> = data
        .series
        .iter()
        .enumerate()
        .filter(|(idx, _)| is_series_visible(*idx))
        .collect();

    draw_legend_with_state(
        bounds,
        scene,
        window,
        style,
        data.series.iter().map(|entry| entry.name.clone()),
        data.series
            .iter()
            .enumerate()
            .map(|(index, _)| style.palette[index % MAX_SERIES]),
        hidden,
        input.hovered_legend,
    );
    if let Some(label) = &config.y_label {
        push_text(
            &mut scene.texts,
            label.clone(),
            point(bounds.left() + px(4.0), bounds.top() + px(2.0)),
            &style.axis_text,
            window,
        );
    }

    let count = data.labels.len().max(
        data.series
            .iter()
            .map(|entry| entry.values.len())
            .max()
            .unwrap_or(0),
    );
    let mut raw_min = f64::INFINITY;
    let mut raw_max = f64::NEG_INFINITY;
    if config.stacked && matches!(config.kind, ChartKind::Bar) {
        // Stacked bars reach category totals, not individual values.
        for index in 0..count {
            let mut positive = 0.0_f64;
            let mut negative = 0.0_f64;
            let mut any = false;
            for &(_, entry) in &visible_series {
                match entry.values.get(index).copied().flatten() {
                    Some(value) if value >= 0.0 => {
                        positive += value;
                        any = true;
                    }
                    Some(value) => {
                        negative += value;
                        any = true;
                    }
                    None => {}
                }
            }
            if any {
                raw_min = raw_min.min(negative);
                raw_max = raw_max.max(positive);
            }
        }
    } else {
        for &(_, entry) in &visible_series {
            for value in entry.values.iter().flatten() {
                raw_min = raw_min.min(*value);
                raw_max = raw_max.max(*value);
            }
        }
    }
    let has_values = raw_min.is_finite() && raw_max.is_finite();
    let plot_height = (f32::from(bounds.size.height)
        - 6.0
        - y_label_height
        - 18.0
        - x_label_height
        - legend_height
        - 2.0)
        .max(1.0);
    if count == 0 || !has_values {
        let empty_plot = Bounds::new(
            point(
                bounds.left() + px(46.0),
                bounds.top() + px(6.0 + y_label_height),
            ),
            size(
                px((f32::from(bounds.size.width) - 58.0).max(1.0)),
                px(plot_height),
            ),
        );
        draw_empty_plot(empty_plot, scene, window, style, "No data yet");
        return;
    }

    let include_zero = matches!(config.kind, ChartKind::Bar | ChartKind::Area);
    let (low, high, step) = chart_axis(raw_min, raw_max, include_zero);
    let ticks = ticks_with_step(low, high, step);

    let shaped_ticks: Vec<(f64, Option<SceneText>)> = ticks
        .iter()
        .map(|tick| {
            let text = format_tick_label(*tick);
            (
                *tick,
                shape_line(SharedString::from(text), &style.axis_text, window),
            )
        })
        .collect();
    let max_tick_width = shaped_ticks
        .iter()
        .filter_map(|(_, shaped)| shaped.as_ref().map(|t| f32::from(t.line.width)))
        .fold(0.0_f32, f32::max);
    let left_margin = (max_tick_width + 16.0).clamp(42.0, 84.0);
    let right_margin = 12.0;
    let plot = Bounds::new(
        point(
            bounds.left() + px(left_margin),
            bounds.top() + px(6.0 + y_label_height),
        ),
        size(
            px((f32::from(bounds.size.width) - left_margin - right_margin).max(1.0)),
            px(plot_height),
        ),
    );

    if let Some(label) = &config.x_label {
        let line = shape_line(label.clone(), &style.axis_text, window);
        if let Some(scene_text) = line {
            let width = scene_text.line.width;
            let origin = point(
                bounds.left() + (bounds.size.width - width) * 0.5,
                plot.bottom() + px(18.0),
            );
            scene.texts.push(SceneText {
                origin,
                ..scene_text
            });
        }
    }

    for (tick, shaped) in shaped_ticks {
        let y = value_y(
            tick,
            low,
            high,
            f32::from(plot.top()),
            f32::from(plot.size.height),
        );
        let y = y.round() + 0.5;
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(point(plot.left(), px(y)), size(plot.size.width, px(1.0))),
            radius: px(0.0),
            fill: style.grid,
            border: None,
        }));
        if let Some(scene_text) = shaped {
            let origin = point(
                plot.left() - px(8.0) - scene_text.line.width,
                px(y) - scene_text.line_height * 0.5,
            );
            scene.texts.push(SceneText {
                origin,
                ..scene_text
            });
        }
    }

    let slot_width: f32 = plot.size.width.into();
    let slot = slot_width / count as f32;
    let max_labels = (slot_width / 54.0).floor().max(1.0) as usize;
    let label_step = count.div_ceil(max_labels).max(1);
    let label_chars = (slot / 7.0).floor().clamp(3.0, 16.0) as usize;
    for index in (0..count).step_by(label_step) {
        let Some(label) = data.labels.get(index) else {
            continue;
        };
        if label.is_empty() {
            continue;
        }
        let text = truncate_label(label, label_chars);
        if let Some(scene_text) = shape_line(text, &style.axis_text, window) {
            let center = category_x(index, count, f32::from(plot.left()), slot_width);
            let label_width = f32::from(scene_text.line.width);
            let left = f32::from(plot.left());
            let upper = (f32::from(plot.right()) - label_width).max(left);
            let x = (center - label_width * 0.5).clamp(left, upper);
            let origin = point(px(x), plot.bottom() + px(4.0));
            scene.texts.push(SceneText {
                origin,
                ..scene_text
            });
        }
    }

    if let Some(ref_val) = config.reference_line
        && ref_val >= low
        && ref_val <= high
    {
        let y = value_y(
            ref_val,
            low,
            high,
            f32::from(plot.top()),
            f32::from(plot.size.height),
        )
        .round()
            + 0.5;
        let mut dashed = PathBuilder::stroke(px(1.0)).dash_array(&[px(4.0), px(4.0)]);
        dashed.move_to(point(plot.left(), px(y)));
        dashed.line_to(point(plot.right(), px(y)));
        if let Ok(path) = dashed.build() {
            scene.items.push(SceneItem::Path {
                path,
                color: style.axis.into(),
            });
        }
        if let Some(label) = shape_line(format_tick_label(ref_val), &style.axis_text, window) {
            let origin = point(
                plot.right() - label.line.width - px(4.0),
                px(y) - label.line_height - px(2.0),
            );
            scene.texts.push(SceneText { origin, ..label });
        }
    }

    let hovered = input.hovered.filter(|index| *index < count);
    let hovered_legend = input
        .hovered_legend
        .filter(|index| *index < data.series.len() && is_series_visible(*index));

    if matches!(config.kind, ChartKind::Bar)
        && let Some(hovered) = hovered
    {
        let center = category_x(hovered, count, f32::from(plot.left()), slot_width);
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(
                point(px(center - slot * 0.5), plot.top()),
                size(px(slot), plot.size.height),
            ),
            radius: px(4.0),
            fill: style.grid.opacity(0.45),
            border: None,
        }));
    }

    if input.reveal_progress < 0.999 {
        let bleed = 4.0;
        let reveal_w =
            (f32::from(plot.size.width) + bleed * 2.0) * input.reveal_progress.clamp(0.0, 1.0);
        scene.reveal_bounds = Some(Bounds::new(
            point(plot.left() - px(bleed), plot.top() - px(bleed)),
            size(px(reveal_w), plot.size.height + px(bleed * 2.0)),
        ));
    }

    match config.kind {
        ChartKind::Bar => draw_bars(
            scene,
            &visible_series,
            plot,
            low,
            high,
            count,
            config.stacked,
            hovered,
            hovered_legend,
            style,
        ),
        ChartKind::Line | ChartKind::Area => {
            let is_area = matches!(config.kind, ChartKind::Area);
            draw_lines(
                scene,
                &visible_series,
                plot,
                low,
                high,
                count,
                is_area,
                config.line_variant,
                config.show_points,
                hovered_legend,
                style,
            );
        }
        ChartKind::Pie | ChartKind::Donut => {}
    }

    if let Some(hovered) = hovered {
        let center = category_x(hovered, count, f32::from(plot.left()), slot_width);
        if matches!(config.kind, ChartKind::Line | ChartKind::Area) {
            let x = px(center).round() + px(0.5);
            let mut crosshair = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(3.0)]);
            crosshair.move_to(point(x, plot.top()));
            crosshair.line_to(point(x, plot.bottom()));
            if let Ok(path) = crosshair.build() {
                scene.overlay_items.push(SceneItem::Path {
                    path,
                    color: style.axis.into(),
                });
            }
            let top = f32::from(plot.top());
            let height = f32::from(plot.size.height);
            for &(series_index, entry) in &visible_series {
                let Some(value) = entry.values.get(hovered).copied().flatten() else {
                    continue;
                };
                let y = value_y(value, low, high, top, height);
                let color = style.palette[series_index % MAX_SERIES];
                scene.overlay_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(
                        point(px(center - 10.0), px(y - 10.0)),
                        size(px(20.0), px(20.0)),
                    ),
                    radius: px(10.0),
                    fill: color.opacity(0.20),
                    border: None,
                }));
                scene.overlay_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(
                        point(px(center - 4.0), px(y - 4.0)),
                        size(px(8.0), px(8.0)),
                    ),
                    radius: px(4.0),
                    fill: color,
                    border: Some(style.surface),
                }));
            }
        }

        let title = data
            .labels
            .get(hovered)
            .cloned()
            .unwrap_or_else(|| SharedString::from((hovered + 1).to_string()));
        let rows: Vec<TooltipRow> = visible_series
            .iter()
            .filter_map(|&(series_index, entry)| {
                let value = entry.values.get(hovered).copied().flatten()?;
                Some(TooltipRow {
                    swatch: Some(style.palette[series_index % MAX_SERIES]),
                    label: entry.name.clone(),
                    value: SharedString::from(format_tick_label(value)),
                })
            })
            .collect();
        if !rows.is_empty() {
            push_tooltip(
                scene,
                window,
                style,
                title,
                &rows,
                point(px(center) + px(14.0), plot.top() + px(6.0)),
                bounds,
            );
        }
    }

    scene.hit = Some(HitRegion::Category { plot, count });
}

#[allow(clippy::too_many_arguments)]
fn draw_bars(
    scene: &mut ChartScene,
    visible_series: &[(usize, &ChartSeries)],
    plot: Bounds<Pixels>,
    low: f64,
    high: f64,
    count: usize,
    stacked: bool,
    hovered_category: Option<usize>,
    hovered_legend: Option<usize>,
    style: &ChartStyle,
) {
    let width: f32 = plot.size.width.into();
    let slot = width / count.max(1) as f32;
    let baseline = value_y(
        0.0,
        low,
        high,
        f32::from(plot.top()),
        f32::from(plot.size.height),
    );
    let series_count = visible_series.len().max(1);
    let band = slot * 0.70;
    let bar_width = band.clamp(2.0, 20.0);

    if stacked {
        for index in 0..count {
            let center = category_x(index, count, f32::from(plot.left()), width);
            let cat_dim = if hovered_category.is_some() && hovered_category != Some(index) {
                0.55
            } else {
                1.0
            };
            let last_pos = visible_series
                .iter()
                .rev()
                .find(|(_, e)| {
                    e.values
                        .get(index)
                        .copied()
                        .flatten()
                        .is_some_and(|v| v > 0.0)
                })
                .map(|&(i, _)| i);
            let last_neg = visible_series
                .iter()
                .rev()
                .find(|(_, e)| {
                    e.values
                        .get(index)
                        .copied()
                        .flatten()
                        .is_some_and(|v| v < 0.0)
                })
                .map(|&(i, _)| i);
            let mut positive = 0.0_f64;
            let mut negative = 0.0_f64;
            for &(series_index, entry) in visible_series {
                let Some(value) = entry.values.get(index).copied().flatten() else {
                    continue;
                };
                let (from, to, is_outer_cap) = if value >= 0.0 {
                    let from = positive;
                    positive += value;
                    (from, positive, last_pos == Some(series_index))
                } else {
                    let from = negative;
                    negative += value;
                    (from, negative, last_neg == Some(series_index))
                };
                let y_from = value_y(
                    from,
                    low,
                    high,
                    f32::from(plot.top()),
                    f32::from(plot.size.height),
                );
                let y_to = value_y(
                    to,
                    low,
                    high,
                    f32::from(plot.top()),
                    f32::from(plot.size.height),
                );
                let top = y_from.min(y_to);
                let height = (y_from - y_to).abs().max(1.0);
                let series_dim = if hovered_legend.is_some() && hovered_legend != Some(series_index)
                {
                    0.28
                } else {
                    1.0
                };
                scene.series_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(
                        point(px(center - bar_width * 0.5), px(top)),
                        size(px(bar_width), px(height)),
                    ),
                    radius: if is_outer_cap { px(2.0) } else { px(0.0) },
                    fill: style.palette[series_index % MAX_SERIES].opacity(cat_dim * series_dim),
                    border: None,
                }));
            }
        }
    } else {
        let gap = if series_count > 1 { 4.0 } else { 0.0 };
        let available = (band - gap * (series_count - 1) as f32).max(series_count as f32);
        let single = (available / series_count as f32).clamp(2.0, 20.0);
        let cluster_width = single * series_count as f32 + gap * (series_count - 1) as f32;
        for index in 0..count {
            let center = category_x(index, count, f32::from(plot.left()), width);
            let group_left = center - cluster_width * 0.5;
            let cat_dim = if hovered_category.is_some() && hovered_category != Some(index) {
                0.55
            } else {
                1.0
            };
            for (slot_idx, &(series_index, entry)) in visible_series.iter().enumerate() {
                let Some(value) = entry.values.get(index).copied().flatten() else {
                    continue;
                };
                let y = value_y(
                    value,
                    low,
                    high,
                    f32::from(plot.top()),
                    f32::from(plot.size.height),
                );
                let top = y.min(baseline);
                let height = (y - baseline).abs().max(1.0);
                let x = group_left + (single + gap) * slot_idx as f32;
                let series_dim = if hovered_legend.is_some() && hovered_legend != Some(series_index)
                {
                    0.28
                } else {
                    1.0
                };
                scene.series_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(point(px(x), px(top)), size(px(single), px(height))),
                    radius: px(2.0),
                    fill: style.palette[series_index % MAX_SERIES].opacity(cat_dim * series_dim),
                    border: None,
                }));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_lines(
    scene: &mut ChartScene,
    visible_series: &[(usize, &ChartSeries)],
    plot: Bounds<Pixels>,
    low: f64,
    high: f64,
    count: usize,
    is_area: bool,
    variant: LineVariant,
    show_points: bool,
    hovered_legend: Option<usize>,
    style: &ChartStyle,
) {
    let width: f32 = plot.size.width.into();
    let top: f32 = plot.top().into();
    let height: f32 = plot.size.height.into();
    let plot_left: f32 = plot.left().into();
    let area_baseline = px(value_y(0.0_f64.clamp(low, high), low, high, top, height));

    for &(series_index, entry) in visible_series {
        let series_dim = if hovered_legend.is_some() && hovered_legend != Some(series_index) {
            0.25
        } else {
            1.0
        };
        let color = style.palette[series_index % MAX_SERIES].opacity(series_dim);
        let mut segment: Vec<(f32, f32)> = Vec::new();
        let mut lone_points: Vec<(f32, f32)> = Vec::new();
        for index in 0..count {
            match entry.values.get(index).copied().flatten() {
                Some(value) => {
                    let x = category_x(index, count, plot_left, width);
                    let y = value_y(value, low, high, top, height);
                    segment.push((x, y));
                }
                None => {
                    if segment.len() == 1 {
                        lone_points.push(segment[0]);
                    }
                    paint_line_segment(
                        scene,
                        &segment,
                        color,
                        series_index,
                        is_area,
                        variant,
                        area_baseline,
                    );
                    segment.clear();
                }
            }
        }
        if segment.len() == 1 {
            lone_points.push(segment[0]);
        }
        paint_line_segment(
            scene,
            &segment,
            color,
            series_index,
            is_area,
            variant,
            area_baseline,
        );

        if show_points || visible_series.len() == 1 {
            for index in 0..count {
                let Some(value) = entry.values.get(index).copied().flatten() else {
                    continue;
                };
                let x = category_x(index, count, plot_left, width);
                let y = value_y(value, low, high, top, height);
                scene.series_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(point(px(x - 2.5), px(y - 2.5)), size(px(5.0), px(5.0))),
                    radius: px(2.5),
                    fill: color,
                    border: None,
                }));
            }
        } else {
            for (x, y) in lone_points {
                scene.series_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(point(px(x - 3.0), px(y - 3.0)), size(px(6.0), px(6.0))),
                    radius: px(3.0),
                    fill: color,
                    border: None,
                }));
            }
        }
    }
}

fn paint_line_segment(
    scene: &mut ChartScene,
    raw_points: &[(f32, f32)],
    color: Hsla,
    series_index: usize,
    is_area: bool,
    variant: LineVariant,
    baseline_y: Pixels,
) {
    if raw_points.len() < 2 {
        return;
    }
    let expanded = interpolate_line_points(raw_points, variant);
    let points: Vec<Point<Pixels>> = expanded
        .into_iter()
        .map(|(x, y)| point(px(x), px(y)))
        .collect();
    if is_area {
        let mut fill = PathBuilder::fill();
        fill.move_to(point(points[0].x, baseline_y));
        for pt in &points {
            fill.line_to(*pt);
        }
        fill.line_to(point(points[points.len() - 1].x, baseline_y));
        fill.close();
        if let Ok(path) = fill.build() {
            scene.series_items.push(SceneItem::Path {
                path,
                color: linear_gradient(
                    180.0,
                    linear_color_stop(color.opacity(0.20), 0.0),
                    linear_color_stop(color.opacity(0.02), 1.0),
                )
                .color_space(ColorSpace::Oklab),
            });
        }
    }

    let mut stroke = PathBuilder::stroke(px(2.0));
    let dashes: &[Pixels] = match series_index % 4 {
        0 => &[],
        1 => &[px(6.0), px(4.0)],
        2 => &[px(2.0), px(3.0)],
        _ => &[px(6.0), px(3.0), px(2.0), px(3.0)],
    };
    if !dashes.is_empty() {
        stroke = stroke.dash_array(dashes);
    }
    stroke.move_to(points[0]);
    for pt in &points[1..] {
        stroke.line_to(*pt);
    }
    if let Ok(path) = stroke.build() {
        scene.series_items.push(SceneItem::Path {
            path,
            color: color.into(),
        });
    }
}

fn build_pie_scene(input: &SceneInput<'_>, window: &mut Window, scene: &mut ChartScene) {
    let bounds = input.bounds;
    let pie = input.pie;
    let style = input.style;
    let config = input.config;

    if f32::from(bounds.size.width) < 8.0 || f32::from(bounds.size.height) < 8.0 {
        return;
    }

    let width = f32::from(bounds.size.width);
    let legend_width = (width * 0.38)
        .clamp(110.0, 220.0)
        .min((width - 80.0).max(0.0));
    let plot = Bounds::new(
        point(bounds.left() + px(4.0), bounds.top() + px(4.0)),
        size(
            px((width - legend_width - 12.0).max(1.0)),
            px((f32::from(bounds.size.height) - 8.0).max(1.0)),
        ),
    );

    let hidden = input.hidden;
    let visible_indices: Vec<usize> = (0..pie.slices.len())
        .filter(|&i| !hidden.get(i).copied().unwrap_or(false))
        .collect();
    let visible_values: Vec<f64> = visible_indices
        .iter()
        .map(|&i| pie.slices[i].value)
        .collect();
    let visible_fractions = slice_fractions(&visible_values);
    let mut full_fractions = vec![0.0_f32; pie.slices.len()];
    for (&orig_idx, &frac) in visible_indices.iter().zip(visible_fractions.iter()) {
        full_fractions[orig_idx] = frac;
    }

    if visible_fractions.is_empty() {
        let center = plot.center();
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(
                point(center.x - px(36.0), center.y - px(36.0)),
                size(px(72.0), px(72.0)),
            ),
            radius: px(36.0),
            fill: style.grid,
            border: None,
        }));
        push_centered_text(scene, window, "No data yet", center, &style.axis_text);
        draw_pie_legend(
            scene,
            window,
            style,
            bounds,
            point(
                bounds.left() + px((width - legend_width).max(0.0) + 8.0),
                bounds.top(),
            ),
            (legend_width - 16.0).max(1.0),
            pie,
            &full_fractions,
            hidden,
            input.hovered_legend,
        );
        return;
    }

    let plot_w = f32::from(plot.size.width).max(8.0);
    let plot_h = f32::from(plot.size.height).max(8.0);
    let (radius, center, start_angle, total_sweep) = if config.semi_circular {
        let r = (plot_w * 0.5 - 4.0).min(plot_h - 16.0).max(4.0);
        let c = point(plot.center().x, plot.center().y + px(r * 0.45));
        (r, c, PI, PI)
    } else {
        let r = (plot_w.min(plot_h) * 0.5 - 4.0).max(4.0);
        (r, plot.center(), -PI / 2.0, TAU)
    };
    let hovered = input
        .hovered
        .or(input.hovered_legend)
        .filter(|index| *index < pie.slices.len() && full_fractions[*index] > 0.0);
    let donut = matches!(config.kind, ChartKind::Donut);
    let inner_radius = if donut { radius * 0.80 } else { 0.0 };
    let hole_radius = if donut { inner_radius * 0.30 } else { 0.0 };

    let mut hit_slices: Vec<(usize, f32)> = Vec::with_capacity(visible_indices.len());
    let mut visible_sweeps: Vec<f32> = Vec::with_capacity(visible_indices.len());
    let mut angle = start_angle;
    for (&index, &frac) in visible_indices.iter().zip(visible_fractions.iter()) {
        let sweep = frac * total_sweep;
        hit_slices.push((index, frac));
        visible_sweeps.push(frac);
        if sweep <= 0.0 {
            angle += sweep;
            continue;
        }
        let is_hovered = hovered == Some(index);
        let dim_others = hovered.is_some() && !is_hovered;
        let base_color = style.palette[index % MAX_SERIES];
        let slice_color = if dim_others {
            base_color.opacity(0.40)
        } else {
            base_color
        };
        let expand = if is_hovered { 4.0 } else { 0.0 };
        let outer = radius + expand;
        let inner = if donut {
            (inner_radius - expand).max(hole_radius)
        } else {
            0.0
        };

        if donut {
            let track_color = if is_hovered {
                base_color.opacity(0.22)
            } else if dim_others {
                style.track.opacity(0.55)
            } else {
                style.track
            };
            if !config.semi_circular && sweep >= TAU - 1e-4 {
                if let Some(path) = ring_path(center, inner, hole_radius) {
                    scene.items.push(SceneItem::Path {
                        path,
                        color: track_color.into(),
                    });
                }
            } else if let Some(path) = wedge_path(center, inner, hole_radius, angle, sweep) {
                scene.items.push(SceneItem::Path {
                    path,
                    color: track_color.into(),
                });
            }
        }

        if !config.semi_circular && sweep >= TAU - 1e-4 {
            if inner > 0.0 {
                if let Some(path) = ring_path(center, outer, inner) {
                    scene.items.push(SceneItem::Path {
                        path,
                        color: slice_color.into(),
                    });
                }
            } else {
                scene.items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(
                        point(center.x - px(outer), center.y - px(outer)),
                        size(px(outer * 2.0), px(outer * 2.0)),
                    ),
                    radius: px(outer),
                    fill: slice_color,
                    border: None,
                }));
            }
        } else if let Some(path) = wedge_path(center, outer, inner, angle, sweep) {
            scene.items.push(SceneItem::Path {
                path,
                color: slice_color.into(),
            });
        }

        if donut
            && is_hovered
            && let Some(path) =
                wedge_path(center, inner, (inner - 2.0).max(hole_radius), angle, sweep)
        {
            scene.items.push(SceneItem::Path {
                path,
                color: base_color.opacity(0.55).into(),
            });
        }

        angle += sweep;
    }

    draw_pie_separators(
        scene,
        center,
        radius,
        if donut { hole_radius } else { 0.0 },
        start_angle,
        total_sweep,
        config.semi_circular,
        &visible_sweeps,
        style,
    );

    draw_pie_legend(
        scene,
        window,
        style,
        bounds,
        point(
            bounds.left() + px((width - legend_width).max(0.0) + 8.0),
            bounds.top(),
        ),
        (legend_width - 16.0).max(1.0),
        pie,
        &full_fractions,
        hidden,
        input.hovered_legend,
    );

    if let Some(index) = hovered {
        let slice = &pie.slices[index];
        let percent = full_fractions[index] * 100.0;
        let title = slice.label.clone();
        let rows = vec![TooltipRow {
            swatch: Some(style.palette[index % MAX_SERIES]),
            label: SharedString::from(format!("{percent:.1}%")),
            value: SharedString::from(format_tick_label(slice.value)),
        }];
        let anchor = point(plot.right() - px(120.0), plot.top() + px(8.0));
        push_tooltip(scene, window, style, title, &rows, anchor, bounds);
    }

    scene.hit = Some(HitRegion::Pie {
        center,
        radius: px(radius),
        inner_radius: px(hole_radius),
        start: start_angle,
        total_sweep,
        slices: hit_slices,
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_pie_legend(
    scene: &mut ChartScene,
    window: &mut Window,
    style: &ChartStyle,
    bounds: Bounds<Pixels>,
    anchor: Point<Pixels>,
    width: f32,
    pie: &PieData,
    fractions: &[f32],
    hidden: &[bool],
    hovered_legend: Option<usize>,
) {
    if width < 80.0 || pie.slices.is_empty() {
        return;
    }
    scene.legend_count = pie.slices.len();
    let row = 28.0;
    let total_height = row * pie.slices.len() as f32;
    let start_y =
        (f32::from(bounds.center().y) - total_height * 0.5).max(f32::from(bounds.top()) + 4.0);
    let left = f32::from(anchor.x);
    let right = left + width;
    for (index, slice) in pie.slices.iter().enumerate() {
        let row_center = start_y + row * (index as f32 + 0.5);
        if row_center > f32::from(bounds.bottom()) - 8.0 {
            break;
        }
        let is_hidden = hidden.get(index).copied().unwrap_or(false);
        let is_hovered = hovered_legend == Some(index);
        let row_bounds = Bounds::new(
            point(px(left - 4.0), px(row_center - row * 0.5)),
            size(px(width + 8.0), px(row)),
        );
        if is_hovered {
            scene.items.push(SceneItem::Quad(SceneQuad {
                bounds: row_bounds,
                radius: px(4.0),
                fill: style.grid.opacity(0.45),
                border: None,
            }));
        }
        scene.legend_hits.push(LegendHit {
            index,
            bounds: row_bounds,
        });

        let percent = if is_hidden {
            "—".to_owned()
        } else {
            format!(
                "{:.1}%",
                fractions.get(index).copied().unwrap_or(0.0) * 100.0
            )
        };
        let mut text_style = style.axis_text.clone();
        if is_hidden {
            text_style.color = text_style.color.opacity(0.45);
        }
        let percent_text = shape_line(SharedString::from(percent), &text_style, window);
        let percent_width = percent_text
            .as_ref()
            .map(|text| f32::from(text.line.width))
            .unwrap_or(0.0);
        let label_space = (width - 16.0 - percent_width - 12.0).max(12.0);
        let max_chars = (label_space / 6.5).floor().clamp(3.0, 20.0) as usize;
        let label_text = shape_line(
            SharedString::from(truncate_label(&slice.label, max_chars)),
            &text_style,
            window,
        );
        let line_height = label_text
            .as_ref()
            .map(|text| f32::from(text.line_height))
            .unwrap_or(14.0);
        let y = row_center - line_height * 0.5;
        let base_color = style.palette[index % MAX_SERIES];
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(
                point(px(left), px(row_center - 4.5)),
                size(px(9.0), px(9.0)),
            ),
            radius: px(2.0),
            fill: if is_hidden {
                base_color.opacity(0.20)
            } else {
                base_color
            },
            border: is_hidden.then_some(base_color.opacity(0.55)),
        }));
        if let Some(scene_text) = label_text {
            scene.texts.push(SceneText {
                origin: point(px(left + 16.0), px(y)),
                ..scene_text
            });
        }
        if let Some(scene_text) = percent_text {
            let text_width = f32::from(scene_text.line.width);
            scene.texts.push(SceneText {
                origin: point(px(right - text_width), px(y)),
                ..scene_text
            });
        }
    }
}

pub(crate) fn ring_path(center: Point<Pixels>, outer: f32, inner: f32) -> Option<Path<Pixels>> {
    let top = point(center.x, center.y - px(outer));
    let bottom = point(center.x, center.y + px(outer));
    let inner_top = point(center.x, center.y - px(inner));
    let inner_bottom = point(center.x, center.y + px(inner));
    let mut builder = PathBuilder::fill();
    builder.move_to(top);
    builder.arc_to(point(px(outer), px(outer)), px(0.0), false, true, bottom);
    builder.arc_to(point(px(outer), px(outer)), px(0.0), false, true, top);
    builder.close();
    builder.move_to(inner_top);
    builder.arc_to(
        point(px(inner), px(inner)),
        px(0.0),
        false,
        false,
        inner_bottom,
    );
    builder.arc_to(
        point(px(inner), px(inner)),
        px(0.0),
        false,
        false,
        inner_top,
    );
    builder.close();
    builder.build().ok()
}

pub(crate) fn wedge_path(
    center: Point<Pixels>,
    outer: f32,
    inner: f32,
    start: f32,
    sweep: f32,
) -> Option<Path<Pixels>> {
    let end = start + sweep;
    let outer_start = point(
        center.x + px(outer * start.cos()),
        center.y + px(outer * start.sin()),
    );
    let outer_end = point(
        center.x + px(outer * end.cos()),
        center.y + px(outer * end.sin()),
    );
    let mut builder = PathBuilder::fill();
    builder.move_to(outer_start);
    builder.arc_to(
        point(px(outer), px(outer)),
        px(0.0),
        sweep > PI,
        true,
        outer_end,
    );
    if inner > 0.0 {
        let inner_end = point(
            center.x + px(inner * end.cos()),
            center.y + px(inner * end.sin()),
        );
        let inner_start = point(
            center.x + px(inner * start.cos()),
            center.y + px(inner * start.sin()),
        );
        builder.line_to(inner_end);
        builder.arc_to(
            point(px(inner), px(inner)),
            px(0.0),
            sweep > PI,
            false,
            inner_start,
        );
    } else {
        builder.line_to(center);
    }
    builder.close();
    builder.build().ok()
}

#[allow(clippy::too_many_arguments)]
fn draw_pie_separators(
    scene: &mut ChartScene,
    center: Point<Pixels>,
    outer: f32,
    inner: f32,
    start: f32,
    total_sweep: f32,
    semi_circular: bool,
    fractions: &[f32],
    style: &ChartStyle,
) {
    if fractions.len() <= 1 {
        return;
    }
    let mut stroke = PathBuilder::stroke(px(2.0));
    let mut angle = start;
    if !semi_circular {
        stroke.move_to(point(
            center.x + px(inner * angle.cos()),
            center.y + px(inner * angle.sin()),
        ));
        stroke.line_to(point(
            center.x + px(outer * angle.cos()),
            center.y + px(outer * angle.sin()),
        ));
    }
    for fraction in &fractions[..fractions.len() - 1] {
        angle += fraction * total_sweep;
        stroke.move_to(point(
            center.x + px(inner * angle.cos()),
            center.y + px(inner * angle.sin()),
        ));
        stroke.line_to(point(
            center.x + px(outer * angle.cos()),
            center.y + px(outer * angle.sin()),
        ));
    }
    if let Ok(path) = stroke.build() {
        scene.items.push(SceneItem::Path {
            path,
            color: style.surface.into(),
        });
    }
}

// ---------------------------------------------------------------------------
// Scene helpers
// ---------------------------------------------------------------------------

pub(crate) fn draw_empty_plot(
    plot: Bounds<Pixels>,
    scene: &mut ChartScene,
    window: &mut Window,
    style: &ChartStyle,
    message: &str,
) {
    for quadrant in 1..=4 {
        let y = f32::from(plot.top()) + f32::from(plot.size.height) * quadrant as f32 / 5.0;
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(
                point(plot.left(), px(y.round() + 0.5)),
                size(plot.size.width, px(1.0)),
            ),
            radius: px(0.0),
            fill: style.grid,
            border: None,
        }));
    }
    push_centered_text(
        scene,
        window,
        message.to_owned(),
        plot.center(),
        &style.axis_text,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_legend_with_state(
    bounds: Bounds<Pixels>,
    scene: &mut ChartScene,
    window: &mut Window,
    style: &ChartStyle,
    labels: impl Iterator<Item = SharedString>,
    colors: impl Iterator<Item = Hsla>,
    hidden: &[bool],
    hovered_legend: Option<usize>,
) {
    let labels: Vec<SharedString> = labels.take(MAX_SERIES).collect();
    let colors: Vec<Hsla> = colors.take(MAX_SERIES).collect();
    let width = f32::from(bounds.size.width);
    if labels.is_empty() || width < 180.0 {
        return;
    }
    scene.legend_count = labels.len();
    const SWATCH: f32 = 10.0;
    const SWATCH_GAP: f32 = 6.0;
    const ITEM_GAP: f32 = 14.0;
    let fixed = labels.len() as f32 * (SWATCH + SWATCH_GAP)
        + labels.len().saturating_sub(1) as f32 * ITEM_GAP;
    let per_label = ((width - 8.0 - fixed) / labels.len() as f32).max(20.0);
    let max_chars = (per_label / 6.5).floor().clamp(3.0, 20.0) as usize;

    let mut shaped: Vec<(usize, SceneText, Hsla, bool)> = Vec::new();
    let mut total = 0.0_f32;
    for (index, (label, color)) in labels.iter().zip(colors.iter()).enumerate() {
        let is_hidden = hidden.get(index).copied().unwrap_or(false);
        let mut text_style = style.axis_text.clone();
        if is_hidden {
            text_style.color = text_style.color.opacity(0.45);
        }
        let text = truncate_label(label, max_chars);
        let Some(scene_text) = shape_line(SharedString::from(text), &text_style, window) else {
            continue;
        };
        total += SWATCH + SWATCH_GAP + f32::from(scene_text.line.width);
        if index + 1 < labels.len() {
            total += ITEM_GAP;
        }
        shaped.push((index, scene_text, *color, is_hidden));
    }
    if shaped.is_empty() {
        return;
    }
    let mut x =
        (f32::from(bounds.left()) + (width - total) * 0.5).max(f32::from(bounds.left()) + 4.0);
    let y = f32::from(bounds.bottom()) - 18.0;
    for (index, scene_text, color, is_hidden) in shaped {
        let text_width = f32::from(scene_text.line.width);
        let item_w = SWATCH + SWATCH_GAP + text_width;
        let hit_bounds = Bounds::new(
            point(px(x - 4.0), px(y - 2.0)),
            size(px(item_w + 8.0), px(18.0)),
        );
        if hovered_legend == Some(index) {
            scene.items.push(SceneItem::Quad(SceneQuad {
                bounds: hit_bounds,
                radius: px(4.0),
                fill: style.grid.opacity(0.45),
                border: None,
            }));
        }
        scene.legend_hits.push(LegendHit {
            index,
            bounds: hit_bounds,
        });
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(point(px(x), px(y + 2.0)), size(px(SWATCH), px(SWATCH))),
            radius: px(2.0),
            fill: if is_hidden {
                color.opacity(0.20)
            } else {
                color
            },
            border: is_hidden.then_some(color.opacity(0.55)),
        }));
        scene.texts.push(SceneText {
            origin: point(px(x + SWATCH + SWATCH_GAP), px(y)),
            ..scene_text
        });
        x += item_w + ITEM_GAP;
    }
}

pub(crate) fn push_centered_text(
    scene: &mut ChartScene,
    window: &mut Window,
    text: impl Into<SharedString>,
    center: Point<Pixels>,
    text_style: &TextStyle,
) {
    if let Some(scene_text) = shape_line(text.into(), text_style, window) {
        let origin = point(
            center.x - scene_text.line.width * 0.5,
            center.y - scene_text.line_height * 0.5,
        );
        scene.texts.push(SceneText {
            origin,
            ..scene_text
        });
    }
}

pub(crate) struct TooltipRow {
    pub swatch: Option<Hsla>,
    pub label: SharedString,
    pub value: SharedString,
}

/// Computes a container-clamped `(x, y, clamped_width)` for a chart tooltip
/// anchored at `(anchor_x, anchor_y)` inside `[bounds_left..bounds_right, bounds_top..bounds_bottom]`.
#[allow(clippy::too_many_arguments)]
pub fn clamp_tooltip_position(
    anchor_x: f32,
    anchor_y: f32,
    box_width: f32,
    box_height: f32,
    bounds_left: f32,
    bounds_top: f32,
    bounds_right: f32,
    bounds_bottom: f32,
    flip_gap: f32,
) -> (f32, f32, f32) {
    let margin = 4.0_f32;
    let max_w = (bounds_right - bounds_left - margin * 2.0).max(40.0);
    let clamped_w = box_width.min(max_w);

    let mut x = anchor_x;
    if x + clamped_w > bounds_right - margin {
        x = anchor_x - clamped_w - flip_gap;
    }
    let left_limit = bounds_left + margin;
    let right_limit = (bounds_right - clamped_w - margin).max(left_limit);
    x = x.clamp(left_limit, right_limit);

    let mut y = anchor_y;
    if y + box_height > bounds_bottom - margin {
        y = anchor_y - box_height - flip_gap.min(16.0);
    }
    let top_limit = bounds_top + margin;
    let bottom_limit = (bounds_bottom - box_height - margin).max(top_limit);
    y = y.clamp(top_limit, bottom_limit);

    (x, y, clamped_w)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_tooltip(
    scene: &mut ChartScene,
    window: &mut Window,
    style: &ChartStyle,
    title: SharedString,
    rows: &[TooltipRow],
    anchor: Point<Pixels>,
    bounds: Bounds<Pixels>,
) {
    const PAD_X: f32 = 10.0;
    const PAD_Y: f32 = 7.0;
    const SWATCH: f32 = 7.0;
    const SWATCH_GAP: f32 = 6.0;
    const COL_GAP: f32 = 14.0;

    let bounds_w = f32::from(bounds.size.width);
    let bounds_h = f32::from(bounds.size.height);
    if bounds_w < 48.0 || bounds_h < 32.0 {
        return;
    }

    let max_label_chars = (((bounds_w - 48.0) / 6.5).floor() as usize).clamp(4, 32);
    let shaped_title = (!title.is_empty())
        .then(|| {
            shape_line(
                SharedString::from(truncate_label(&title, max_label_chars)),
                &style.tooltip_title,
                window,
            )
        })
        .flatten();
    let mut shaped_rows: Vec<(Option<Hsla>, Option<SceneText>, Option<SceneText>)> = Vec::new();
    let mut content_width = shaped_title
        .as_ref()
        .map(|t| f32::from(t.line.width))
        .unwrap_or(0.0);
    for row in rows {
        let label = shape_line(
            SharedString::from(truncate_label(&row.label, max_label_chars)),
            &style.tooltip_label,
            window,
        );
        let value = shape_line(row.value.clone(), &style.tooltip_value, window);
        let swatch_w = if row.swatch.is_some() {
            SWATCH + SWATCH_GAP
        } else {
            0.0
        };
        let label_w = label
            .as_ref()
            .map(|t| f32::from(t.line.width))
            .unwrap_or(0.0);
        let value_w = value
            .as_ref()
            .map(|t| f32::from(t.line.width))
            .unwrap_or(0.0);
        let row_w = swatch_w
            + label_w
            + if label_w > 0.0 && value_w > 0.0 {
                COL_GAP
            } else {
                0.0
            }
            + value_w;
        content_width = content_width.max(row_w);
        shaped_rows.push((row.swatch, label, value));
    }
    if shaped_title.is_none() && shaped_rows.is_empty() {
        return;
    }
    let title_height = if shaped_title.is_some() {
        TOOLTIP_LINE_HEIGHT + 3.0
    } else {
        0.0
    };
    let raw_width = (content_width + PAD_X * 2.0).max(96.0);
    let box_height = PAD_Y * 2.0 + title_height + shaped_rows.len() as f32 * TOOLTIP_LINE_HEIGHT;
    let (x, y, box_width) = clamp_tooltip_position(
        f32::from(anchor.x),
        f32::from(anchor.y),
        raw_width,
        box_height,
        f32::from(bounds.left()),
        f32::from(bounds.top()),
        f32::from(bounds.right()),
        f32::from(bounds.bottom()),
        28.0,
    );

    scene.overlay_items.push(SceneItem::Quad(SceneQuad {
        bounds: Bounds::new(point(px(x), px(y)), size(px(box_width), px(box_height))),
        radius: style.radius,
        fill: style.menu,
        border: Some(style.border),
    }));
    let mut cursor_y = y + PAD_Y;
    if let Some(title_text) = shaped_title {
        scene.overlay_texts.push(SceneText {
            origin: point(px(x + PAD_X), px(cursor_y)),
            ..title_text
        });
        cursor_y += title_height;
    }
    for (swatch, label, value) in shaped_rows {
        let mut left_x = x + PAD_X;
        if let Some(color) = swatch {
            scene.overlay_items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(
                        px(left_x),
                        px(cursor_y + (TOOLTIP_LINE_HEIGHT - SWATCH) * 0.5 - 1.0),
                    ),
                    size(px(SWATCH), px(SWATCH)),
                ),
                radius: px(2.0),
                fill: color,
                border: None,
            }));
            left_x += SWATCH + SWATCH_GAP;
        }
        if let Some(label_text) = label {
            scene.overlay_texts.push(SceneText {
                origin: point(px(left_x), px(cursor_y)),
                ..label_text
            });
        }
        if let Some(value_text) = value {
            let value_w = f32::from(value_text.line.width);
            scene.overlay_texts.push(SceneText {
                origin: point(px(x + box_width - PAD_X - value_w), px(cursor_y)),
                ..value_text
            });
        }
        cursor_y += TOOLTIP_LINE_HEIGHT;
    }
}

pub(crate) fn truncate_label(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let mut output: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    output.push('\u{2026}');
    output
}

pub(crate) fn shape_line(
    text: impl Into<SharedString>,
    style: &TextStyle,
    window: &Window,
) -> Option<SceneText> {
    let text = sanitize_text(text.into());
    if text.is_empty() {
        return None;
    }
    let font_size = style.font_size.to_pixels(window.rem_size());
    let run = style.to_run(text.len());
    let line = window
        .text_system()
        .shape_line(text, font_size, &[run], None);
    let line_height = style.line_height_in_pixels(window.rem_size());
    Some(SceneText {
        origin: point(px(0.0), px(0.0)),
        line,
        line_height,
    })
}

/// Keeps untrusted model text on one shaped line and bounds its length.
fn sanitize_text(text: SharedString) -> SharedString {
    let needs_clean = text.chars().any(char::is_control) || text.chars().count() > 120;
    if !needs_clean {
        return text;
    }
    let cleaned: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(120)
        .collect();
    SharedString::from(cleaned)
}

pub(crate) fn push_text(
    texts: &mut Vec<SceneText>,
    text: impl Into<SharedString>,
    origin: Point<Pixels>,
    style: &TextStyle,
    window: &Window,
) {
    if let Some(scene_text) = shape_line(text, style, window) {
        texts.push(SceneText {
            origin,
            ..scene_text
        });
    }
}

pub(crate) fn paint_items(items: &[SceneItem], window: &mut Window) {
    for item in items {
        match item {
            SceneItem::Quad(item) => {
                let border_width = if item.border.is_some() {
                    px(1.0)
                } else {
                    px(0.0)
                };
                window.paint_quad(quad(
                    item.bounds,
                    item.radius,
                    item.fill,
                    border_width,
                    item.border.unwrap_or_else(transparent_black),
                    BorderStyle::default(),
                ));
            }
            SceneItem::Path { path, color } => {
                window.paint_path(path.clone(), *color);
            }
        }
    }
}

pub(crate) fn paint_scene(scene: &ChartScene, window: &mut Window, cx: &mut App) {
    paint_items(&scene.items, window);
    if let Some(bounds) = scene.reveal_bounds {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_items(&scene.series_items, window);
        });
    } else {
        paint_items(&scene.series_items, window);
    }
    for text in &scene.texts {
        let _ = text.line.paint(text.origin, text.line_height, window, cx);
    }
    paint_items(&scene.overlay_items, window);
    for text in &scene.overlay_texts {
        let _ = text.line.paint(text.origin, text.line_height, window, cx);
    }
}

pub(crate) fn register_chart_pointer_events<F>(
    legend_hits: &[LegendHit],
    legend_count: usize,
    hit_fn: F,
    hover: &Entity<ChartHover>,
    view: &WeakEntity<openui_gpui::OpenUiView>,
    enabled: bool,
    window: &mut Window,
) where
    F: Fn(Point<Pixels>) -> Option<usize> + 'static,
{
    if !enabled {
        return;
    }
    let legend_hits_move = legend_hits.to_vec();
    let legend_hits_click = legend_hits.to_vec();
    let hover_move = hover.clone();
    let view_move = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, _phase, _window, cx| {
        let next_legend = legend_index_at(&legend_hits_move, event.position);
        let next_index = if next_legend.is_some() {
            None
        } else {
            hit_fn(event.position)
        };
        let changed = {
            let current = hover_move.read(cx);
            current.index != next_index || current.hovered_legend != next_legend
        };
        if !changed {
            return;
        }
        hover_move.update(cx, |state, _cx| {
            state.index = next_index;
            state.hovered_legend = next_legend;
        });
        let _ = view_move.update(cx, |_view, cx| cx.notify());
    });

    if !legend_hits_click.is_empty() && legend_count > 1 {
        let hover_click = hover.clone();
        let view_click = view.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _window, cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            let Some(legend_idx) = legend_index_at(&legend_hits_click, event.position) else {
                return;
            };
            let toggled = hover_click.update(cx, |state, _cx| {
                state.toggle_hidden(legend_idx, legend_count)
            });
            if toggled {
                let _ = view_click.update(cx, |_view, cx| cx.notify());
            }
        });
    }
}

fn register_hover(
    scene: &ChartScene,
    hover: &Entity<ChartHover>,
    view: &WeakEntity<openui_gpui::OpenUiView>,
    enabled: bool,
    window: &mut Window,
    _cx: &mut App,
) {
    let region = scene.hit.clone();
    register_chart_pointer_events(
        &scene.legend_hits,
        scene.legend_count,
        move |position| region.as_ref().and_then(|r| r.index_at(position)),
        hover,
        view,
        enabled,
        window,
    );
}

// ---------------------------------------------------------------------------
// Component specs
// ---------------------------------------------------------------------------

fn series_spec() -> ComponentSpec {
    let mut category = TypedProp::new("category", typed_schema("string"), "string");
    category.description = Some("Series name; `name` is accepted as an alias".to_owned());
    let mut values = TypedProp::new(
        "values",
        array_of(any_of(vec![typed_schema("number"), typed_schema("null")])),
        "(number | null)[]",
    );
    values.description = Some("One value per label; null is a gap".to_owned());
    let mut name = optional(TypedProp::new("name", typed_schema("string"), "string"));
    name.description = Some("Alias for `category`".to_owned());
    ComponentSpec::new(
        "Series",
        Some("One data series; use null for a missing value".to_owned()),
        vec![category, values, name],
    )
}

fn slice_spec() -> ComponentSpec {
    let mut category = TypedProp::new("category", typed_schema("string"), "string");
    category.description = Some("Slice label; `label` is accepted as an alias".to_owned());
    let mut value = TypedProp::new("value", typed_schema("number"), "number");
    value.description = Some("Non-negative slice value".to_owned());
    ComponentSpec::new(
        "Slice",
        Some("One pie or donut slice with a label and numeric value".to_owned()),
        vec![category, value],
    )
}

fn point_spec() -> ComponentSpec {
    let x = TypedProp::new("x", typed_schema("number"), "number");
    let y = TypedProp::new("y", typed_schema("number"), "number");
    let mut z = optional(TypedProp::new("z", typed_schema("number"), "number"));
    z.description = Some("Optional size value".to_owned());
    ComponentSpec::new(
        "Point",
        Some("A data point with numeric coordinates".to_owned()),
        vec![x, y, z],
    )
}

fn bar_spec() -> ComponentSpec {
    let mut props = chart_base_props();
    props.push(variant_prop(
        &["grouped", "stacked"],
        "\"grouped\" | \"stacked\"",
        "Grouped (default) or stacked bars",
    ));
    props.extend(chart_tail_props());
    ComponentSpec::new(
        "BarChart",
        Some(
            "Vertical bars; compare values across categories with one or more series. \
             `variant: \"stacked\"` is equivalent to `stacked: true`."
                .to_owned(),
        ),
        props,
    )
}

fn line_spec() -> ComponentSpec {
    let mut props = chart_base_props();
    props.push(variant_prop(
        &["linear", "natural", "step"],
        "\"linear\" | \"natural\" | \"step\"",
        "Line interpolation: linear (default), natural (smooth curve), or step",
    ));
    props.extend(chart_tail_props());
    ComponentSpec::new(
        "LineChart",
        Some("Lines over categories; use for trends and continuous data over time".to_owned()),
        props,
    )
}

fn area_spec() -> ComponentSpec {
    let mut props = chart_base_props();
    props.push(variant_prop(
        &["linear", "natural", "step"],
        "\"linear\" | \"natural\" | \"step\"",
        "Area interpolation: linear (default), natural (smooth curve), or step",
    ));
    props.extend(chart_tail_props());
    ComponentSpec::new(
        "AreaChart",
        Some(
            "Filled area under lines; use for cumulative totals or volume trends over time"
                .to_owned(),
        ),
        props,
    )
}

fn pie_spec() -> ComponentSpec {
    let mut props = vec![
        labels_prop(),
        TypedProp::new("values", array_of(typed_schema("number")), "number[]"),
    ];
    let mut variant = optional(TypedProp::new(
        "variant",
        string_enum(&["pie", "donut"]),
        "\"pie\" | \"donut\"",
    ));
    variant.description = Some("Pie (default) or donut".to_owned());
    props.push(variant);
    let mut appearance = optional(TypedProp::new(
        "appearance",
        string_enum(&["circular", "semiCircular"]),
        "\"circular\" | \"semiCircular\"",
    ));
    appearance.description = Some("Circular (default) or semiCircular arc".to_owned());
    props.push(appearance);
    ComponentSpec::new(
        "PieChart",
        Some(
            "Circular slices; use plucked arrays: PieChart(data.categories, data.values)"
                .to_owned(),
        ),
        props,
    )
}

fn chart_base_props() -> Vec<TypedProp> {
    vec![
        labels_prop(),
        TypedProp::new("series", array_of(ref_schema("Series")), "Series[]"),
    ]
}

fn chart_tail_props() -> Vec<TypedProp> {
    let mut reference = optional(TypedProp::new(
        "referenceLine",
        typed_schema("number"),
        "number",
    ));
    reference.description = Some("Optional horizontal dashed target/threshold value".to_owned());
    vec![
        labels_prop_named("xLabel", "Optional x-axis title"),
        labels_prop_named("yLabel", "Optional y-axis title"),
        optional(TypedProp::new("height", typed_schema("number"), "number")),
        reference,
    ]
}

fn variant_prop(values: &[&str], signature: &str, description: &str) -> TypedProp {
    let mut variant = optional(TypedProp::new("variant", string_enum(values), signature));
    variant.description = Some(description.to_owned());
    variant
}

fn labels_prop() -> TypedProp {
    labels_prop_named("labels", "Category labels, left to right")
}

fn labels_prop_named(name: &str, description: &str) -> TypedProp {
    let mut prop = TypedProp::new(
        name,
        if name == "labels" {
            array_of(typed_schema("string"))
        } else {
            typed_schema("string")
        },
        if name == "labels" {
            "string[]"
        } else {
            "string"
        },
    );
    prop.required = name == "labels";
    prop.description = Some(description.to_owned());
    prop
}

pub(crate) fn optional(mut prop: TypedProp) -> TypedProp {
    prop.required = false;
    prop
}

pub(crate) fn string_enum(values: &[&str]) -> OrderedJson {
    choice_schema(
        &values
            .iter()
            .map(|value| OrderedJson::String((*value).to_owned()))
            .collect::<Vec<_>>(),
        false,
    )
}

pub(crate) fn ref_schema(name: &str) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(1);
    object.insert("$ref", OrderedJson::String(format!("#/$defs/{name}")));
    OrderedJson::Object(object)
}

pub(crate) fn array_of(items: OrderedJson) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(2);
    object.insert("type", OrderedJson::String("array".to_owned()));
    object.insert("items", items);
    OrderedJson::Object(object)
}

fn any_of(options: Vec<OrderedJson>) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(1);
    object.insert("anyOf", OrderedJson::Array(options));
    OrderedJson::Object(object)
}

#[cfg(test)]
mod tests {
    use super::read_series;
    use openui_gpui::{ElementNode, Value};

    #[test]
    fn series_reads_category_and_falls_back_to_name() {
        let category = Value::Element(std::sync::Arc::new(ElementNode::new(
            "Series",
            [
                ("category".to_owned(), Value::string("Revenue")),
                (
                    "values".to_owned(),
                    Value::array(vec![Value::Number(1.0), Value::Null]),
                ),
            ]
            .into_iter()
            .collect(),
        )));
        let series = read_series(&category, 0).expect("series");
        assert_eq!(series.name.as_ref(), "Revenue");
        assert_eq!(series.values, vec![Some(1.0), None]);

        let alias = Value::Element(std::sync::Arc::new(ElementNode::new(
            "Series",
            [
                ("name".to_owned(), Value::string("Alias")),
                ("values".to_owned(), Value::array(vec![Value::Number(2.0)])),
            ]
            .into_iter()
            .collect(),
        )));
        let series = read_series(&alias, 0).expect("series");
        assert_eq!(series.name.as_ref(), "Alias");
    }
}
