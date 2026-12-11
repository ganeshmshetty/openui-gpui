//! Pure chart geometry tests: tick selection, label formatting, slice math and
//! plot coordinate mapping. These avoid a window, so they run on every CI host.

use openui_gpui_ui::components::charts::{
    LineVariant, category_x, chart_bounds, clamp_tooltip_position, format_tick_label,
    interpolate_line_points, nice_number, nice_ticks, slice_fractions, value_y,
};

fn assert_ascending(values: &[f64]) {
    for pair in values.windows(2) {
        assert!(pair[0] <= pair[1], "ticks are not ascending: {:?}", values);
    }
}

#[test]
fn nice_numbers_use_one_two_two_and_a_half_five_and_ten() {
    assert!((nice_number(0.8) - 1.0).abs() < 1e-9);
    assert!((nice_number(1.4) - 2.0).abs() < 1e-9);
    assert!((nice_number(2.2) - 2.5).abs() < 1e-9);
    assert!((nice_number(4.2) - 5.0).abs() < 1e-9);
    assert!((nice_number(7.0) - 10.0).abs() < 1e-9);
    assert_eq!(nice_number(0.0), 1.0);
    assert_eq!(nice_number(f64::NAN), 1.0);
}

#[test]
fn ticks_cover_the_data_and_are_rounded() {
    let ticks = nice_ticks(0.0, 87.0, 5);
    assert!(ticks.len() >= 2);
    assert_ascending(&ticks);
    assert_eq!(ticks[0], 0.0);
    assert!(*ticks.last().unwrap() >= 87.0);
    assert!(ticks.iter().all(|value| value.is_finite()));
}

#[test]
fn empty_and_degenerate_ranges_still_produce_ticks() {
    for (min, max) in [(0.0, 0.0), (5.0, 5.0), (-3.0, -3.0)] {
        let ticks = nice_ticks(min, max, 5);
        assert!(ticks.len() >= 2, "ticks for {min}..{max}");
        assert_ascending(&ticks);
        assert!(ticks.iter().all(|value| value.is_finite()));
    }
    assert!(!nice_ticks(f64::NAN, f64::INFINITY, 4).is_empty());
}

#[test]
fn bounds_include_zero_for_bars_but_not_lines() {
    let bars = chart_bounds(100.0, 187.0, true);
    assert!(bars.0 <= 0.0 && bars.1 >= 187.0);
    let lines = chart_bounds(100.0, 187.0, false);
    assert!(lines.0 > 0.0 && lines.1 >= 187.0);
    assert!(lines.0 > bars.0);
}

#[test]
fn percentage_labels_are_compact_and_round() {
    assert_eq!(format_tick_label(0.0), "0");
    assert_eq!(format_tick_label(-0.0), "0");
    assert_eq!(format_tick_label(12.0), "12");
    assert_eq!(format_tick_label(1_200.0), "1.2k");
    assert_eq!(format_tick_label(1_000.0), "1k");
    assert_eq!(format_tick_label(2_500_000.0), "2.5M");
    assert_eq!(format_tick_label(-1_500_000_000.0), "-1.5B");
    assert_eq!(format_tick_label(2_500_000_000_000.0), "2.5T");
    assert_eq!(format_tick_label(0.0025), "0.0025");
    assert_eq!(format_tick_label(-0.005), "-0.005");
    assert_eq!(format_tick_label(f64::NAN), "\u{2014}");
}

#[test]
fn slice_fractions_clamp_negatives_and_handle_empty_totals() {
    let fractions = slice_fractions(&[1.0, 1.0, 2.0]);
    assert_eq!(fractions.len(), 3);
    assert!((fractions[0] - 0.25).abs() < 1e-6);
    assert!((fractions[1] - 0.25).abs() < 1e-6);
    assert!((fractions[2] - 0.5).abs() < 1e-6);

    let clamped = slice_fractions(&[3.0, -1.0]);
    assert!((clamped[0] - 1.0).abs() < 1e-6);
    assert_eq!(clamped[1], 0.0);

    assert!(slice_fractions(&[]).is_empty());
    assert!(slice_fractions(&[0.0, 0.0]).is_empty());
    assert!(slice_fractions(&[f64::NAN]).is_empty());
}

#[test]
fn category_and_value_mapping_stay_inside_the_plot() {
    assert!((category_x(0, 4, 10.0, 400.0) - 60.0).abs() < 1e-6);
    assert!((category_x(3, 4, 10.0, 400.0) - 360.0).abs() < 1e-6);
    assert_eq!(category_x(0, 0, 10.0, 400.0), 210.0);

    assert!((value_y(0.0, 0.0, 100.0, 20.0, 200.0) - 220.0).abs() < 1e-6);
    assert!((value_y(100.0, 0.0, 100.0, 20.0, 200.0) - 20.0).abs() < 1e-6);
    assert!((value_y(50.0, 0.0, 100.0, 20.0, 200.0) - 120.0).abs() < 1e-6);

    // Clamped, never NaN/panic, even for out-of-range or degenerate spans.
    assert_eq!(value_y(200.0, 0.0, 100.0, 20.0, 200.0), 20.0);
    let degenerate = value_y(5.0, 5.0, 5.0, 0.0, 100.0);
    assert!(degenerate.is_finite());
}

#[test]
fn line_variant_and_interpolation_handle_linear_natural_and_step() {
    assert_eq!(LineVariant::from_prop(Some("step")), LineVariant::Step);
    assert_eq!(
        LineVariant::from_prop(Some("natural")),
        LineVariant::Natural
    );
    assert_eq!(LineVariant::from_prop(Some("linear")), LineVariant::Linear);
    assert_eq!(LineVariant::from_prop(None), LineVariant::Linear);

    let pts = vec![(0.0_f32, 100.0_f32), (50.0, 40.0), (100.0, 80.0)];

    let linear = interpolate_line_points(&pts, LineVariant::Linear);
    assert_eq!(linear, pts);

    let step = interpolate_line_points(&pts, LineVariant::Step);
    assert_eq!(
        step,
        vec![
            (0.0, 100.0),
            (50.0, 100.0),
            (50.0, 40.0),
            (100.0, 40.0),
            (100.0, 80.0),
        ]
    );

    let natural = interpolate_line_points(&pts, LineVariant::Natural);
    assert!(natural.len() > pts.len());
    assert_eq!(natural.first(), pts.first());
    assert_eq!(natural.last(), pts.last());
    assert!(natural.iter().all(|(x, y)| x.is_finite() && y.is_finite()));
}

#[test]
fn zero_bar_range_stays_non_negative_and_tooltip_clamps_inside_bounds() {
    let (low, high) = chart_bounds(0.0, 0.0, true);
    assert_eq!(low, 0.0);
    assert!(high >= 1.0);

    // Normal placement inside 400x200 bounds
    let (x, y, w) = clamp_tooltip_position(100.0, 40.0, 120.0, 50.0, 0.0, 0.0, 400.0, 200.0, 28.0);
    assert_eq!((x, y, w), (100.0, 40.0, 120.0));

    // Right & bottom edge flip + clamp
    let (x, y, w) = clamp_tooltip_position(380.0, 180.0, 120.0, 50.0, 0.0, 0.0, 400.0, 200.0, 28.0);
    assert!(x >= 4.0 && x + w <= 396.0);
    assert!(y >= 4.0 && y + 50.0 <= 196.0);

    // Narrow container clamps tooltip width instead of overflowing
    let (x, y, w) = clamp_tooltip_position(40.0, 30.0, 160.0, 50.0, 0.0, 0.0, 80.0, 100.0, 28.0);
    assert_eq!(w, 72.0);
    assert!(x >= 4.0 && x + w <= 76.0);
    assert!(y >= 4.0 && y + 50.0 <= 96.0);
}
