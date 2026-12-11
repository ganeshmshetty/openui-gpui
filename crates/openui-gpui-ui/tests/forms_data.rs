//! Tests for `DatePicker`, `EditableTable`, and `EntityList`.
//!
//! Covers registration in `default_library()`, positional signatures matching
//! React's `schema.ts`, pure calendar math, form validation & `$binding`,
//! editable table data helpers, and GPUI headless rendering + interactions.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Entity, Modifiers, TestAppContext, VisualContext, VisualTestContext, div, point, px, size};
use indexmap::IndexMap;
use openui_gpui::core::eval::Evaluator;
use openui_gpui::core::parse::{ParseOptions, parse_with_options};
use openui_gpui::{ElementNode, OpenUiEvent, OpenUiLibrary, OpenUiView, PropMap, Value};
use openui_gpui_ui::components::advanced_data::{
    DateRangeValue, EditableCellType, EditableRowData, SimpleDate, count_changed_cells,
    date_from_unix_days, days_in_month, is_leap_year, month_grid, month_name, month_short_name,
    parse_editable_columns, parse_editable_number, parse_editable_rows, rows_to_value, weekday_sun0,
};
use openui_gpui_ui::{ThemeMode, default_library, default_prompt, init};

const ROOT_SELECTOR: &str = "forms-data-test-root";

fn signature(library: &OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

fn evaluate_root(library: &Arc<OpenUiLibrary>, source: &str) -> Arc<ElementNode> {
    let program = parse_with_options(
        source,
        &ParseOptions {
            root_component: None,
            streaming: false,
        },
    );
    assert!(
        program.meta.errors.is_empty(),
        "parse errors: {:#?}",
        program.meta.errors
    );
    let mut evaluator = Evaluator::new(library.library(), &program);
    let output = evaluator.evaluate_entry();
    assert!(
        output.errors.is_empty(),
        "evaluation errors: {:#?}",
        output.errors
    );
    output.root.expect("evaluated root")
}

fn mount(cx: &mut TestAppContext) -> (Entity<OpenUiView>, &mut VisualTestContext) {
    cx.update(|cx| init(cx, ThemeMode::Light));
    let library = default_library().expect("default library builds");
    let (view, cx) = cx.add_window_view(move |_, cx| OpenUiView::new(library, cx));
    cx.simulate_window_resize(cx.window_handle(), size(px(960.0), px(1200.0)));
    (view, cx)
}

fn draw_window(view: &Entity<OpenUiView>, cx: &mut VisualTestContext, label: &str) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear());
    assert_clean(view, cx, label);
}

fn paint(view: &Entity<OpenUiView>, cx: &mut VisualTestContext) -> Option<gpui::Bounds<gpui::Pixels>> {
    let view = view.clone();
    let _ = cx.draw(
        point(px(0.0), px(0.0)),
        size(px(960.0), px(1200.0)),
        move |_, _| {
            div()
                .size_full()
                .debug_selector(|| ROOT_SELECTOR.to_owned())
                .child(view.clone())
        },
    );
    cx.debug_bounds(ROOT_SELECTOR)
}

fn assert_clean(view: &Entity<OpenUiView>, cx: &mut VisualTestContext, label: &str) {
    view.read_with(cx, |view, _cx| {
        assert!(
            view.errors().is_empty(),
            "{label}: evaluation errors: {:#?}",
            view.errors()
        );
        assert!(
            view.render_errors().is_empty(),
            "{label}: render errors: {:#?}",
            view.render_errors()
        );
        assert!(
            view.runtime().update().tree.is_some(),
            "{label}: missing tree"
        );
    });
}

fn assert_painted(bounds: Option<gpui::Bounds<gpui::Pixels>>, label: &str) {
    let bounds = bounds.unwrap_or_else(|| panic!("{label}: root not laid out"));
    assert!(
        bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
        "{label}: empty bounds {bounds:?}"
    );
}

#[test]
fn components_are_registered_and_signatures_match_reference() {
    let library = default_library().expect("default library builds");
    for name in ["DatePicker", "EditableTable", "EntityList"] {
        assert!(
            library.library().component(name).is_some(),
            "missing schema for {name}"
        );
        assert!(
            library.renderer(name).is_some(),
            "missing renderer for {name}"
        );
    }

    assert_eq!(
        signature(&library, "DatePicker"),
        "DatePicker(name: string, mode?: \"single\" | \"range\", rules?: object, value?: $binding<value>)"
    );
    assert_eq!(
        signature(&library, "EditableTable"),
        "EditableTable(name?: string, columns?: {type: \"text\" | \"number\" | \"date-single\" | \"select\" | \"url\", key?: string, header?: string, width?: number, options?: {value: string, label: string}[]}[], data?: {id: string, values: (string | number)[]}[])"
    );
    assert_eq!(
        signature(&library, "EntityList"),
        "EntityList(rows?: {left: string, right: string, rightVariant?: \"text\" | \"number\"}[], size?: \"small\" | \"default\", header?: {left: string, right: string, rightVariant?: \"text\" | \"number\"}, footer?: {left: string, right: string, rightVariant?: \"text\" | \"number\"})"
    );

    let prompt = default_prompt().expect("prompt builds");
    assert!(prompt.contains("DatePicker(name: string"));
    assert!(prompt.contains("EditableTable("));
    assert!(prompt.contains("EntityList("));
}

#[test]
fn positional_programs_evaluate_cleanly() {
    let library = default_library().expect("default library builds");

    let dp = evaluate_root(
        &library,
        r#"
$travel = "2026-04-15"
root = DatePicker("travel_date", "single", { required: true }, $travel)
"#,
    );
    assert_eq!(dp.type_name.as_ref(), "DatePicker");
    assert_eq!(dp.props.get("name").and_then(Value::as_str), Some("travel_date"));
    assert_eq!(dp.props.get("mode").and_then(Value::as_str), Some("single"));
    assert!(dp.props.get("value").and_then(Value::as_binding).is_some());

    let et = evaluate_root(
        &library,
        r#"
root = EditableTable("roster", [
  { type: "text", key: "name", header: "Name", width: 140 },
  { type: "number", key: "age", header: "Age" },
  { type: "date-single", key: "start", header: "Start Date" },
  { type: "select", key: "role", header: "Role", options: [{ value: "eng", label: "Engineer" }, { value: "pm", label: "PM" }] },
  { type: "url", key: "site", header: "Website" }
], [
  { id: "r1", values: ["Ada Lovelace", 36, "2026-03-01", "eng", "https://example.com"] }
])
"#,
    );
    assert_eq!(et.type_name.as_ref(), "EditableTable");
    let cols = parse_editable_columns(&et);
    assert_eq!(cols.len(), 5);
    assert_eq!(cols[0].kind, EditableCellType::Text);
    assert_eq!(cols[0].width, 140.0);
    assert_eq!(cols[1].kind, EditableCellType::Number);
    assert_eq!(cols[2].kind, EditableCellType::DateSingle);
    assert_eq!(cols[3].kind, EditableCellType::Select);
    assert_eq!(cols[3].options.len(), 2);
    assert_eq!(cols[4].kind, EditableCellType::Url);

    let rows = parse_editable_rows(&et, cols.len());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "r1");
    assert_eq!(rows[0].cells[1].as_number(), Some(36.0));

    let el = evaluate_root(
        &library,
        r#"
root = EntityList(
  [{ left: "Subtotal", right: "$120.00", rightVariant: "number" }, { left: "Tax", right: "$12.00", rightVariant: "number" }],
  "default",
  { left: "Item", right: "Amount" },
  { left: "Total", right: "$132.00", rightVariant: "number" }
)
"#,
    );
    assert_eq!(el.type_name.as_ref(), "EntityList");
    assert_eq!(el.props.get("size").and_then(Value::as_str), Some("default"));
    assert!(el.props.get("header").and_then(Value::as_object).is_some());
    assert!(el.props.get("footer").and_then(Value::as_object).is_some());
}

#[test]
fn pure_calendar_math_is_accurate() {
    assert!(is_leap_year(2000));
    assert!(is_leap_year(2024));
    assert!(!is_leap_year(1900));
    assert!(!is_leap_year(2100));
    assert!(!is_leap_year(2026));

    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2025, 2), 28);
    assert_eq!(days_in_month(1900, 2), 28);
    assert_eq!(days_in_month(2000, 2), 29);
    assert_eq!(days_in_month(2026, 4), 30);
    assert_eq!(days_in_month(2026, 7), 31);
    assert_eq!(days_in_month(2026, 0), 0);
    assert_eq!(days_in_month(2026, 13), 0);

    // Known Gregorian weekdays (0 = Sunday .. 6 = Saturday)
    assert_eq!(weekday_sun0(1970, 1, 1), 4); // Thursday
    assert_eq!(weekday_sun0(2000, 1, 1), 6); // Saturday
    assert_eq!(weekday_sun0(2024, 2, 29), 4); // Thursday
    assert_eq!(weekday_sun0(2026, 4, 5), 0); // Sunday
    assert_eq!(weekday_sun0(2026, 12, 11), 5); // Friday

    // Epoch days conversion
    assert_eq!(
        date_from_unix_days(0),
        SimpleDate::new(1970, 1, 1).unwrap()
    );
    assert_eq!(
        date_from_unix_days(19_782),
        SimpleDate::new(2024, 2, 29).unwrap()
    );

    // Parsing & formatting
    let parsed = SimpleDate::parse_iso("2026-03-05T10:30:00Z").expect("valid ISO prefix");
    assert_eq!(parsed.to_iso(), "2026-03-05");
    assert_eq!(parsed.format_display(), "Mar 5, 2026");
    assert!(SimpleDate::parse_iso("2025-02-29").is_none());
    assert!(SimpleDate::parse_iso("2026-13-01").is_none());
    assert!(SimpleDate::parse_iso("not-a-date").is_none());
    assert_eq!(month_name(1), "January");
    assert_eq!(month_short_name(12), "Dec");

    // Month grid for Feb 2026: Feb 1, 2026 is Sunday (0), 28 days => exactly 4 weeks of 7.
    let feb2026 = month_grid(2026, 2);
    assert_eq!(feb2026.len(), 4);
    assert_eq!(feb2026[0][0], SimpleDate::new(2026, 2, 1));
    assert_eq!(feb2026[3][6], SimpleDate::new(2026, 2, 28));

    // Month grid for Jan 2026: Jan 1, 2026 is Thursday (4) => 4 leading Nones.
    let jan2026 = month_grid(2026, 1);
    assert_eq!(jan2026[0][0], None);
    assert_eq!(jan2026[0][3], None);
    assert_eq!(jan2026[0][4], SimpleDate::new(2026, 1, 1));
    assert_eq!(jan2026[4][6], SimpleDate::new(2026, 1, 31));
}

#[test]
fn date_range_value_round_trips_and_normalizes() {
    let mut obj = IndexMap::new();
    obj.insert("from".to_owned(), Value::string("2026-05-20"));
    obj.insert("to".to_owned(), Value::string("2026-05-10"));
    let range = DateRangeValue::from_value(&Value::object(obj));
    assert_eq!(range.from, SimpleDate::new(2026, 5, 10));
    assert_eq!(range.to, SimpleDate::new(2026, 5, 20));
    assert_eq!(
        range.format_display().as_deref(),
        Some("May 10, 2026 - May 20, 2026")
    );

    let serialized = range.to_value();
    let ser_obj = serialized.as_object().expect("range object");
    assert_eq!(ser_obj.get("from").and_then(Value::as_str), Some("2026-05-10"));
    assert_eq!(ser_obj.get("to").and_then(Value::as_str), Some("2026-05-20"));

    assert_eq!(DateRangeValue::default().to_value(), Value::Null);
}

#[test]
fn editable_table_helpers_track_dirty_cells_and_parse_numbers() {
    assert_eq!(parse_editable_number("42.5"), 42.5);
    assert_eq!(parse_editable_number(" -10 "), -10.0);
    assert_eq!(parse_editable_number("abc"), 0.0);

    let base = vec![
        EditableRowData {
            id: "r1".to_owned(),
            cells: vec![Value::string("Ada"), Value::Number(36.0)],
        },
        EditableRowData {
            id: "r2".to_owned(),
            cells: vec![Value::string("Grace"), Value::Number(85.0)],
        },
    ];
    let mut edited = base.clone();
    assert_eq!(count_changed_cells(&base, &edited, 2), 0);

    edited[0].cells[0] = Value::string("Ada Lovelace");
    edited[1].cells[1] = Value::Number(86.0);
    assert_eq!(count_changed_cells(&base, &edited, 2), 2);

    let val = rows_to_value(&edited);
    let arr = val.as_array().expect("rows array");
    assert_eq!(arr.len(), 2);
    let r0 = arr[0].as_object().expect("row 0");
    assert_eq!(r0.get("id").and_then(Value::as_str), Some("r1"));
    let r0_vals = r0.get("values").and_then(Value::as_array).expect("values");
    assert_eq!(r0_vals[0].as_str(), Some("Ada Lovelace"));

    // Sanity check ElementNode construction for empty columns/rows.
    let empty_el = ElementNode::new("EditableTable", PropMap::new());
    assert!(parse_editable_columns(&empty_el).is_empty());
    assert!(parse_editable_rows(&empty_el, 0).is_empty());
}

#[gpui::test]
fn all_three_components_render_cleanly_in_gpui(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    let source = r#"
$single = "2026-04-10"
$range = { from: "2026-04-01", to: "2026-04-07" }
root = Stack([dpForm, tableCard, listCard], "column", "l")

dpForm = Form("trip", btns, [fcSingle, fcRange])
fcSingle = FormControl("Departure", DatePicker("depart", "single", { required: true }, $single))
fcRange = FormControl("Window", DatePicker("window", "range", { required: true }, $range))
btns = Buttons([Button("Book", @ToAssistant("book trip"), "primary")])

tableCard = Card([CardHeader("Team"), et])
et = EditableTable("team", [
  { type: "text", key: "name", header: "Name", width: 130 },
  { type: "number", key: "score", header: "Score" },
  { type: "date-single", key: "joined", header: "Joined" },
  { type: "select", key: "role", header: "Role", options: [{ value: "eng", label: "Engineer" }, { value: "des", label: "Designer" }] },
  { type: "url", key: "url", header: "Profile" }
], [
  { id: "1", values: ["Ada", 99, "2026-01-15", "eng", "https://example.com"] },
  { id: "2", values: ["Linus", 95, "2026-02-01", "des", "example.org"] }
])

listCard = Card([CardHeader("Summary"), elDefault, elSmall])
elDefault = EntityList(
  [{ left: "Subtotal", right: "$100.00", rightVariant: "number" }, { left: "Discount", right: "-$10.00", rightVariant: "number" }],
  "default",
  { left: "Line Item", right: "Price" },
  { left: "Total", right: "$90.00", rightVariant: "number" }
)
elSmall = EntityList(
  [{ left: "Plan", right: "Pro" }, { left: "Seats", right: "5", rightVariant: "number" }],
  "small",
  { left: "Ignored Header", right: "Ignored" },
  { left: "Ignored Footer", right: "Ignored" }
)
"#;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    cx.run_until_parked();

    for frame in 0..3 {
        let bounds = paint(&view, cx);
        assert_clean(&view, cx, &format!("frame {frame}"));
        assert_painted(bounds, &format!("frame {frame}"));
    }

    // Required DatePickers with valid initial bound dates pass form validation.
    view.read_with(cx, |view, _cx| {
        assert!(
            view.validate_form(Some("trip")).is_empty(),
            "populated required DatePickers must validate cleanly"
        );
    });
}

#[gpui::test]
fn date_picker_validates_required_and_updates_binding_on_click(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    let source = r#"
$chosen = "2026-06-01"
root = Form("booking", btns, [fc])
fc = FormControl("Date", dp)
dp = DatePicker("date", "single", { required: true }, $chosen)
btns = Buttons([Button("Submit", @ToAssistant("submit"), "primary")])
"#;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "initial render");

    // Click DatePicker trigger to open the calendar popup.
    let trigger = cx
        .debug_bounds("openui-datepicker-dp")
        .expect("datepicker trigger bounds");
    cx.simulate_click(trigger.center(), Modifiers::default());
    draw_window(&view, cx, "after opening calendar");

    // Calendar day 2026-06-15 should now be laid out and clickable.
    let day_bounds = cx
        .debug_bounds("openui-cal-day-dp-2026-06-15")
        .expect("expected calendar day openui-cal-day-dp-2026-06-15 to be rendered");
    cx.simulate_click(day_bounds.center(), Modifiers::default());
    draw_window(&view, cx, "after selecting day");

    view.read_with(cx, |view, _cx| {
        assert_eq!(
            view.state_value("$chosen")
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("2026-06-15".to_owned()),
            "$binding should update after selecting a day"
        );
        assert_eq!(
            view.field_value(Some("booking"), "date")
                .and_then(|v| v.as_str().map(str::to_owned)),
            Some("2026-06-15".to_owned()),
            "form field should update after selecting a day"
        );
        assert!(view.validate_form(Some("booking")).is_empty());
    });

    // Clear the bound state to empty string and verify required validation fails.
    view.update(cx, |view, cx| {
        view.set_state("chosen", Value::string(""), cx);
        view.set_field(Some("booking"), "date", Value::string(""), "select", cx);
    });
    cx.run_until_parked();
    let _ = paint(&view, cx);

    view.read_with(cx, |view, _cx| {
        let errors = view.validate_form(Some("booking"));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, "date");
    });
}

#[gpui::test]
fn editable_table_inline_select_edit_reset_and_save_dispatch_event(cx: &mut TestAppContext) {
    let events: Rc<RefCell<Vec<OpenUiEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let (view, cx) = mount(cx);
    let events_sink = events.clone();
    view.update(cx, |view, _cx| {
        view.set_on_event(move |event, _cx| {
            events_sink.borrow_mut().push(event.clone());
        });
    });

    let source = r#"
root = Card([et])
et = EditableTable("inventory", [
  { type: "text", key: "item", header: "Item" },
  { type: "select", key: "status", header: "Status", options: [{ value: "open", label: "Open" }, { value: "done", label: "Done" }] }
], [
  { id: "row1", values: ["Widget", "open"] }
])
"#;

    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "et initial");

    // Before editing, Reset/Save bar is hidden.
    assert!(cx.debug_bounds("openui-et-save-et").is_none());
    let clean_height = cx
        .debug_bounds("openui-et-container-et")
        .expect("container bounds")
        .size
        .height;

    // First click selects cell (row 0, col 1: select column), second click opens select menu.
    let cell = cx
        .debug_bounds("openui-et-cell-et-0-1")
        .expect("select cell bounds");
    cx.simulate_click(cell.center(), Modifiers::default());
    draw_window(&view, cx, "et after select click");

    cx.simulate_click(cell.center(), Modifiers::default());
    draw_window(&view, cx, "et after open select");

    // Click option 1 ("Done")
    let opt1 = cx
        .debug_bounds("openui-et-opt-et-0-1-1")
        .expect("select option 1 bounds");
    cx.simulate_click(opt1.center(), Modifiers::default());
    draw_window(&view, cx, "et after select option");

    // Changes bar should now be visible (container height grew) with Reset and Save Changes buttons.
    let dirty_height = cx
        .debug_bounds("openui-et-container-et")
        .expect("container bounds when dirty")
        .size
        .height;
    assert!(dirty_height > clean_height, "changes bar should expand container");
    let reset_btn = cx
        .debug_bounds("openui-et-reset-et")
        .expect("reset button should appear after edit");
    assert!(cx.debug_bounds("openui-et-save-et").is_some());

    // Click Reset -> changes bar disappears (container returns to clean height).
    cx.simulate_click(reset_btn.center(), Modifiers::default());
    draw_window(&view, cx, "et after reset");
    assert_eq!(
        cx.debug_bounds("openui-et-container-et")
            .expect("container bounds after reset")
            .size
            .height,
        clean_height,
        "reset should hide changes bar"
    );

    // Edit again and click Save Changes.
    cx.simulate_click(cell.center(), Modifiers::default());
    draw_window(&view, cx, "et re-select");
    cx.simulate_click(cell.center(), Modifiers::default());
    draw_window(&view, cx, "et re-open");
    let opt1 = cx
        .debug_bounds("openui-et-opt-et-0-1-1")
        .expect("select option 1 bounds");
    cx.simulate_click(opt1.center(), Modifiers::default());
    draw_window(&view, cx, "et re-pick option");

    let save_btn = cx
        .debug_bounds("openui-et-save-et")
        .expect("save button bounds");
    cx.simulate_click(save_btn.center(), Modifiers::default());
    draw_window(&view, cx, "et after save");

    // Changes bar disappears and field + event were dispatched.
    assert_eq!(
        cx.debug_bounds("openui-et-container-et")
            .expect("container bounds after save")
            .size
            .height,
        clean_height,
        "save should hide changes bar"
    );
    let captured = events.borrow();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].event_type.as_ref(), "continue_conversation");
    assert_eq!(captured[0].human_friendly_message, "Save Changes");
    assert_eq!(captured[0].form_name.as_deref(), Some("inventory"));
    let form_state = captured[0].form_state.as_ref().expect("form_state payload");
    let inv = form_state
        .as_object()
        .and_then(|o| o.get("inventory"))
        .and_then(|v| v.as_object())
        .and_then(|o| o.get("inventory"))
        .and_then(|v| v.as_object())
        .expect("inventory field object");
    assert_eq!(
        inv.get("componentType").and_then(Value::as_str),
        Some("EditableTable")
    );
    let rows = inv
        .get("value")
        .and_then(Value::as_array)
        .expect("saved rows");
    let row0_vals = rows[0]
        .as_object()
        .and_then(|o| o.get("values"))
        .and_then(Value::as_array)
        .expect("saved values");
    assert_eq!(row0_vals[1].as_str(), Some("done"));
}

#[gpui::test]
fn date_picker_range_mode_selects_from_and_to_on_clicks(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    let source = r#"
$window = { from: "2026-07-02", to: "2026-07-04" }
root = Stack([dp])
dp = DatePicker("dates", "range", {}, $window)
"#;
    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "range initial");

    let trigger = cx
        .debug_bounds("openui-datepicker-dp")
        .expect("range trigger bounds");
    cx.simulate_click(trigger.center(), Modifiers::default());
    draw_window(&view, cx, "range calendar open");

    let day_start = cx
        .debug_bounds("openui-cal-day-dp-2026-07-10")
        .expect("July 10 bounds");
    cx.simulate_click(day_start.center(), Modifiers::default());
    draw_window(&view, cx, "after picking range start");

    let day_end = cx
        .debug_bounds("openui-cal-day-dp-2026-07-18")
        .expect("July 18 bounds");
    cx.simulate_click(day_end.center(), Modifiers::default());
    draw_window(&view, cx, "after picking range end");

    view.read_with(cx, |view, _cx| {
        let state_val = view.state_value("$window").expect("bound range");
        let obj = state_val.as_object().expect("range object");
        assert_eq!(obj.get("from").and_then(Value::as_str), Some("2026-07-10"));
        assert_eq!(obj.get("to").and_then(Value::as_str), Some("2026-07-18"));
    });
}

#[gpui::test]
fn editable_table_text_and_number_cells_accept_keyboard_edits(cx: &mut TestAppContext) {
    let events: Rc<RefCell<Vec<OpenUiEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let (view, cx) = mount(cx);
    let events_sink = events.clone();
    view.update(cx, |view, _cx| {
        view.set_on_event(move |event, _cx| {
            events_sink.borrow_mut().push(event.clone());
        });
    });

    let source = r#"
root = Card([et])
et = EditableTable("metrics", [
  { type: "text", key: "label", header: "Label" },
  { type: "number", key: "qty", header: "Qty" }
], [
  { id: "r1", values: ["Alpha", 10] }
])
"#;
    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "text/number initial");

    // Click row 0, col 0 ("Alpha") twice to start editing (selects all text on start).
    let text_cell = cx
        .debug_bounds("openui-et-cell-et-0-0")
        .expect("text cell bounds");
    cx.simulate_click(text_cell.center(), Modifiers::default());
    draw_window(&view, cx, "select text cell");
    cx.simulate_click(text_cell.center(), Modifiers::default());
    draw_window(&view, cx, "edit text cell");

    cx.simulate_input("Beta");
    cx.simulate_keystrokes("enter");
    draw_window(&view, cx, "after typing Beta + enter");

    // Click row 0, col 1 (10) twice to start editing number cell.
    let num_cell = cx
        .debug_bounds("openui-et-cell-et-0-1")
        .expect("number cell bounds");
    cx.simulate_click(num_cell.center(), Modifiers::default());
    draw_window(&view, cx, "select number cell");
    cx.simulate_click(num_cell.center(), Modifiers::default());
    draw_window(&view, cx, "edit number cell");

    cx.simulate_input("42.5");
    cx.simulate_keystrokes("enter");
    draw_window(&view, cx, "after typing 42.5 + enter");

    let save_btn = cx
        .debug_bounds("openui-et-save-et")
        .expect("save button visible after text & number edits");
    cx.simulate_click(save_btn.center(), Modifiers::default());
    draw_window(&view, cx, "after save");

    let captured = events.borrow();
    assert_eq!(captured.len(), 1);
    let form_state = captured[0].form_state.as_ref().expect("form_state");
    let rows = form_state
        .as_object()
        .and_then(|o| o.get("metrics"))
        .and_then(|v| v.as_object())
        .and_then(|o| o.get("metrics"))
        .and_then(|v| v.as_object())
        .and_then(|o| o.get("value"))
        .and_then(Value::as_array)
        .expect("saved rows");
    let vals = rows[0]
        .as_object()
        .and_then(|o| o.get("values"))
        .and_then(Value::as_array)
        .expect("saved values");
    assert_eq!(vals[0].as_str(), Some("Beta"));
    assert_eq!(vals[1].as_number(), Some(42.5));
}

#[gpui::test]
fn streaming_advanced_data_components_paint_without_panicking(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    view.update(cx, |view, cx| view.set_source("root = Stack([", true, cx));
    for chunk in [
        "dp, et, el])",
        "\ndp = DatePicker(\"d\", \"range\")",
        "\net = EditableTable(\"t\", [{ type: \"text\", key: \"k\", header: \"H\" }], [{ id: \"1\", values: [\"A\"] }])",
        "\nel = EntityList([{ left: \"Key\", right: \"Val\" }])",
    ] {
        view.update(cx, |view, cx| view.push_chunk(chunk, cx));
        let bounds = paint(&view, cx);
        assert_painted(bounds, "streaming frame");
    }
    view.update(cx, |view, cx| view.finish_stream(cx));
    cx.run_until_parked();
    let bounds = paint(&view, cx);
    assert_clean(&view, cx, "after stream finish");
    assert_painted(bounds, "after stream finish");
}

#[test]
fn simple_date_add_days_and_add_months_handle_leap_years_and_clamping() {
    let jan31 = SimpleDate::new(2024, 1, 31).unwrap();
    assert_eq!(jan31.add_months(1).to_iso(), "2024-02-29");
    assert_eq!(jan31.add_months(13).to_iso(), "2025-02-28");
    assert_eq!(jan31.add_days(1).to_iso(), "2024-02-01");
    assert_eq!(jan31.add_days(-1).to_iso(), "2024-01-30");
}

#[gpui::test]
fn date_picker_keyboard_navigation_and_escape_work(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    let source = r#"
$picked = "2026-07-10"
root = Stack([dp])
dp = DatePicker("when", "single", {}, $picked)
"#;
    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "dp keyboard initial");

    let trigger = cx
        .debug_bounds("openui-datepicker-dp")
        .expect("datepicker trigger bounds");
    // Click opens calendar & focuses trigger; Escape closes without mutating $picked.
    cx.simulate_click(trigger.center(), Modifiers::default());
    draw_window(&view, cx, "dp opened by click");
    assert!(
        cx.debug_bounds("openui-cal-day-dp-2026-07-10").is_some(),
        "calendar grid should be rendered"
    );

    cx.simulate_keystrokes("escape");
    draw_window(&view, cx, "dp closed by escape");
    view.read_with(cx, |view, _cx| {
        assert_eq!(
            view.state_value("$picked").and_then(|v| v.as_str().map(str::to_owned)),
            Some("2026-07-10".to_owned())
        );
    });

    // Reopen with Down, move Right (+1 day -> July 11), confirm with Enter.
    cx.simulate_keystrokes("down");
    draw_window(&view, cx, "dp reopened by down");
    cx.simulate_keystrokes("right");
    draw_window(&view, cx, "dp moved right");
    cx.simulate_keystrokes("enter");
    draw_window(&view, cx, "dp selected by enter");

    view.read_with(cx, |view, _cx| {
        assert_eq!(
            view.state_value("$picked").and_then(|v| v.as_str().map(str::to_owned)),
            Some("2026-07-11".to_owned())
        );
    });
}

#[gpui::test]
fn forms_groups_select_and_slider_support_keyboard_and_disabled(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    let source = r#"
$checks = []
$radio = "a"
$switches = []
$plan = "free"
$vol = [13]
root = Form("prefs", Stack([cb, rg, sw, sel, sl]))
cb = CheckBoxGroup("cb", [
  CheckBoxItem("One", "", "one", false),
  CheckBoxItem("Two", "", "two", false)
], [], {}, $checks)
rg = RadioGroup("rg", [
  RadioItem("Alpha", "", "a"),
  RadioItem("Beta", "", "b"),
  RadioItem("Gamma", "", "c")
], [], {}, $radio)
sw = SwitchGroup("sw", [
  SwitchItem("alerts", "Alerts", "", false)
], "clear", $switches)
sel = Select("plan", [
  SelectItem("free", "Free"),
  SelectItem("pro", "Pro")
], "Pick plan", {}, $plan)
sl = Slider("vol", "discrete", 0, 100, 5, [13], "Volume", {}, $vol)
"#;
    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "forms controls initial");

    // Tab 1 -> CheckBoxItem "one"; Space toggles it on.
    cx.update(|window, _cx| window.focus_next());
    cx.simulate_keystrokes("space");
    draw_window(&view, cx, "checkbox space");
    view.read_with(cx, |view, _cx| {
        let arr = view
            .state_value("$checks")
            .and_then(|v| v.as_array().map(<[Value]>::to_vec))
            .unwrap_or_default();
        assert_eq!(arr, vec![Value::string("one")]);
    });

    // Tab 2 -> CheckBoxItem "two" (Tab moves through enabled checkbox items).
    // Tab 3 -> RadioGroup active stop ("a"); Down selects "b", Right selects "c".
    cx.update(|window, _cx| {
        window.focus_next();
        window.focus_next();
    });
    cx.simulate_keystrokes("down");
    draw_window(&view, cx, "radio down");
    view.read_with(cx, |view, _cx| {
        assert_eq!(
            view.state_value("$radio").and_then(|v| v.as_str().map(str::to_owned)),
            Some("b".to_owned())
        );
    });
    cx.simulate_keystrokes("right");
    draw_window(&view, cx, "radio right");
    view.read_with(cx, |view, _cx| {
        assert_eq!(
            view.state_value("$radio").and_then(|v| v.as_str().map(str::to_owned)),
            Some("c".to_owned())
        );
    });

    // Tab 4 -> SwitchItem "alerts"; Enter toggles it on.
    cx.update(|window, _cx| window.focus_next());
    cx.simulate_keystrokes("enter");
    draw_window(&view, cx, "switch enter");
    view.read_with(cx, |view, _cx| {
        let arr = view
            .state_value("$switches")
            .and_then(|v| v.as_array().map(<[Value]>::to_vec))
            .unwrap_or_default();
        assert_eq!(arr, vec![Value::string("alerts")]);
    });

    // Tab 5 -> Select; Space opens, Down moves to "pro", Enter confirms.
    cx.update(|window, _cx| window.focus_next());
    cx.simulate_keystrokes("space");
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("enter");
    draw_window(&view, cx, "select keyboard");
    view.read_with(cx, |view, _cx| {
        assert_eq!(
            view.state_value("$plan").and_then(|v| v.as_str().map(str::to_owned)),
            Some("pro".to_owned())
        );
    });

    // Tab 6 -> Slider; discrete snaps 13 -> 15, Right steps 15 -> 20, PageUp -> 70, End -> 100.
    cx.update(|window, _cx| window.focus_next());
    cx.simulate_keystrokes("right");
    draw_window(&view, cx, "slider right");
    view.read_with(cx, |view, _cx| {
        let arr = view
            .state_value("$vol")
            .and_then(|v| v.as_array().map(<[Value]>::to_vec))
            .unwrap_or_default();
        assert_eq!(arr.first().and_then(Value::as_number), Some(20.0));
    });

    cx.simulate_keystrokes("pageup");
    draw_window(&view, cx, "slider pageup");
    view.read_with(cx, |view, _cx| {
        let arr = view
            .state_value("$vol")
            .and_then(|v| v.as_array().map(<[Value]>::to_vec))
            .unwrap_or_default();
        assert_eq!(arr.first().and_then(Value::as_number), Some(70.0));
    });

    cx.simulate_keystrokes("end");
    draw_window(&view, cx, "slider end");
    view.read_with(cx, |view, _cx| {
        let arr = view
            .state_value("$vol")
            .and_then(|v| v.as_array().map(<[Value]>::to_vec))
            .unwrap_or_default();
        assert_eq!(arr.first().and_then(Value::as_number), Some(100.0));
    });
}

#[gpui::test]
fn editable_table_space_opens_select_and_escape_cancels_popup(cx: &mut TestAppContext) {
    let (view, cx) = mount(cx);
    let source = r#"
root = Stack([tbl, et])
tbl = Table([Col("Name", ["Zoe", "Ada"], "string"), Col("Score", [10, 20], "number")])
et = EditableTable("tasks", [
  { type: "select", key: "status", header: "Status", options: [
    { value: "todo", label: "To Do" },
    { value: "done", label: "Done" }
  ]}
], [
  { id: "r1", values: ["todo"] }
])
"#;
    view.update(cx, |view, cx| view.set_source(source, false, cx));
    draw_window(&view, cx, "table and editable table initial");

    // Sortable Table header receives focus on Tab and toggles sort on Space without panicking.
    cx.update(|window, _cx| window.focus_next());
    cx.simulate_keystrokes("space");
    draw_window(&view, cx, "table header keyboard sort");

    // Click EditableTable select cell once to select, press Space to open popup, Escape to dismiss.
    let cell = cx
        .debug_bounds("openui-et-cell-et-0-0")
        .expect("editable select cell bounds");
    cx.simulate_click(cell.center(), Modifiers::default());
    draw_window(&view, cx, "select cell focused");
    cx.simulate_keystrokes("space");
    draw_window(&view, cx, "select popup opened by space");
    assert!(
        cx.debug_bounds("openui-et-opt-et-0-0-1").is_some(),
        "option 1 should be visible after Space"
    );

    cx.simulate_keystrokes("escape");
    draw_window(&view, cx, "select popup closed by escape");
}
