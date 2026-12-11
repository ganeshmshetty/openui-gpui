//! Additional GPUI canvas chart components: `HorizontalBarChart`,
//! `RadarChart`, `RadialChart`, `SingleStackedBarChart`, `ScatterChart`, and
//! `ScatterSeries`.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, App, Bounds, Hsla, Path, PathBuilder, Pixels, Point,
    SharedString, Window, canvas, div, ease_out_quint, point, px, size,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};
use openui_gpui::{ElementNode, RenderScope, Value};

use crate::components::charts::{
    ChartData, ChartHover, ChartHoverSnapshot, ChartScene, ChartSeries, ChartStyle, DEFAULT_HEIGHT,
    LegendHit, MAX_SERIES, PieData, SceneItem, SceneQuad, SceneText, TooltipRow, array_of,
    chart_axis, draw_empty_plot, draw_legend_with_state, format_tick_label, label_text,
    numeric_value, optional, paint_scene, push_centered_text, push_text, push_tooltip,
    read_chart_data, read_pie_data, ref_schema, register_chart_pointer_events, ring_path,
    shape_line, slice_fractions, string_enum, ticks_between, ticks_with_step, truncate_label,
    value_y, wedge_path,
};
use crate::props;
use crate::theme::ActiveTheme;

/// Which advanced chart kind to render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdvancedChartKind {
    HorizontalBar,
    Radar,
    Radial,
    SingleStackedBar,
    Scatter,
}

/// One numeric scatter point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterPoint {
    /// Horizontal coordinate.
    pub x: f64,
    /// Vertical coordinate.
    pub y: f64,
    /// Optional bubble/size coordinate.
    pub z: Option<f64>,
}

/// One named scatter dataset.
#[derive(Clone, Debug, PartialEq)]
pub struct ScatterDataset {
    /// Legend name.
    pub name: SharedString,
    /// Plottable points with finite `x` and `y`.
    pub points: Vec<ScatterPoint>,
}

/// Collection of scatter datasets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScatterData {
    /// Datasets in legend order.
    pub datasets: Vec<ScatterDataset>,
}

// ---------------------------------------------------------------------------
// Pure geometry & data helpers (unit tested without a window)
// ---------------------------------------------------------------------------

/// Maps a scalar `value` inside `[min, max]` to a horizontal pixel coordinate
/// inside `[left, left + width]`. Degenerate spans map to the midpoint.
pub fn value_x(value: f64, min: f64, max: f64, left: f32, width: f32) -> f32 {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() {
        return left;
    }
    let span = max - min;
    if span.abs() <= f64::EPSILON {
        return left + width * 0.5;
    }
    let fraction = ((value - min) / span).clamp(0.0, 1.0) as f32;
    left + width * fraction
}

/// Clockwise angle (in radians) for radar axis `index` out of `total`, starting
/// at 12 o'clock (`-PI / 2`).
pub fn radar_axis_angle(index: usize, total: usize) -> f32 {
    if total == 0 {
        return -PI / 2.0;
    }
    TAU * (index as f32) / (total as f32) - PI / 2.0
}

/// Splits a boolean presence mask across circular radar axes into contiguous
/// present runs. Returns `None` when every axis is present.
pub fn radar_present_runs(present: &[bool]) -> Option<Vec<Vec<usize>>> {
    let n = present.len();
    let first_missing = present.iter().position(|flag| !*flag)?;
    let mut runs = Vec::new();
    let mut run = Vec::new();
    for step in 1..=n {
        let index = (first_missing + step) % n;
        if present[index] {
            run.push(index);
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    Some(runs)
}

/// Computes `(inner_radius, outer_radius)` for concentric radial ring `index`
/// out of `count` inside `[min_radius, max_radius]`.
pub fn radial_ring_bounds(
    min_radius: f32,
    max_radius: f32,
    index: usize,
    count: usize,
    gap: f32,
) -> (f32, f32) {
    if count == 0 || max_radius <= min_radius {
        return (min_radius, min_radius);
    }
    let step = (max_radius - min_radius) / count as f32;
    let clamped_gap = gap.max(0.0).min(step * 0.45);
    let inner = min_radius + index as f32 * step + clamped_gap * 0.5;
    let outer = (min_radius + (index + 1) as f32 * step - clamped_gap * 0.5).max(inner + 1.0);
    (inner, outer)
}

/// Finds the nearest point index in `points` within `snap_radius`.
pub fn nearest_scatter_index(
    points: &[(f32, f32)],
    cursor: (f32, f32),
    snap_radius: f32,
) -> Option<usize> {
    if !cursor.0.is_finite() || !cursor.1.is_finite() || !snap_radius.is_finite() {
        return None;
    }
    let max_dist_sq = snap_radius.max(0.0) * snap_radius.max(0.0);
    let mut best_dist_sq = f32::INFINITY;
    let mut best_idx = None;
    for (index, &(px_x, px_y)) in points.iter().enumerate() {
        if !px_x.is_finite() || !px_y.is_finite() {
            continue;
        }
        let dx = cursor.0 - px_x;
        let dy = cursor.1 - px_y;
        let dist_sq = dx * dx + dy * dy;
        if dist_sq <= max_dist_sq && dist_sq < best_dist_sq {
            best_dist_sq = dist_sq;
            best_idx = Some(index);
        }
    }
    best_idx
}

/// Maps a relative cursor offset `(dx, dy)` from the radar center to the
/// closest axis index when inside `max_radius`.
pub fn radar_axis_at(dx: f32, dy: f32, max_radius: f32, count: usize) -> Option<usize> {
    if count == 0 || !dx.is_finite() || !dy.is_finite() || !max_radius.is_finite() {
        return None;
    }
    if (dx * dx + dy * dy).sqrt() > max_radius {
        return None;
    }
    let angle = (dy.atan2(dx) + PI / 2.0).rem_euclid(TAU);
    let step = TAU / count as f32;
    Some(((angle / step).round() as usize) % count)
}

/// Reads either standard `(labels, Series[])` chart data or tabular query rows
/// (`labels = column names`, `series = 2D rows`).
pub fn read_chart_data_or_tabular(element: &ElementNode) -> ChartData {
    let raw_series = props::array(&element.props, "series").unwrap_or(&[]);
    let is_tabular = raw_series
        .first()
        .is_some_and(|first| matches!(first, Value::Array(_)));
    if !is_tabular {
        return read_chart_data(element);
    }

    let raw_labels = props::array(&element.props, "labels").unwrap_or(&[]);
    let series_names: Vec<SharedString> = raw_labels
        .iter()
        .skip(1)
        .take(MAX_SERIES)
        .map(label_text)
        .collect();
    if series_names.is_empty() {
        return ChartData::default();
    }

    let mut categories = Vec::with_capacity(raw_series.len());
    let mut series_values: Vec<Vec<Option<f64>>> = vec![Vec::new(); series_names.len()];

    for row_val in raw_series {
        let Some(cells) = row_val.as_array() else {
            continue;
        };
        categories.push(cells.first().map(label_text).unwrap_or_default());
        for (series_idx, values) in series_values.iter_mut().enumerate() {
            values.push(cells.get(series_idx + 1).and_then(numeric_value));
        }
    }

    let series = series_names
        .into_iter()
        .zip(series_values)
        .map(|(name, values)| ChartSeries { name, values })
        .collect();

    ChartData {
        labels: categories,
        series,
    }
}

fn read_scatter_point(value: &Value) -> Option<ScatterPoint> {
    match value {
        Value::Element(element) if element.type_name.as_ref() == "Point" => {
            let x = props::number(&element.props, "x").filter(|v| v.is_finite())?;
            let y = props::number(&element.props, "y").filter(|v| v.is_finite())?;
            let z = props::number(&element.props, "z").filter(|v| v.is_finite());
            Some(ScatterPoint { x, y, z })
        }
        Value::Object(object) => {
            let x = object.get("x").and_then(numeric_value)?;
            let y = object.get("y").and_then(numeric_value)?;
            let z = object.get("z").and_then(numeric_value);
            Some(ScatterPoint { x, y, z })
        }
        Value::Array(items) if items.len() >= 2 => {
            let x = items.first().and_then(numeric_value)?;
            let y = items.get(1).and_then(numeric_value)?;
            let z = items.get(2).and_then(numeric_value);
            Some(ScatterPoint { x, y, z })
        }
        _ => None,
    }
}

fn read_scatter_dataset(value: &Value, index: usize) -> Option<ScatterDataset> {
    let (name, raw_points) = match value {
        Value::Element(element)
            if matches!(element.type_name.as_ref(), "ScatterSeries" | "Series") =>
        {
            let name = props::text(&element.props, "name")
                .or_else(|| props::text(&element.props, "category"))
                .or_else(|| props::text(&element.props, "label"))
                .unwrap_or_else(|| format!("Series {}", index + 1));
            let points = props::array(&element.props, "points")
                .or_else(|| props::array(&element.props, "series"))
                .or_else(|| props::array(&element.props, "data"))
                .unwrap_or(&[]);
            (name, points)
        }
        Value::Object(object) => {
            let name = object
                .get("name")
                .or_else(|| object.get("category"))
                .or_else(|| object.get("label"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Series {}", index + 1));
            let points = object
                .get("points")
                .or_else(|| object.get("series"))
                .or_else(|| object.get("data"))
                .and_then(Value::as_array)
                .unwrap_or(&[]);
            (name, points)
        }
        _ => return None,
    };
    let points = raw_points.iter().filter_map(read_scatter_point).collect();
    Some(ScatterDataset {
        name: SharedString::from(name),
        points,
    })
}

/// Reads `datasets` for `ScatterChart` (supporting `ScatterSeries` elements
/// and plain object shapes), dropping points with missing or non-finite `x`/`y`.
pub fn read_scatter_data(element: &ElementNode) -> ScatterData {
    let raw = props::array(&element.props, "datasets")
        .or_else(|| props::array(&element.props, "series"))
        .unwrap_or(&[]);
    let datasets = raw
        .iter()
        .enumerate()
        .take(MAX_SERIES)
        .filter_map(|(index, value)| read_scatter_dataset(value, index))
        .collect();
    ScatterData { datasets }
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

/// Registers `HorizontalBarChart`, `RadarChart`, `RadialChart`,
/// `SingleStackedBarChart`, `ScatterChart`, and `ScatterSeries`.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(horizontal_bar_spec(), |element, scope, window, cx| {
            render_advanced_chart(AdvancedChartKind::HorizontalBar, element, scope, window, cx)
        })
        .component_spec(radar_spec(), |element, scope, window, cx| {
            render_advanced_chart(AdvancedChartKind::Radar, element, scope, window, cx)
        })
        .component_spec(radial_spec(), |element, scope, window, cx| {
            render_advanced_chart(AdvancedChartKind::Radial, element, scope, window, cx)
        })
        .component_spec(single_stacked_bar_spec(), |element, scope, window, cx| {
            render_advanced_chart(
                AdvancedChartKind::SingleStackedBar,
                element,
                scope,
                window,
                cx,
            )
        })
        .component_spec(scatter_spec(), |element, scope, window, cx| {
            render_advanced_chart(AdvancedChartKind::Scatter, element, scope, window, cx)
        })
        .component_spec(scatter_series_spec(), |_element, _scope, _window, _cx| {
            div().into_any_element()
        })
}

// ---------------------------------------------------------------------------
// Rendering & Hit Testing
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct AdvancedChartConfig {
    kind: AdvancedChartKind,
    stacked: bool,
    semi_circular: bool,
    x_label: Option<SharedString>,
    y_label: Option<SharedString>,
}

#[derive(Clone)]
struct ScatterHitPoint {
    pos: (f32, f32),
    dataset_idx: usize,
    point_idx: usize,
}

#[derive(Clone)]
enum AdvancedHitRegion {
    RowList {
        plot: Bounds<Pixels>,
        count: usize,
    },
    Radar {
        center: Point<Pixels>,
        max_radius: f32,
        count: usize,
    },
    Radial {
        center: Point<Pixels>,
        min_radius: f32,
        max_radius: f32,
        semi_circular: bool,
        visible_indices: Vec<usize>,
    },
    Segments {
        regions: Vec<(usize, Bounds<Pixels>)>,
    },
    Scatter {
        plot: Bounds<Pixels>,
        points: Vec<ScatterHitPoint>,
        snap_radius: f32,
    },
}

impl AdvancedHitRegion {
    fn index_at(&self, position: Point<Pixels>) -> Option<usize> {
        match self {
            AdvancedHitRegion::RowList { plot, count } => {
                if *count == 0
                    || position.x < plot.left()
                    || position.x > plot.right()
                    || position.y < plot.top()
                    || position.y > plot.bottom()
                {
                    return None;
                }
                let height: f32 = plot.size.height.into();
                let row_h = height / *count as f32;
                if row_h <= 0.0 {
                    return None;
                }
                let y: f32 = (position.y - plot.top()).into();
                Some(((y / row_h).floor() as usize).min(count - 1))
            }
            AdvancedHitRegion::Radar {
                center,
                max_radius,
                count,
            } => {
                let dx: f32 = (position.x - center.x).into();
                let dy: f32 = (position.y - center.y).into();
                radar_axis_at(dx, dy, *max_radius + 16.0, *count)
            }
            AdvancedHitRegion::Radial {
                center,
                min_radius,
                max_radius,
                semi_circular,
                visible_indices,
            } => {
                let count = visible_indices.len();
                if count == 0 || *max_radius <= *min_radius {
                    return None;
                }
                let dx: f32 = (position.x - center.x).into();
                let dy: f32 = (position.y - center.y).into();
                if *semi_circular && dy > 4.0 {
                    return None;
                }
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < *min_radius || dist > *max_radius {
                    return None;
                }
                let step = (*max_radius - *min_radius) / count as f32;
                if step <= 0.0 {
                    return None;
                }
                let ring_idx = (((dist - *min_radius) / step).floor() as usize).min(count - 1);
                visible_indices.get(ring_idx).copied()
            }
            AdvancedHitRegion::Segments { regions } => regions
                .iter()
                .find(|(_, bounds)| {
                    position.x >= bounds.left()
                        && position.x <= bounds.right()
                        && position.y >= bounds.top()
                        && position.y <= bounds.bottom()
                })
                .map(|(index, _)| *index),
            AdvancedHitRegion::Scatter {
                plot,
                points,
                snap_radius,
            } => {
                if position.x < plot.left() - px(8.0)
                    || position.x > plot.right() + px(8.0)
                    || position.y < plot.top() - px(8.0)
                    || position.y > plot.bottom() + px(8.0)
                {
                    return None;
                }
                let coords: Vec<(f32, f32)> = points.iter().map(|pt| pt.pos).collect();
                nearest_scatter_index(
                    &coords,
                    (f32::from(position.x), f32::from(position.y)),
                    *snap_radius,
                )
            }
        }
    }
}

struct AdvancedSceneOutput {
    scene: ChartScene,
    hit: Option<AdvancedHitRegion>,
}

enum AdvancedChartPayload {
    Series(Arc<ChartData>),
    Pie(Arc<PieData>),
    Scatter(Arc<ScatterData>),
}

fn render_advanced_chart(
    kind: AdvancedChartKind,
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> gpui::AnyElement {
    let theme = cx.openui_theme().clone();
    let style = ChartStyle::from_theme(&theme);
    let interactive = !scope.streaming();

    let variant_text = props::text(&element.props, "variant");
    let stacked = props::boolean(&element.props, "stacked").unwrap_or(false)
        || variant_text.as_deref() == Some("stacked");
    let semi_circular = variant_text.as_deref() == Some("semiCircular")
        || props::text(&element.props, "appearance").as_deref() == Some("semiCircular");

    let config = AdvancedChartConfig {
        kind,
        stacked,
        semi_circular,
        x_label: props::text(&element.props, "xLabel").map(SharedString::from),
        y_label: props::text(&element.props, "yLabel").map(SharedString::from),
    };

    let (payload, default_height) = match kind {
        AdvancedChartKind::HorizontalBar => {
            let data = Arc::new(read_chart_data_or_tabular(element));
            let row_count = data.labels.len().max(
                data.series
                    .iter()
                    .map(|s| s.values.len())
                    .max()
                    .unwrap_or(0),
            );
            let series_count = if stacked { 1 } else { data.series.len().max(1) };
            let row_h = 20.0 + series_count as f32 * 14.0 + (series_count - 1) as f32 * 4.0 + 10.0;
            let needed = (row_count as f32 * row_h + 74.0).clamp(DEFAULT_HEIGHT, 440.0);
            (AdvancedChartPayload::Series(data), needed)
        }
        AdvancedChartKind::Radar => {
            let data = Arc::new(read_chart_data_or_tabular(element));
            (AdvancedChartPayload::Series(data), 280.0)
        }
        AdvancedChartKind::Radial => {
            let pie = Arc::new(read_pie_data(element));
            (AdvancedChartPayload::Pie(pie), 280.0)
        }
        AdvancedChartKind::SingleStackedBar => {
            let pie = Arc::new(read_pie_data(element));
            (AdvancedChartPayload::Pie(pie), 96.0)
        }
        AdvancedChartKind::Scatter => {
            let scatter = Arc::new(read_scatter_data(element));
            (AdvancedChartPayload::Scatter(scatter), DEFAULT_HEIGHT)
        }
    };

    let height = props::number(&element.props, "height")
        .filter(|h| h.is_finite())
        .map(|h| (h as f32).clamp(64.0, 640.0))
        .unwrap_or(default_height);

    let hover = scope.widget(cx, |_| ChartHover::default());
    let interaction = hover.read(cx).snapshot(interactive);
    let weak_view = scope.weak_view();
    let animate_reveal = matches!(
        kind,
        AdvancedChartKind::HorizontalBar | AdvancedChartKind::SingleStackedBar
    ) && !scope.motion_reduced()
        && !scope.streaming();
    let reveal_key = SharedString::from(format!("adv-chart-reveal-{}", scope.node_key()));

    let payload = Arc::new(payload);
    let build_layer = move |reveal_progress: f32| {
        let payload = Arc::clone(&payload);
        let config = config.clone();
        let style = style.clone();
        let hover = hover.clone();
        let interaction = interaction.clone();
        let weak_view = weak_view.clone();
        canvas(
            move |bounds, window, _cx| {
                build_advanced_scene(
                    bounds,
                    &payload,
                    &config,
                    &style,
                    &interaction,
                    reveal_progress,
                    window,
                )
            },
            move |_bounds, output, window, cx| {
                paint_scene(&output.scene, window, cx);
                let hit_region = output.hit.clone();
                register_chart_pointer_events(
                    &output.scene.legend_hits,
                    output.scene.legend_count,
                    move |pos| hit_region.as_ref().and_then(|r| r.index_at(pos)),
                    &hover,
                    &weak_view,
                    interactive,
                    window,
                );
            },
        )
        .size_full()
    };

    let body = if animate_reveal {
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
    };

    motion::enter_any(body, scope)
}

fn build_advanced_scene(
    bounds: Bounds<Pixels>,
    payload: &AdvancedChartPayload,
    config: &AdvancedChartConfig,
    style: &ChartStyle,
    interaction: &ChartHoverSnapshot,
    reveal_progress: f32,
    window: &mut Window,
) -> AdvancedSceneOutput {
    let mut output = AdvancedSceneOutput {
        scene: ChartScene::default(),
        hit: None,
    };
    if f32::from(bounds.size.width) < 8.0 || f32::from(bounds.size.height) < 8.0 {
        return output;
    }

    match (config.kind, payload) {
        (AdvancedChartKind::HorizontalBar, AdvancedChartPayload::Series(data)) => {
            build_horizontal_bar_scene(
                bounds,
                data,
                config,
                style,
                interaction,
                reveal_progress,
                window,
                &mut output,
            );
        }
        (AdvancedChartKind::Radar, AdvancedChartPayload::Series(data)) => {
            build_radar_scene(bounds, data, style, interaction, window, &mut output);
        }
        (AdvancedChartKind::Radial, AdvancedChartPayload::Pie(pie)) => {
            build_radial_scene(bounds, pie, config, style, interaction, window, &mut output);
        }
        (AdvancedChartKind::SingleStackedBar, AdvancedChartPayload::Pie(pie)) => {
            build_single_stacked_bar_scene(
                bounds,
                pie,
                style,
                interaction,
                reveal_progress,
                window,
                &mut output,
            );
        }
        (AdvancedChartKind::Scatter, AdvancedChartPayload::Scatter(scatter)) => {
            build_scatter_scene(
                bounds,
                scatter,
                config,
                style,
                interaction,
                window,
                &mut output,
            );
        }
        _ => {}
    }

    output
}

// ---------------------------------------------------------------------------
// 1. HorizontalBarChart
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn build_horizontal_bar_scene(
    bounds: Bounds<Pixels>,
    data: &ChartData,
    config: &AdvancedChartConfig,
    style: &ChartStyle,
    interaction: &ChartHoverSnapshot,
    reveal_progress: f32,
    window: &mut Window,
    output: &mut AdvancedSceneOutput,
) {
    let scene = &mut output.scene;
    let legend_height = if data.series.is_empty() { 0.0 } else { 20.0 };
    let y_label_height = if config.y_label.is_some() { 20.0 } else { 0.0 };
    let x_label_height = if config.x_label.is_some() { 16.0 } else { 0.0 };

    let visible_series: Vec<(usize, &ChartSeries)> = data
        .series
        .iter()
        .enumerate()
        .filter(|(idx, _)| !interaction.is_hidden(*idx))
        .collect();
    let hovered_legend = interaction
        .hovered_legend
        .filter(|idx| *idx < data.series.len() && !interaction.is_hidden(*idx));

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
        &interaction.hidden,
        interaction.hovered_legend,
    );

    if let Some(label) = &config.y_label {
        push_text(
            &mut scene.texts,
            label.clone(),
            point(bounds.left() + px(8.0), bounds.top() + px(2.0)),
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
    let (raw_min, raw_max, has_values) = series_value_range(&visible_series, count, config.stacked);

    let plot_top = f32::from(bounds.top()) + 6.0 + y_label_height;
    let plot_height = (f32::from(bounds.size.height)
        - 6.0
        - y_label_height
        - 20.0
        - x_label_height
        - legend_height
        - 2.0)
        .max(1.0);
    let left_margin = 12.0;
    let right_margin = 14.0;
    let plot = Bounds::new(
        point(bounds.left() + px(left_margin), px(plot_top)),
        size(
            px((f32::from(bounds.size.width) - left_margin - right_margin).max(1.0)),
            px(plot_height),
        ),
    );

    if count == 0 || !has_values {
        draw_empty_plot(plot, scene, window, style, "No data yet");
        return;
    }

    let (low, high, step) = chart_axis(raw_min, raw_max, true);
    let mut ticks = ticks_with_step(low, high, step);
    if ticks.len() > 7 {
        ticks = ticks_between(low, high, 5);
    }

    let plot_left = f32::from(plot.left());
    let plot_width = f32::from(plot.size.width);
    for tick in ticks {
        let x = value_x(tick, low, high, plot_left, plot_width).round() + 0.5;
        let mut grid_line = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(3.0)]);
        grid_line.move_to(point(px(x), plot.top()));
        grid_line.line_to(point(px(x), plot.bottom()));
        if let Ok(path) = grid_line.build() {
            scene.items.push(SceneItem::Path {
                path,
                color: style.grid.into(),
            });
        }
        if let Some(scene_text) = shape_line(
            SharedString::from(format_tick_label(tick)),
            &style.axis_text,
            window,
        ) {
            let label_w = f32::from(scene_text.line.width);
            let clamped_x = (x - label_w * 0.5).clamp(
                plot_left,
                (f32::from(plot.right()) - label_w).max(plot_left),
            );
            scene.texts.push(SceneText {
                origin: point(px(clamped_x), plot.bottom() + px(4.0)),
                ..scene_text
            });
        }
    }

    // Bottom X-axis rule
    scene.items.push(SceneItem::Quad(SceneQuad {
        bounds: Bounds::new(
            point(plot.left(), plot.bottom()),
            size(plot.size.width, px(1.0)),
        ),
        radius: px(0.0),
        fill: style.grid,
        border: None,
    }));

    if let Some(label) = &config.x_label
        && let Some(scene_text) = shape_line(label.clone(), &style.axis_text, window)
    {
        let label_w = scene_text.line.width;
        scene.texts.push(SceneText {
            origin: point(
                bounds.left() + (bounds.size.width - label_w) * 0.5,
                plot.bottom() + px(20.0),
            ),
            ..scene_text
        });
    }

    let hovered = interaction.index.filter(|index| *index < count);
    let row_height = plot_height / count as f32;
    let label_band = (row_height * 0.38).clamp(13.0, 18.0);
    let bars_band = (row_height - label_band - 6.0).max(4.0);
    let zero_x = value_x(0.0, low, high, plot_left, plot_width);

    if reveal_progress < 0.999 {
        let bleed = 4.0;
        let reveal_w = (plot_width + bleed * 2.0) * reveal_progress.clamp(0.0, 1.0);
        scene.reveal_bounds = Some(Bounds::new(
            point(plot.left() - px(bleed), plot.top() - px(bleed)),
            size(px(reveal_w), plot.size.height + px(bleed * 2.0)),
        ));
    }

    for index in 0..count {
        let row_top = plot_top + index as f32 * row_height;
        let is_row_hovered = hovered == Some(index);
        let row_opacity = if hovered.is_some() && !is_row_hovered {
            0.4
        } else {
            1.0
        };

        if is_row_hovered {
            scene.items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(plot.left(), px(row_top)),
                    size(plot.size.width, px(row_height - 2.0).max(px(4.0))),
                ),
                radius: px(4.0),
                fill: style.grid.opacity(0.45),
                border: None,
            }));
        }

        if let Some(cat) = data.labels.get(index) {
            let max_chars = (plot_width / 6.5).floor().clamp(6.0, 48.0) as usize;
            let text = truncate_label(cat, max_chars);
            push_text(
                &mut scene.texts,
                text,
                point(px(plot_left + 2.0), px(row_top + 1.0)),
                &style.axis_text,
                window,
            );
        }

        let bars_top = row_top + label_band;
        if config.stacked {
            let bar_h = bars_band.clamp(4.0, 18.0);
            let bar_y = bars_top + (bars_band - bar_h) * 0.5;
            draw_horizontal_stacked_row(
                scene,
                &visible_series,
                index,
                low,
                high,
                plot_left,
                plot_width,
                bar_y,
                bar_h,
                row_opacity,
                hovered_legend,
                style,
            );
        } else {
            let series_count = visible_series.len().max(1);
            let gap = if series_count > 1 { 3.0 } else { 0.0 };
            let total_gaps = gap * (series_count - 1) as f32;
            let bar_h = ((bars_band - total_gaps) / series_count as f32).clamp(2.5, 16.0);
            let cluster_h = bar_h * series_count as f32 + total_gaps;
            let cluster_top = bars_top + (bars_band - cluster_h) * 0.5;

            for (slot_idx, &(series_idx, entry)) in visible_series.iter().enumerate() {
                let Some(value) = entry.values.get(index).copied().flatten() else {
                    continue;
                };
                let vx = value_x(value, low, high, plot_left, plot_width);
                let x_left = vx.min(zero_x);
                let bar_w = (vx - zero_x).abs().max(1.5);
                let bar_y = cluster_top + slot_idx as f32 * (bar_h + gap);
                let is_neg = value < 0.0;
                let radii = if is_neg {
                    [4.0, 0.0, 0.0, 4.0]
                } else {
                    [0.0, 4.0, 4.0, 0.0]
                };
                let legend_dim = if hovered_legend.is_some() && hovered_legend != Some(series_idx) {
                    0.28
                } else {
                    1.0
                };
                let bar_opacity = row_opacity * legend_dim;
                let color = style.palette[series_idx % MAX_SERIES].opacity(bar_opacity);
                let bar_bounds =
                    Bounds::new(point(px(x_left), px(bar_y)), size(px(bar_w), px(bar_h)));
                push_horizontal_bar_shape(scene, bar_bounds, radii, color, bar_opacity, style);
            }
        }
    }

    if let Some(index) = hovered {
        let title = data
            .labels
            .get(index)
            .cloned()
            .unwrap_or_else(|| SharedString::from((index + 1).to_string()));
        let rows: Vec<TooltipRow> = visible_series
            .iter()
            .filter_map(|&(series_idx, entry)| {
                let value = entry.values.get(index).copied().flatten()?;
                Some(TooltipRow {
                    swatch: Some(style.palette[series_idx % MAX_SERIES]),
                    label: entry.name.clone(),
                    value: SharedString::from(format_tick_label(value)),
                })
            })
            .collect();
        if !rows.is_empty() {
            let row_y = plot_top + index as f32 * row_height + 4.0;
            let anchor = point(plot.right() - px(140.0), px(row_y));
            push_tooltip(scene, window, style, title, &rows, anchor, bounds);
        }
    }

    output.hit = Some(AdvancedHitRegion::RowList { plot, count });
}

#[allow(clippy::too_many_arguments)]
fn draw_horizontal_stacked_row(
    scene: &mut ChartScene,
    visible_series: &[(usize, &ChartSeries)],
    row_index: usize,
    low: f64,
    high: f64,
    plot_left: f32,
    plot_width: f32,
    bar_y: f32,
    bar_h: f32,
    row_opacity: f32,
    hovered_legend: Option<usize>,
    style: &ChartStyle,
) {
    let last_pos = visible_series
        .iter()
        .rev()
        .find(|(_, entry)| {
            entry
                .values
                .get(row_index)
                .copied()
                .flatten()
                .is_some_and(|v| v > 0.0)
        })
        .map(|&(i, _)| i);
    let last_neg = visible_series
        .iter()
        .rev()
        .find(|(_, entry)| {
            entry
                .values
                .get(row_index)
                .copied()
                .flatten()
                .is_some_and(|v| v < 0.0)
        })
        .map(|&(i, _)| i);

    let mut positive = 0.0_f64;
    let mut negative = 0.0_f64;
    for &(series_idx, entry) in visible_series {
        let Some(value) = entry.values.get(row_index).copied().flatten() else {
            continue;
        };
        let (from, to, is_outer, is_neg) = if value >= 0.0 {
            let from = positive;
            positive += value;
            (from, positive, last_pos == Some(series_idx), false)
        } else {
            let from = negative;
            negative += value;
            (from, negative, last_neg == Some(series_idx), true)
        };
        let x_from = value_x(from, low, high, plot_left, plot_width);
        let x_to = value_x(to, low, high, plot_left, plot_width);
        let x_left = x_from.min(x_to);
        let bar_w = (x_from - x_to).abs().max(1.0);
        let radii = if !is_outer {
            [0.0, 0.0, 0.0, 0.0]
        } else if is_neg {
            [4.0, 0.0, 0.0, 4.0]
        } else {
            [0.0, 4.0, 4.0, 0.0]
        };
        let legend_dim = if hovered_legend.is_some() && hovered_legend != Some(series_idx) {
            0.28
        } else {
            1.0
        };
        let bar_opacity = row_opacity * legend_dim;
        let color = style.palette[series_idx % MAX_SERIES].opacity(bar_opacity);
        let bar_bounds = Bounds::new(point(px(x_left), px(bar_y)), size(px(bar_w), px(bar_h)));
        push_horizontal_bar_shape(scene, bar_bounds, radii, color, bar_opacity, style);
    }
}

fn push_horizontal_bar_shape(
    scene: &mut ChartScene,
    bar_bounds: Bounds<Pixels>,
    radii: [f32; 4],
    fill: Hsla,
    row_opacity: f32,
    style: &ChartStyle,
) {
    if let Some(path) = rounded_rect_path(bar_bounds, radii) {
        scene.series_items.push(SceneItem::Path {
            path,
            color: fill.into(),
        });
    } else {
        scene.series_items.push(SceneItem::Quad(SceneQuad {
            bounds: bar_bounds,
            radius: px(0.0),
            fill,
            border: None,
        }));
    }

    let w = f32::from(bar_bounds.size.width);
    let h = f32::from(bar_bounds.size.height);
    if w >= 14.0 && h >= 6.0 {
        let line_y = f32::from(bar_bounds.top()) + (h - 1.0) * 0.5;
        scene.series_items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(
                point(bar_bounds.left() + px(6.0), px(line_y)),
                size(px((w - 12.0).max(2.0)), px(1.0)),
            ),
            radius: px(0.5),
            fill: style.surface.opacity(0.32 * row_opacity),
            border: None,
        }));
    }
}

// ---------------------------------------------------------------------------
// 2. RadarChart
// ---------------------------------------------------------------------------

fn build_radar_scene(
    bounds: Bounds<Pixels>,
    data: &ChartData,
    style: &ChartStyle,
    interaction: &ChartHoverSnapshot,
    window: &mut Window,
    output: &mut AdvancedSceneOutput,
) {
    let scene = &mut output.scene;
    let legend_height = if data.series.is_empty() { 0.0 } else { 22.0 };
    let visible_series: Vec<(usize, &ChartSeries)> = data
        .series
        .iter()
        .enumerate()
        .filter(|(idx, _)| !interaction.is_hidden(*idx))
        .collect();
    let hovered_legend = interaction
        .hovered_legend
        .filter(|idx| *idx < data.series.len() && !interaction.is_hidden(*idx));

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
        &interaction.hidden,
        interaction.hovered_legend,
    );

    let count = data.labels.len().max(
        data.series
            .iter()
            .map(|entry| entry.values.len())
            .max()
            .unwrap_or(0),
    );
    let mut raw_max = 0.0_f64;
    let mut has_values = false;
    for &(_, entry) in &visible_series {
        for value in entry.values.iter().flatten() {
            if value.is_finite() {
                has_values = true;
                raw_max = raw_max.max(*value);
            }
        }
    }

    let plot_h = (f32::from(bounds.size.height) - legend_height - 8.0).max(1.0);
    let plot_w = f32::from(bounds.size.width).max(1.0);
    let plot = Bounds::new(
        point(bounds.left() + px(16.0), bounds.top() + px(4.0)),
        size(px((plot_w - 32.0).max(1.0)), px(plot_h)),
    );

    if count == 0 || !has_values {
        draw_empty_plot(plot, scene, window, style, "No data yet");
        return;
    }

    let (_, scale_max, _) = chart_axis(0.0, raw_max.max(1.0), true);
    let scale_max = if scale_max > 0.0 { scale_max } else { 1.0 };

    let center = plot.center();
    let max_radius = (plot_w.min(plot_h) * 0.34).max(16.0);
    const GRID_LEVELS: usize = 5;

    // Spider web grid rings + spokes
    for level in 1..=GRID_LEVELS {
        let r = max_radius * (level as f32 / GRID_LEVELS as f32);
        if count >= 3 {
            let mut ring = PathBuilder::stroke(px(1.0));
            for i in 0..count {
                let angle = radar_axis_angle(i, count);
                let pt = point(
                    center.x + px(r * angle.cos()),
                    center.y + px(r * angle.sin()),
                );
                if i == 0 {
                    ring.move_to(pt);
                } else {
                    ring.line_to(pt);
                }
            }
            ring.close();
            if let Ok(path) = ring.build() {
                scene.items.push(SceneItem::Path {
                    path,
                    color: style.grid.into(),
                });
            }
        } else if let Some(path) = ring_path(center, r, (r - 1.0).max(0.0)) {
            scene.items.push(SceneItem::Path {
                path,
                color: style.grid.into(),
            });
        }
    }

    let hovered = interaction.index.filter(|index| *index < count);
    for i in 0..count {
        let angle = radar_axis_angle(i, count);
        let mut spoke = PathBuilder::stroke(px(if hovered == Some(i) { 1.5 } else { 1.0 }));
        spoke.move_to(center);
        spoke.line_to(point(
            center.x + px(max_radius * angle.cos()),
            center.y + px(max_radius * angle.sin()),
        ));
        if let Ok(path) = spoke.build() {
            scene.items.push(SceneItem::Path {
                path,
                color: if hovered == Some(i) {
                    style.axis.into()
                } else {
                    style.grid.into()
                },
            });
        }
    }

    // Series polygons / segments
    for &(series_idx, entry) in &visible_series {
        let series_dim = if hovered_legend.is_some() && hovered_legend != Some(series_idx) {
            0.25
        } else {
            1.0
        };
        let color = style.palette[series_idx % MAX_SERIES].opacity(series_dim);
        let mut vertices: Vec<Option<Point<Pixels>>> = Vec::with_capacity(count);
        let mut present: Vec<bool> = Vec::with_capacity(count);
        for i in 0..count {
            if let Some(value) = entry.values.get(i).copied().flatten() {
                let frac = (value.max(0.0) / scale_max).clamp(0.0, 1.0) as f32;
                let r = max_radius * frac;
                let angle = radar_axis_angle(i, count);
                vertices.push(Some(point(
                    center.x + px(r * angle.cos()),
                    center.y + px(r * angle.sin()),
                )));
                present.push(true);
            } else {
                vertices.push(None);
                present.push(false);
            }
        }

        match radar_present_runs(&present) {
            None if count >= 3 => {
                let pts: Vec<Point<Pixels>> = vertices.iter().flatten().copied().collect();
                if pts.len() >= 3 {
                    let mut fill = PathBuilder::fill();
                    fill.move_to(pts[0]);
                    for pt in &pts[1..] {
                        fill.line_to(*pt);
                    }
                    fill.close();
                    if let Ok(path) = fill.build() {
                        scene.series_items.push(SceneItem::Path {
                            path,
                            color: color.opacity(0.20 * series_dim).into(),
                        });
                    }
                    let mut stroke = PathBuilder::stroke(px(2.0));
                    stroke.move_to(pts[0]);
                    for pt in &pts[1..] {
                        stroke.line_to(*pt);
                    }
                    stroke.close();
                    if let Ok(path) = stroke.build() {
                        scene.series_items.push(SceneItem::Path {
                            path,
                            color: color.into(),
                        });
                    }
                }
            }
            None => {
                let pts: Vec<Point<Pixels>> = vertices.iter().flatten().copied().collect();
                draw_radar_polyline(scene, center, &pts, color);
            }
            Some(runs) => {
                for run in runs {
                    let pts: Vec<Point<Pixels>> =
                        run.iter().filter_map(|&idx| vertices[idx]).collect();
                    draw_radar_polyline(scene, center, &pts, color);
                }
            }
        }

        // Vertex dots
        for (i, vertex) in vertices.iter().enumerate() {
            let Some(pt) = *vertex else {
                continue;
            };
            let is_active = hovered == Some(i);
            if is_active {
                scene.overlay_items.push(SceneItem::Quad(SceneQuad {
                    bounds: Bounds::new(
                        point(pt.x - px(8.0), pt.y - px(8.0)),
                        size(px(16.0), px(16.0)),
                    ),
                    radius: px(8.0),
                    fill: color.opacity(0.22),
                    border: None,
                }));
            }
            let dot_r = if is_active { 4.5 } else { 2.5 };
            let dot_opacity = if hovered.is_some() && !is_active {
                0.35
            } else {
                1.0
            };
            scene.series_items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(pt.x - px(dot_r), pt.y - px(dot_r)),
                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                ),
                radius: px(dot_r),
                fill: color.opacity(dot_opacity * series_dim),
                border: is_active.then_some(style.surface),
            }));
        }
    }

    // Axis labels around perimeter
    let label_radius = max_radius + 12.0;
    for i in 0..count {
        let Some(label) = data.labels.get(i) else {
            continue;
        };
        if label.is_empty() {
            continue;
        }
        let angle = radar_axis_angle(i, count);
        let cos = angle.cos();
        let sin = angle.sin();
        let anchor_x = f32::from(center.x) + label_radius * cos;
        let anchor_y = f32::from(center.y) + label_radius * sin;

        let text = truncate_label(label, 14);
        let Some(scene_text) = shape_line(SharedString::from(text), &style.axis_text, window)
        else {
            continue;
        };
        let w = f32::from(scene_text.line.width);
        let h = f32::from(scene_text.line_height);
        let x = if cos.abs() < 0.18 {
            anchor_x - w * 0.5
        } else if cos > 0.0 {
            anchor_x
        } else {
            anchor_x - w
        };
        let y = if sin.abs() < 0.18 {
            anchor_y - h * 0.5
        } else if sin > 0.0 {
            anchor_y
        } else {
            anchor_y - h
        };
        let clamped_x = x.clamp(
            f32::from(bounds.left()) + 4.0,
            (f32::from(bounds.right()) - w - 4.0).max(f32::from(bounds.left()) + 4.0),
        );
        let clamped_y = y.clamp(
            f32::from(bounds.top()) + 2.0,
            (f32::from(bounds.bottom()) - legend_height - h - 2.0)
                .max(f32::from(bounds.top()) + 2.0),
        );
        scene.texts.push(SceneText {
            origin: point(px(clamped_x), px(clamped_y)),
            ..scene_text
        });
    }

    if let Some(index) = hovered {
        let title = data
            .labels
            .get(index)
            .cloned()
            .unwrap_or_else(|| SharedString::from((index + 1).to_string()));
        let rows: Vec<TooltipRow> = visible_series
            .iter()
            .filter_map(|&(series_idx, entry)| {
                let value = entry.values.get(index).copied().flatten()?;
                Some(TooltipRow {
                    swatch: Some(style.palette[series_idx % MAX_SERIES]),
                    label: entry.name.clone(),
                    value: SharedString::from(format_tick_label(value)),
                })
            })
            .collect();
        if !rows.is_empty() {
            let angle = radar_axis_angle(index, count);
            let tip_anchor = point(
                center.x + px((max_radius * 0.6) * angle.cos()) + px(12.0),
                center.y + px((max_radius * 0.6) * angle.sin()),
            );
            push_tooltip(scene, window, style, title, &rows, tip_anchor, bounds);
        }
    }

    output.hit = Some(AdvancedHitRegion::Radar {
        center,
        max_radius,
        count,
    });
}

fn draw_radar_polyline(
    scene: &mut ChartScene,
    center: Point<Pixels>,
    pts: &[Point<Pixels>],
    color: Hsla,
) {
    if pts.len() < 2 {
        return;
    }
    let mut fill = PathBuilder::fill();
    fill.move_to(center);
    for pt in pts {
        fill.line_to(*pt);
    }
    fill.close();
    if let Ok(path) = fill.build() {
        scene.series_items.push(SceneItem::Path {
            path,
            color: color.opacity(0.20).into(),
        });
    }
    let mut stroke = PathBuilder::stroke(px(2.0));
    stroke.move_to(pts[0]);
    for pt in &pts[1..] {
        stroke.line_to(*pt);
    }
    if let Ok(path) = stroke.build() {
        scene.series_items.push(SceneItem::Path {
            path,
            color: color.into(),
        });
    }
}

// ---------------------------------------------------------------------------
// 3. RadialChart
// ---------------------------------------------------------------------------

fn build_radial_scene(
    bounds: Bounds<Pixels>,
    pie: &PieData,
    config: &AdvancedChartConfig,
    style: &ChartStyle,
    interaction: &ChartHoverSnapshot,
    window: &mut Window,
    output: &mut AdvancedSceneOutput,
) {
    let scene = &mut output.scene;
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

    let visible_indices: Vec<usize> = (0..pie.slices.len())
        .filter(|&i| !interaction.is_hidden(i))
        .collect();
    let max_value = visible_indices
        .iter()
        .map(|&i| pie.slices[i].value)
        .filter(|value| value.is_finite())
        .fold(0.0_f64, f64::max);

    if pie.slices.is_empty() || max_value <= 0.0 {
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
        draw_radial_legend(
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
            &interaction.hidden,
            interaction.hovered_legend,
        );
        return;
    }

    let plot_w = f32::from(plot.size.width).max(8.0);
    let plot_h = f32::from(plot.size.height).max(8.0);
    let (max_radius, center, start_angle, total_sweep) = if config.semi_circular {
        let r = (plot_w * 0.46).min(plot_h - 16.0).max(12.0);
        let c = point(plot.center().x, plot.center().y + px(r * 0.42));
        (r, c, PI, PI)
    } else {
        let r = (plot_w.min(plot_h) * 0.46).max(12.0);
        (r, plot.center(), -PI / 2.0, TAU)
    };
    let min_radius = max_radius * 0.25;
    let count = visible_indices.len();
    let hovered = interaction
        .index
        .or(interaction.hovered_legend)
        .filter(|index| *index < pie.slices.len() && !interaction.is_hidden(*index));
    let ring_step = (max_radius - min_radius) / count as f32;
    let gap = (ring_step * 0.18).clamp(1.5, 4.0);

    for (ring_idx, &orig_idx) in visible_indices.iter().enumerate() {
        let slice = &pie.slices[orig_idx];
        let (inner, outer) = radial_ring_bounds(min_radius, max_radius, ring_idx, count, gap);
        let track_color = style.track;
        if !config.semi_circular {
            if let Some(path) = ring_path(center, outer, inner) {
                scene.items.push(SceneItem::Path {
                    path,
                    color: track_color.into(),
                });
            }
        } else if let Some(path) = wedge_path(center, outer, inner, start_angle, total_sweep) {
            scene.items.push(SceneItem::Path {
                path,
                color: track_color.into(),
            });
        }

        let fraction = (slice.value / max_value).clamp(0.0, 1.0) as f32;
        let sweep = fraction * total_sweep;
        if sweep <= 1e-4 {
            continue;
        }
        let dim = if hovered.is_some() && hovered != Some(orig_idx) {
            0.35
        } else {
            1.0
        };
        let color = style.palette[orig_idx % MAX_SERIES].opacity(dim);

        if !config.semi_circular && sweep >= TAU - 1e-4 {
            if let Some(path) = ring_path(center, outer, inner) {
                scene.series_items.push(SceneItem::Path {
                    path,
                    color: color.into(),
                });
            }
        } else if let Some(path) = wedge_path(center, outer, inner, start_angle, sweep) {
            scene.series_items.push(SceneItem::Path {
                path,
                color: color.into(),
            });
            // Rounded end caps when the ring is thick enough
            let thickness = outer - inner;
            if thickness >= 4.0 && sweep < TAU - 0.05 {
                let cap_r = thickness * 0.5;
                let mid_r = (inner + outer) * 0.5;
                for angle in [start_angle, start_angle + sweep] {
                    let cx_pos = center.x + px(mid_r * angle.cos());
                    let cy_pos = center.y + px(mid_r * angle.sin());
                    scene.series_items.push(SceneItem::Quad(SceneQuad {
                        bounds: Bounds::new(
                            point(cx_pos - px(cap_r), cy_pos - px(cap_r)),
                            size(px(cap_r * 2.0), px(cap_r * 2.0)),
                        ),
                        radius: px(cap_r),
                        fill: color,
                        border: None,
                    }));
                }
            }
        }
    }

    draw_radial_legend(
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
        &interaction.hidden,
        interaction.hovered_legend,
    );

    if let Some(index) = hovered {
        let slice = &pie.slices[index];
        let total: f64 = visible_indices.iter().map(|&i| pie.slices[i].value).sum();
        let pct = if total > 0.0 {
            (slice.value / total) * 100.0
        } else {
            0.0
        };
        let rows = vec![TooltipRow {
            swatch: Some(style.palette[index % MAX_SERIES]),
            label: SharedString::from(format!("{pct:.1}%")),
            value: SharedString::from(format_tick_label(slice.value)),
        }];
        let anchor = point(plot.right() - px(120.0), plot.top() + px(8.0));
        push_tooltip(
            scene,
            window,
            style,
            slice.label.clone(),
            &rows,
            anchor,
            bounds,
        );
    }

    output.hit = Some(AdvancedHitRegion::Radial {
        center,
        min_radius,
        max_radius,
        semi_circular: config.semi_circular,
        visible_indices,
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_radial_legend(
    scene: &mut ChartScene,
    window: &mut Window,
    style: &ChartStyle,
    bounds: Bounds<Pixels>,
    anchor: Point<Pixels>,
    width: f32,
    pie: &PieData,
    hidden: &[bool],
    hovered_legend: Option<usize>,
) {
    if width < 80.0 || pie.slices.is_empty() {
        return;
    }
    scene.legend_count = pie.slices.len();
    let row = 26.0;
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
        let row_bounds = Bounds::new(
            point(px(left - 4.0), px(row_center - row * 0.5)),
            size(px(width + 8.0), px(row)),
        );
        if hovered_legend == Some(index) {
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

        let mut text_style = style.axis_text.clone();
        if is_hidden {
            text_style.color = text_style.color.opacity(0.45);
        }
        let val_str = if is_hidden {
            "—".to_owned()
        } else {
            format_tick_label(slice.value)
        };
        let val_text = shape_line(SharedString::from(val_str), &text_style, window);
        let val_w = val_text
            .as_ref()
            .map(|t| f32::from(t.line.width))
            .unwrap_or(0.0);
        let label_space = (width - 16.0 - val_w - 12.0).max(12.0);
        let max_chars = (label_space / 6.5).floor().clamp(3.0, 20.0) as usize;
        let label_text = shape_line(
            SharedString::from(truncate_label(&slice.label, max_chars)),
            &text_style,
            window,
        );
        let line_h = label_text
            .as_ref()
            .map(|t| f32::from(t.line_height))
            .unwrap_or(14.0);
        let y = row_center - line_h * 0.5;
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
        if let Some(scene_text) = val_text {
            let tw = f32::from(scene_text.line.width);
            scene.texts.push(SceneText {
                origin: point(px(right - tw), px(y)),
                ..scene_text
            });
        }
    }
}

// ---------------------------------------------------------------------------
// 4. SingleStackedBarChart
// ---------------------------------------------------------------------------

fn build_single_stacked_bar_scene(
    bounds: Bounds<Pixels>,
    pie: &PieData,
    style: &ChartStyle,
    interaction: &ChartHoverSnapshot,
    reveal_progress: f32,
    window: &mut Window,
    output: &mut AdvancedSceneOutput,
) {
    let scene = &mut output.scene;
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);

    let visible_indices: Vec<usize> = (0..pie.slices.len())
        .filter(|&i| !interaction.is_hidden(i))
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
    let non_zero: Vec<(usize, f32)> = visible_indices
        .iter()
        .zip(visible_fractions.iter())
        .filter(|(_, f)| **f > 0.0)
        .map(|(&idx, &f)| (idx, f))
        .collect();

    if non_zero.is_empty() {
        let empty_plot = Bounds::new(
            point(bounds.left() + px(8.0), bounds.top() + px(8.0)),
            size(px((width - 16.0).max(1.0)), px((height - 16.0).max(1.0))),
        );
        draw_empty_plot(empty_plot, scene, window, style, "No data yet");
        return;
    }

    draw_legend_with_state(
        bounds,
        scene,
        window,
        style,
        pie.slices.iter().map(|s| s.label.clone()),
        pie.slices
            .iter()
            .enumerate()
            .map(|(i, _)| style.palette[i % MAX_SERIES]),
        &interaction.hidden,
        interaction.hovered_legend,
    );

    let legend_space = if pie.slices.is_empty() || width < 180.0 {
        0.0
    } else {
        26.0
    };
    let track_h = 26.0_f32.min((height - legend_space - 12.0).max(12.0));
    let track_w = (width - 16.0).max(4.0);
    let track_x = f32::from(bounds.left()) + 8.0;
    let track_y = f32::from(bounds.top()) + ((height - legend_space - track_h) * 0.5).max(4.0);

    let track_bounds = Bounds::new(
        point(px(track_x), px(track_y)),
        size(px(track_w), px(track_h)),
    );
    scene.items.push(SceneItem::Quad(SceneQuad {
        bounds: track_bounds,
        radius: px(6.0),
        fill: style.track,
        border: Some(style.grid),
    }));

    let pad = 3.0;
    let gap = 2.0;
    let inner_x = track_x + pad;
    let inner_y = track_y + pad;
    let inner_h = (track_h - pad * 2.0).max(4.0);
    let inner_w = (track_w - pad * 2.0).max(4.0);
    let total_gaps = gap * non_zero.len().saturating_sub(1) as f32;
    let usable_w = (inner_w - total_gaps).max(non_zero.len() as f32);

    if reveal_progress < 0.999 {
        let bleed = 2.0;
        let reveal_w = (track_w + bleed * 2.0) * reveal_progress.clamp(0.0, 1.0);
        scene.reveal_bounds = Some(Bounds::new(
            point(px(track_x - bleed), px(track_y - bleed)),
            size(px(reveal_w), px(track_h + bleed * 2.0)),
        ));
    }

    let hovered = interaction
        .index
        .or(interaction.hovered_legend)
        .filter(|index| *index < pie.slices.len() && full_fractions[*index] > 0.0);
    let mut hit_regions = Vec::with_capacity(non_zero.len());
    let mut cursor_x = inner_x;
    let seg_count = non_zero.len();

    for (pos, &(slice_idx, frac)) in non_zero.iter().enumerate() {
        let seg_w = if pos + 1 == seg_count {
            ((inner_x + inner_w) - cursor_x).max(2.0)
        } else {
            (usable_w * frac).max(2.0)
        };
        let seg_bounds = Bounds::new(
            point(px(cursor_x), px(inner_y)),
            size(px(seg_w), px(inner_h)),
        );
        let dim = if hovered.is_some() && hovered != Some(slice_idx) {
            0.40
        } else {
            1.0
        };
        let color = style.palette[slice_idx % MAX_SERIES].opacity(dim);

        let radii = match (pos == 0, pos + 1 == seg_count) {
            (true, true) => [4.0, 4.0, 4.0, 4.0],
            (true, false) => [4.0, 0.0, 0.0, 4.0],
            (false, true) => [0.0, 4.0, 4.0, 0.0],
            (false, false) => [0.0, 0.0, 0.0, 0.0],
        };
        if let Some(path) = rounded_rect_path(seg_bounds, radii) {
            scene.series_items.push(SceneItem::Path {
                path,
                color: color.into(),
            });
        } else {
            scene.series_items.push(SceneItem::Quad(SceneQuad {
                bounds: seg_bounds,
                radius: px(0.0),
                fill: color,
                border: None,
            }));
        }

        if seg_w >= 14.0 {
            let line_y = inner_y + (inner_h - 1.0) * 0.5;
            scene.series_items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(px(cursor_x + 5.0), px(line_y)),
                    size(px((seg_w - 10.0).max(2.0)), px(1.0)),
                ),
                radius: px(0.5),
                fill: style.surface.opacity(0.35 * dim),
                border: None,
            }));
        }

        hit_regions.push((slice_idx, seg_bounds));
        cursor_x += seg_w + gap;
    }

    if let Some(index) = hovered {
        let slice = &pie.slices[index];
        let pct = full_fractions.get(index).copied().unwrap_or(0.0) * 100.0;
        let rows = vec![
            TooltipRow {
                swatch: Some(style.palette[index % MAX_SERIES]),
                label: SharedString::from("Value"),
                value: SharedString::from(format_tick_label(slice.value)),
            },
            TooltipRow {
                swatch: Some(style.palette[index % MAX_SERIES]),
                label: SharedString::from("Share"),
                value: SharedString::from(format!("{pct:.1}%")),
            },
        ];
        let anchor_x = hit_regions
            .iter()
            .find(|(idx, _)| *idx == index)
            .map(|(_, b)| b.center().x)
            .unwrap_or_else(|| bounds.center().x);
        push_tooltip(
            scene,
            window,
            style,
            slice.label.clone(),
            &rows,
            point(anchor_x, px(track_y + track_h + 4.0)),
            bounds,
        );
    }

    output.hit = Some(AdvancedHitRegion::Segments {
        regions: hit_regions,
    });
}

// ---------------------------------------------------------------------------
// 5. ScatterChart
// ---------------------------------------------------------------------------

fn build_scatter_scene(
    bounds: Bounds<Pixels>,
    scatter: &ScatterData,
    config: &AdvancedChartConfig,
    style: &ChartStyle,
    interaction: &ChartHoverSnapshot,
    window: &mut Window,
    output: &mut AdvancedSceneOutput,
) {
    let scene = &mut output.scene;
    let legend_height = if scatter.datasets.is_empty() {
        0.0
    } else {
        20.0
    };
    let y_label_height = if config.y_label.is_some() { 24.0 } else { 0.0 };
    let x_label_height = if config.x_label.is_some() { 16.0 } else { 0.0 };

    let visible_datasets: Vec<(usize, &ScatterDataset)> = scatter
        .datasets
        .iter()
        .enumerate()
        .filter(|(idx, _)| !interaction.is_hidden(*idx))
        .collect();
    let hovered_legend = interaction
        .hovered_legend
        .filter(|idx| *idx < scatter.datasets.len() && !interaction.is_hidden(*idx));

    draw_legend_with_state(
        bounds,
        scene,
        window,
        style,
        scatter.datasets.iter().map(|ds| ds.name.clone()),
        scatter
            .datasets
            .iter()
            .enumerate()
            .map(|(index, _)| style.palette[index % MAX_SERIES]),
        &interaction.hidden,
        interaction.hovered_legend,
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

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    let mut has_points = false;

    for &(_, ds) in &visible_datasets {
        for pt in &ds.points {
            if !pt.x.is_finite() || !pt.y.is_finite() {
                continue;
            }
            has_points = true;
            x_min = x_min.min(pt.x);
            x_max = x_max.max(pt.x);
            y_min = y_min.min(pt.y);
            y_max = y_max.max(pt.y);
            if let Some(z) = pt.z
                && z.is_finite()
            {
                z_min = z_min.min(z);
                z_max = z_max.max(z);
            }
        }
    }

    let plot_height = (f32::from(bounds.size.height)
        - 6.0
        - y_label_height
        - 18.0
        - x_label_height
        - legend_height
        - 2.0)
        .max(1.0);

    if !has_points {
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

    let (x_low, x_high, x_step) = chart_axis(x_min, x_max, false);
    let (y_low, y_high, y_step) = chart_axis(y_min, y_max, false);
    let mut x_ticks = ticks_with_step(x_low, x_high, x_step);
    if x_ticks.len() > 7 {
        x_ticks = ticks_between(x_low, x_high, 5);
    }
    let mut y_ticks = ticks_with_step(y_low, y_high, y_step);
    if y_ticks.len() > 7 {
        y_ticks = ticks_between(y_low, y_high, 5);
    }

    let shaped_y: Vec<(f64, Option<SceneText>)> = y_ticks
        .iter()
        .map(|tick| {
            (
                *tick,
                shape_line(
                    SharedString::from(format_tick_label(*tick)),
                    &style.axis_text,
                    window,
                ),
            )
        })
        .collect();
    let max_y_w = shaped_y
        .iter()
        .filter_map(|(_, t)| t.as_ref().map(|s| f32::from(s.line.width)))
        .fold(0.0_f32, f32::max);
    let left_margin = (max_y_w + 16.0).clamp(42.0, 84.0);
    let right_margin = 14.0;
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

    if let Some(label) = &config.x_label
        && let Some(scene_text) = shape_line(label.clone(), &style.axis_text, window)
    {
        let width = scene_text.line.width;
        scene.texts.push(SceneText {
            origin: point(
                bounds.left() + (bounds.size.width - width) * 0.5,
                plot.bottom() + px(18.0),
            ),
            ..scene_text
        });
    }

    let plot_top = f32::from(plot.top());
    let plot_left = f32::from(plot.left());
    let plot_w = f32::from(plot.size.width);

    for (tick, shaped) in shaped_y {
        let y = value_y(tick, y_low, y_high, plot_top, plot_height).round() + 0.5;
        scene.items.push(SceneItem::Quad(SceneQuad {
            bounds: Bounds::new(point(plot.left(), px(y)), size(plot.size.width, px(1.0))),
            radius: px(0.0),
            fill: style.grid,
            border: None,
        }));
        if let Some(scene_text) = shaped {
            scene.texts.push(SceneText {
                origin: point(
                    plot.left() - px(8.0) - scene_text.line.width,
                    px(y) - scene_text.line_height * 0.5,
                ),
                ..scene_text
            });
        }
    }

    for tick in x_ticks {
        let x = value_x(tick, x_low, x_high, plot_left, plot_w).round() + 0.5;
        let mut vgrid = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(3.0)]);
        vgrid.move_to(point(px(x), plot.top()));
        vgrid.line_to(point(px(x), plot.bottom()));
        if let Ok(path) = vgrid.build() {
            scene.items.push(SceneItem::Path {
                path,
                color: style.grid.into(),
            });
        }
        if let Some(scene_text) = shape_line(
            SharedString::from(format_tick_label(tick)),
            &style.axis_text,
            window,
        ) {
            let label_w = f32::from(scene_text.line.width);
            let clamped_x = (x - label_w * 0.5).clamp(
                plot_left,
                (f32::from(plot.right()) - label_w).max(plot_left),
            );
            scene.texts.push(SceneText {
                origin: point(px(clamped_x), plot.bottom() + px(4.0)),
                ..scene_text
            });
        }
    }

    // Flatten plotted points from visible datasets for hit-testing
    let mut hit_points: Vec<ScatterHitPoint> = Vec::new();
    for &(dataset_idx, ds) in &visible_datasets {
        for (point_idx, pt) in ds.points.iter().enumerate() {
            if !pt.x.is_finite() || !pt.y.is_finite() {
                continue;
            }
            let px_x = value_x(pt.x, x_low, x_high, plot_left, plot_w);
            let px_y = value_y(pt.y, y_low, y_high, plot_top, plot_height);
            hit_points.push(ScatterHitPoint {
                pos: (px_x, px_y),
                dataset_idx,
                point_idx,
            });
        }
    }

    let hovered = interaction.index.filter(|index| *index < hit_points.len());
    let hovered_dataset = hovered_legend.or_else(|| hovered.map(|idx| hit_points[idx].dataset_idx));

    for (flat_idx, hp) in hit_points.iter().enumerate() {
        let pt = scatter.datasets[hp.dataset_idx].points[hp.point_idx];
        let base_color = style.palette[hp.dataset_idx % MAX_SERIES];
        let dim = match hovered_dataset {
            Some(ds_idx) if ds_idx != hp.dataset_idx => 0.25,
            _ => 1.0,
        };
        let is_hovered = hovered == Some(flat_idx);
        let base_r = match pt.z {
            Some(z) if z.is_finite() && z_max > z_min => {
                3.5 + ((z - z_min) / (z_max - z_min)).clamp(0.0, 1.0) as f32 * 5.5
            }
            _ => 4.2,
        };
        let r = if is_hovered { base_r * 1.45 } else { base_r };
        let (px_x, px_y) = hp.pos;

        if is_hovered {
            scene.overlay_items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(px(px_x - (r + 5.0)), px(px_y - (r + 5.0))),
                    size(px((r + 5.0) * 2.0), px((r + 5.0) * 2.0)),
                ),
                radius: px(r + 5.0),
                fill: base_color.opacity(0.22),
                border: None,
            }));
            scene.overlay_items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(px(px_x - r), px(px_y - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                ),
                radius: px(r),
                fill: base_color,
                border: Some(style.surface),
            }));
        } else {
            scene.series_items.push(SceneItem::Quad(SceneQuad {
                bounds: Bounds::new(
                    point(px(px_x - r), px(px_y - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                ),
                radius: px(r),
                fill: base_color.opacity(0.85 * dim),
                border: None,
            }));
        }
    }

    if let Some(flat_idx) = hovered {
        let hp = &hit_points[flat_idx];
        let ds = &scatter.datasets[hp.dataset_idx];
        let pt = ds.points[hp.point_idx];
        let color = style.palette[hp.dataset_idx % MAX_SERIES];
        let mut rows = vec![
            TooltipRow {
                swatch: Some(color),
                label: config
                    .x_label
                    .clone()
                    .unwrap_or_else(|| SharedString::from("X")),
                value: SharedString::from(format_tick_label(pt.x)),
            },
            TooltipRow {
                swatch: Some(color),
                label: config
                    .y_label
                    .clone()
                    .unwrap_or_else(|| SharedString::from("Y")),
                value: SharedString::from(format_tick_label(pt.y)),
            },
        ];
        if let Some(z) = pt.z
            && z.is_finite()
        {
            rows.push(TooltipRow {
                swatch: Some(color),
                label: SharedString::from("Size"),
                value: SharedString::from(format_tick_label(z)),
            });
        }
        push_tooltip(
            scene,
            window,
            style,
            ds.name.clone(),
            &rows,
            point(px(hp.pos.0 + 12.0), px(hp.pos.1 - 12.0)),
            bounds,
        );
    }

    output.hit = Some(AdvancedHitRegion::Scatter {
        plot,
        points: hit_points,
        snap_radius: 26.0,
    });
}

// ---------------------------------------------------------------------------
// Shared geometry helpers
// ---------------------------------------------------------------------------

fn series_value_range(
    visible_series: &[(usize, &ChartSeries)],
    count: usize,
    stacked: bool,
) -> (f64, f64, bool) {
    let mut raw_min = f64::INFINITY;
    let mut raw_max = f64::NEG_INFINITY;
    if stacked {
        for index in 0..count {
            let mut positive = 0.0_f64;
            let mut negative = 0.0_f64;
            let mut any = false;
            for &(_, entry) in visible_series {
                if let Some(value) = entry.values.get(index).copied().flatten() {
                    any = true;
                    if value >= 0.0 {
                        positive += value;
                    } else {
                        negative += value;
                    }
                }
            }
            if any {
                raw_min = raw_min.min(negative);
                raw_max = raw_max.max(positive);
            }
        }
    } else {
        for &(_, entry) in visible_series {
            for value in entry.values.iter().flatten() {
                raw_min = raw_min.min(*value);
                raw_max = raw_max.max(*value);
            }
        }
    }
    (raw_min, raw_max, raw_min.is_finite() && raw_max.is_finite())
}

fn rounded_rect_path(bounds: Bounds<Pixels>, radii: [f32; 4]) -> Option<Path<Pixels>> {
    let x0 = f32::from(bounds.left());
    let y0 = f32::from(bounds.top());
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let max_r = (w * 0.5).min(h * 0.5);
    let [tl, tr, br, bl] = radii.map(|r| r.max(0.0).min(max_r));

    let mut builder = PathBuilder::fill();
    builder.move_to(point(px(x0 + tl), px(y0)));
    builder.line_to(point(px(x0 + w - tr), px(y0)));
    if tr > 0.0 {
        builder.arc_to(
            point(px(tr), px(tr)),
            px(0.0),
            false,
            true,
            point(px(x0 + w), px(y0 + tr)),
        );
    }
    builder.line_to(point(px(x0 + w), px(y0 + h - br)));
    if br > 0.0 {
        builder.arc_to(
            point(px(br), px(br)),
            px(0.0),
            false,
            true,
            point(px(x0 + w - br), px(y0 + h)),
        );
    }
    builder.line_to(point(px(x0 + bl), px(y0 + h)));
    if bl > 0.0 {
        builder.arc_to(
            point(px(bl), px(bl)),
            px(0.0),
            false,
            true,
            point(px(x0), px(y0 + h - bl)),
        );
    }
    builder.line_to(point(px(x0), px(y0 + tl)));
    if tl > 0.0 {
        builder.arc_to(
            point(px(tl), px(tl)),
            px(0.0),
            false,
            true,
            point(px(x0 + tl), px(y0)),
        );
    }
    builder.close();
    builder.build().ok()
}

// ---------------------------------------------------------------------------
// Component specs (matching genui-lib/Charts/*.ts positional parameter order)
// ---------------------------------------------------------------------------

fn labels_array_prop(description: &str) -> TypedProp {
    let mut prop = TypedProp::new("labels", array_of(typed_schema("string")), "string[]");
    prop.description = Some(description.to_owned());
    prop
}

fn axis_label_prop(name: &str, description: &str) -> TypedProp {
    let mut prop = optional(TypedProp::new(name, typed_schema("string"), "string"));
    prop.description = Some(description.to_owned());
    prop
}

fn horizontal_bar_spec() -> ComponentSpec {
    let labels = labels_array_prop("Category labels, top to bottom");
    let series = TypedProp::new("series", array_of(ref_schema("Series")), "Series[]");
    let mut variant = optional(TypedProp::new(
        "variant",
        string_enum(&["grouped", "stacked"]),
        "\"grouped\" | \"stacked\"",
    ));
    variant.description = Some("Grouped (default) or stacked horizontal bars".to_owned());
    let x_label = axis_label_prop("xLabel", "Optional x-axis title");
    let y_label = axis_label_prop("yLabel", "Optional y-axis title");
    ComponentSpec::new(
        "HorizontalBarChart",
        Some(
            "Horizontal bars; prefer when category labels are long or for ranked lists".to_owned(),
        ),
        vec![labels, series, variant, x_label, y_label],
    )
}

fn radar_spec() -> ComponentSpec {
    let labels = labels_array_prop("Axis labels around the radar perimeter");
    let series = TypedProp::new("series", array_of(ref_schema("Series")), "Series[]");
    ComponentSpec::new(
        "RadarChart",
        Some(
            "Spider/web chart; use for comparing multiple variables across one or more entities"
                .to_owned(),
        ),
        vec![labels, series],
    )
}

fn radial_spec() -> ComponentSpec {
    let labels = labels_array_prop("Category labels for concentric rings");
    let values = TypedProp::new("values", array_of(typed_schema("number")), "number[]");
    ComponentSpec::new(
        "RadialChart",
        Some(
            "Radial bars; use plucked arrays: RadialChart(data.categories, data.values)".to_owned(),
        ),
        vec![labels, values],
    )
}

fn single_stacked_bar_spec() -> ComponentSpec {
    let labels = labels_array_prop("Segment labels");
    let values = TypedProp::new("values", array_of(typed_schema("number")), "number[]");
    ComponentSpec::new(
        "SingleStackedBarChart",
        Some(
            "Single horizontal stacked bar; use plucked arrays: SingleStackedBarChart(data.categories, data.values)"
                .to_owned(),
        ),
        vec![labels, values],
    )
}

fn scatter_series_spec() -> ComponentSpec {
    let name = TypedProp::new("name", typed_schema("string"), "string");
    let points = TypedProp::new("points", array_of(ref_schema("Point")), "Point[]");
    ComponentSpec::new(
        "ScatterSeries",
        Some("Named dataset".to_owned()),
        vec![name, points],
    )
}

fn scatter_spec() -> ComponentSpec {
    let datasets = TypedProp::new(
        "datasets",
        array_of(ref_schema("ScatterSeries")),
        "ScatterSeries[]",
    );
    let x_label = axis_label_prop("xLabel", "Optional x-axis title");
    let y_label = axis_label_prop("yLabel", "Optional y-axis title");
    ComponentSpec::new(
        "ScatterChart",
        Some("X/Y scatter plot; use for correlations, distributions, and clustering".to_owned()),
        vec![datasets, x_label, y_label],
    )
}
