//! Tests for the additional chart components (`HorizontalBarChart`,
//! `RadarChart`, `RadialChart`, `SingleStackedBarChart`, `ScatterChart`,
//! `ScatterSeries`): registration, positional signatures, pure geometry/data
//! edge cases, and live GPUI rendering (`#[gpui::test]`).

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Entity, TestAppContext, VisualTestContext, div, point, px, size};
use openui_gpui::{ElementNode, OpenUiView, Value};
use openui_gpui_ui::components::advanced_charts::{
    nearest_scatter_index, radar_axis_angle, radar_axis_at, radar_present_runs, radial_ring_bounds,
    read_chart_data_or_tabular, read_scatter_data, value_x,
};
use openui_gpui_ui::{ThemeMode, default_library, init};

const ROOT_SELECTOR: &str = "openui-advanced-charts-root";

fn signature(library: &openui_gpui::OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

#[test]
fn advanced_chart_components_are_registered_with_exact_signatures() {
    let library = default_library().expect("default library builds");

    for name in [
        "HorizontalBarChart",
        "RadarChart",
        "RadialChart",
        "SingleStackedBarChart",
        "ScatterChart",
        "ScatterSeries",
        "Series",
        "Slice",
        "Point",
    ] {
        assert!(
            library.library().component(name).is_some(),
            "missing component spec for {name}"
        );
        assert!(
            library.renderer(name).is_some(),
            "missing renderer for {name}"
        );
    }

    assert_eq!(
        signature(&library, "HorizontalBarChart"),
        "HorizontalBarChart(labels: string[], series: Series[], variant?: \"grouped\" | \"stacked\", xLabel?: string, yLabel?: string)"
    );
    assert_eq!(
        signature(&library, "RadarChart"),
        "RadarChart(labels: string[], series: Series[])"
    );
    assert_eq!(
        signature(&library, "RadialChart"),
        "RadialChart(labels: string[], values: number[])"
    );
    assert_eq!(
        signature(&library, "SingleStackedBarChart"),
        "SingleStackedBarChart(labels: string[], values: number[])"
    );
    assert_eq!(
        signature(&library, "ScatterChart"),
        "ScatterChart(datasets: ScatterSeries[], xLabel?: string, yLabel?: string)"
    );
    assert_eq!(
        signature(&library, "ScatterSeries"),
        "ScatterSeries(name: string, points: Point[])"
    );
}

#[test]
fn value_x_handles_normal_degenerate_and_non_finite_inputs() {
    assert!((value_x(0.0, 0.0, 100.0, 10.0, 200.0) - 10.0).abs() < 1e-5);
    assert!((value_x(50.0, 0.0, 100.0, 10.0, 200.0) - 110.0).abs() < 1e-5);
    assert!((value_x(100.0, 0.0, 100.0, 10.0, 200.0) - 210.0).abs() < 1e-5);
    assert!((value_x(-50.0, -100.0, 100.0, 0.0, 400.0) - 100.0).abs() < 1e-5);

    // Clamped & safe for degenerate / non-finite spans
    assert_eq!(value_x(250.0, 0.0, 100.0, 10.0, 200.0), 210.0);
    assert_eq!(value_x(5.0, 5.0, 5.0, 10.0, 200.0), 110.0);
    assert!(value_x(f64::NAN, 0.0, 100.0, 10.0, 200.0).is_finite());
    assert!(value_x(10.0, f64::NEG_INFINITY, 100.0, 10.0, 200.0).is_finite());
}

#[test]
fn radar_geometry_angles_runs_and_hit_testing() {
    assert!((radar_axis_angle(0, 4) - (-PI / 2.0)).abs() < 1e-5);
    assert!((radar_axis_angle(1, 4) - 0.0).abs() < 1e-5);
    assert!((radar_axis_angle(2, 4) - (PI / 2.0)).abs() < 1e-5);
    assert!((radar_axis_angle(3, 4) - PI).abs() < 1e-5);
    assert!((radar_axis_angle(0, 0) - (-PI / 2.0)).abs() < 1e-5);

    assert_eq!(radar_present_runs(&[true, true, true]), None);
    assert_eq!(
        radar_present_runs(&[true, false, true, true, false]),
        Some(vec![vec![2, 3], vec![0]])
    );
    assert_eq!(radar_present_runs(&[false, false]), Some(vec![]));

    assert_eq!(radar_axis_at(0.0, -40.0, 100.0, 4), Some(0));
    assert_eq!(radar_axis_at(40.0, 0.0, 100.0, 4), Some(1));
    assert_eq!(radar_axis_at(0.0, 40.0, 100.0, 4), Some(2));
    assert_eq!(radar_axis_at(-40.0, 0.0, 100.0, 4), Some(3));
    assert_eq!(radar_axis_at(200.0, 0.0, 100.0, 4), None);
    assert_eq!(radar_axis_at(f32::NAN, 0.0, 100.0, 4), None);
    assert_eq!(radar_axis_at(10.0, 10.0, 100.0, 0), None);
    assert!((TAU - PI * 2.0).abs() < 1e-6);
}

#[test]
fn radial_ring_bounds_and_scatter_nearest_hit_behave_safely() {
    let (i0, o0) = radial_ring_bounds(20.0, 100.0, 0, 4, 4.0);
    let (i1, o1) = radial_ring_bounds(20.0, 100.0, 1, 4, 4.0);
    assert!(i0 >= 20.0 && o0 > i0);
    assert!(i1 > o0 && o1 <= 100.0);
    assert_eq!(radial_ring_bounds(20.0, 100.0, 0, 0, 4.0), (20.0, 20.0));
    assert_eq!(radial_ring_bounds(80.0, 20.0, 0, 3, 4.0), (80.0, 80.0));

    let pts = vec![(10.0, 10.0), (50.0, 50.0), (f32::NAN, 20.0)];
    assert_eq!(nearest_scatter_index(&pts, (12.0, 13.0), 20.0), Some(0));
    assert_eq!(nearest_scatter_index(&pts, (48.0, 52.0), 20.0), Some(1));
    assert_eq!(nearest_scatter_index(&pts, (150.0, 150.0), 20.0), None);
    assert_eq!(nearest_scatter_index(&pts, (f32::NAN, 10.0), 20.0), None);
}

#[test]
fn scatter_and_tabular_data_readers_handle_edge_cases() {
    let pt_valid = Value::Element(Arc::new(ElementNode::new(
        "Point",
        [
            ("x".to_owned(), Value::Number(10.0)),
            ("y".to_owned(), Value::Number(20.0)),
            ("z".to_owned(), Value::Number(5.0)),
        ]
        .into_iter()
        .collect(),
    )));
    let pt_nan = Value::Element(Arc::new(ElementNode::new(
        "Point",
        [
            ("x".to_owned(), Value::Number(f64::NAN)),
            ("y".to_owned(), Value::Number(20.0)),
        ]
        .into_iter()
        .collect(),
    )));
    let ds = Value::Element(Arc::new(ElementNode::new(
        "ScatterSeries",
        [
            ("name".to_owned(), Value::string("Alpha")),
            ("points".to_owned(), Value::array(vec![pt_valid, pt_nan])),
        ]
        .into_iter()
        .collect(),
    )));
    let scatter_el = ElementNode::new(
        "ScatterChart",
        [("datasets".to_owned(), Value::array(vec![ds]))]
            .into_iter()
            .collect(),
    );
    let parsed = read_scatter_data(&scatter_el);
    assert_eq!(parsed.datasets.len(), 1);
    assert_eq!(parsed.datasets[0].name.as_ref(), "Alpha");
    assert_eq!(parsed.datasets[0].points.len(), 1);
    assert_eq!(parsed.datasets[0].points[0].x, 10.0);
    assert_eq!(parsed.datasets[0].points[0].y, 20.0);
    assert_eq!(parsed.datasets[0].points[0].z, Some(5.0));

    // Tabular query rows
    let tabular_el = ElementNode::new(
        "HorizontalBarChart",
        [
            (
                "labels".to_owned(),
                Value::array(vec![
                    Value::string("day"),
                    Value::string("views"),
                    Value::string("users"),
                ]),
            ),
            (
                "series".to_owned(),
                Value::array(vec![
                    Value::array(vec![
                        Value::string("Mon"),
                        Value::Number(100.0),
                        Value::Number(50.0),
                    ]),
                    Value::array(vec![Value::string("Tue"), Value::Null, Value::Number(75.0)]),
                ]),
            ),
        ]
        .into_iter()
        .collect(),
    );
    let chart_data = read_chart_data_or_tabular(&tabular_el);
    assert_eq!(chart_data.labels.len(), 2);
    assert_eq!(chart_data.labels[0].as_ref(), "Mon");
    assert_eq!(chart_data.series.len(), 2);
    assert_eq!(chart_data.series[0].name.as_ref(), "views");
    assert_eq!(chart_data.series[0].values, vec![Some(100.0), None]);
    assert_eq!(chart_data.series[1].name.as_ref(), "users");
    assert_eq!(chart_data.series[1].values, vec![Some(50.0), Some(75.0)]);

    // Plain object dataset fallback in ScatterChart
    let obj_scatter = ElementNode::new(
        "ScatterChart",
        [(
            "datasets".to_owned(),
            Value::array(vec![Value::object(
                [
                    ("name".to_owned(), Value::string("Objs")),
                    (
                        "points".to_owned(),
                        Value::array(vec![
                            Value::object(
                                [
                                    ("x".to_owned(), Value::Number(1.0)),
                                    ("y".to_owned(), Value::Number(2.0)),
                                ]
                                .into_iter()
                                .collect(),
                            ),
                            Value::object(
                                [
                                    ("x".to_owned(), Value::Null),
                                    ("y".to_owned(), Value::Number(5.0)),
                                ]
                                .into_iter()
                                .collect(),
                            ),
                        ]),
                    ),
                ]
                .into_iter()
                .collect(),
            )]),
        )]
        .into_iter()
        .collect(),
    );
    let parsed_obj = read_scatter_data(&obj_scatter);
    assert_eq!(parsed_obj.datasets.len(), 1);
    assert_eq!(parsed_obj.datasets[0].points.len(), 1);
    assert_eq!(parsed_obj.datasets[0].points[0].x, 1.0);
    assert_eq!(parsed_obj.datasets[0].points[0].y, 2.0);
}

// ---------------------------------------------------------------------------
// GPUI live render tests
// ---------------------------------------------------------------------------

fn mount_view(
    cx: &mut TestAppContext,
    mode: ThemeMode,
) -> (Entity<OpenUiView>, &mut VisualTestContext) {
    cx.update(|cx| init(cx, mode));
    let library = default_library().expect("default library builds");
    cx.add_window_view(move |_, cx| OpenUiView::new(library, cx))
}

fn paint_and_verify(
    view: &Entity<OpenUiView>,
    cx: &mut VisualTestContext,
    program: &str,
    context: &str,
) {
    view.update(cx, |view, cx| {
        view.set_source(program, false, cx);
    });
    cx.run_until_parked();

    for frame in 0..2 {
        let view_clone = view.clone();
        let _ = cx.draw(
            point(px(0.0), px(0.0)),
            size(px(900.0), px(1400.0)),
            move |_, _| {
                div()
                    .size_full()
                    .debug_selector(|| ROOT_SELECTOR.to_owned())
                    .child(view_clone.clone())
            },
        );
        let bounds = cx
            .debug_bounds(ROOT_SELECTOR)
            .unwrap_or_else(|| panic!("{context} (frame {frame}): root was not laid out"));
        assert!(
            bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
            "{context} (frame {frame}): root bounds are empty: {bounds:?}"
        );

        view.read_with(cx, |view, _cx| {
            assert!(
                view.errors().is_empty(),
                "{context} (frame {frame}): evaluation errors: {:#?}",
                view.errors()
            );
            assert!(
                view.render_errors().is_empty(),
                "{context} (frame {frame}): render errors: {:#?}",
                view.render_errors()
            );
            assert!(
                view.runtime().update().tree.is_some(),
                "{context} (frame {frame}): missing runtime tree"
            );
        });
    }
}

#[gpui::test]
fn renders_all_advanced_charts_and_hover_cleanly(cx: &mut TestAppContext) {
    let (view, visual) = mount_view(cx, ThemeMode::Light);

    let program = r#"
root = Stack([hbarGrouped, hbarStacked, radar, radial, singleStacked, scatter], "column", "l")

hbarGrouped = HorizontalBarChart(["Engineering", "Design", "Marketing", "Sales"], [Series("Q1", [120, 80, 95, 140]), Series("Q2", [150, 90, 110, 165])], "grouped", "Revenue ($k)", "Department")
hbarStacked = HorizontalBarChart(["North", "South", "East"], [Series("Online", [40, -15, 65]), Series("Retail", [30, 25, 45])], "stacked")

radar = RadarChart(["Speed", "Reliability", "Security", "UX", "Cost"], [Series("Model A", [85, 90, 78, 92, 65]), Series("Model B", [72, 82, 95, null, 88])])

radial = RadialChart(["Compute", "Storage", "Network", "Memory"], [84, 62, 45, 91])

singleStacked = SingleStackedBarChart(["Used", "Cached", "Free"], [45, 25, 30])

scatter = ScatterChart([ScatterSeries("Cluster A", [Point(10, 25, 4), Point(22, 48, 8), Point(35, 62)]), ScatterSeries("Cluster B", [Point(18, 15), Point(42, 30), Point(55, 75, 12)])], "Latency (ms)", "Throughput")
"#;

    paint_and_verify(&view, visual, program, "all advanced charts");

    // Simulate mouse movement across the painted viewport to exercise hit-testing & tooltips
    for y in [120.0_f32, 460.0, 760.0, 1020.0, 1250.0] {
        visual.simulate_mouse_move(point(px(260.0), px(y)), None, Default::default());
        let view_clone = view.clone();
        let _ = visual.draw(
            point(px(0.0), px(0.0)),
            size(px(900.0), px(1400.0)),
            move |_, _| div().size_full().child(view_clone.clone()),
        );
    }

    // Hover and click bottom legend area on RadarChart / HorizontalBarChart to exercise legend toggle
    visual.simulate_mouse_move(point(px(410.0), px(815.0)), None, Default::default());
    visual.simulate_mouse_down(
        point(px(410.0), px(815.0)),
        gpui::MouseButton::Left,
        Default::default(),
    );
    visual.simulate_mouse_up(
        point(px(410.0), px(815.0)),
        gpui::MouseButton::Left,
        Default::default(),
    );
    let view_clone = view.clone();
    let _ = visual.draw(
        point(px(0.0), px(0.0)),
        size(px(900.0), px(1400.0)),
        move |_, _| div().size_full().child(view_clone.clone()),
    );
    visual.run_until_parked();
}

#[gpui::test]
fn handles_empty_nan_huge_and_dark_theme_inputs_without_panicking(cx: &mut TestAppContext) {
    let (view, visual) = mount_view(cx, ThemeMode::Dark);

    let edge_program = r#"
root = Stack([emptyHbar, emptyRadar, emptyRadial, emptyStacked, emptyScatter, hugeRadial, negHbar], "column", "m")

emptyHbar = HorizontalBarChart([], [])
emptyRadar = RadarChart([], [])
emptyRadial = RadialChart(["A", "B"], [0, 0])
emptyStacked = SingleStackedBarChart([], [])
emptyScatter = ScatterChart([])

hugeRadial = RadialChart(["Huge", "Tiny"], [1000000000000, 1])
negHbar = HorizontalBarChart(["Loss", "Even"], [Series("Net", [-500000, 0])])
"#;

    paint_and_verify(&view, visual, edge_program, "dark theme edge cases");
}

#[gpui::test]
fn streaming_and_variant_formats_paint_cleanly(cx: &mut TestAppContext) {
    let (view, visual) = mount_view(cx, ThemeMode::Light);

    view.update(visual, |view, cx| {
        view.set_source("root = Stack([", true, cx)
    });
    for chunk in [
        "hbar, radar1, radar2, radial1, stackedZero, scatter1])",
        r#"
hbar = HorizontalBarChart(["Mon", "Tue"], [Series("Views", [100, null]), Series("Users", [50, 75])], "stacked")"#,
        r#"
radar1 = RadarChart(["Only"], [Series("S", [10])])"#,
        r#"
radar2 = RadarChart(["A", "B"], [Series("S", [10, 20])])"#,
        r#"
radial1 = RadialChart(["One", "Two"], [30, 70])"#,
        r#"
stackedZero = SingleStackedBarChart(["Zero", "Active", "Neg"], [0, 80, -10])"#,
        r#"
scatter1 = ScatterChart([ScatterSeries("Objs", [Point(1, 2), Point(4, 8, 3)])], "X", "Y")"#,
    ] {
        view.update(visual, |view, cx| view.push_chunk(chunk, cx));
        let view_clone = view.clone();
        let _ = visual.draw(
            point(px(0.0), px(0.0)),
            size(px(900.0), px(1400.0)),
            move |_, _| {
                div()
                    .size_full()
                    .debug_selector(|| ROOT_SELECTOR.to_owned())
                    .child(view_clone.clone())
            },
        );
        let bounds = visual
            .debug_bounds(ROOT_SELECTOR)
            .expect("streaming root laid out");
        assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
        view.read_with(visual, |view, _cx| {
            assert!(
                view.render_errors().is_empty(),
                "streaming render errors: {:#?}",
                view.render_errors()
            );
        });
    }

    view.update(visual, |view, cx| view.finish_stream(cx));
    visual.run_until_parked();
    view.read_with(visual, |view, _cx| {
        assert!(
            view.errors().is_empty(),
            "post-stream eval errors: {:#?}",
            view.errors()
        );
        assert!(
            view.render_errors().is_empty(),
            "post-stream render errors: {:#?}",
            view.render_errors()
        );
    });
}
