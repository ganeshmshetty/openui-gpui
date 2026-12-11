//! Interactive form & data display components (`DatePicker`, `EditableTable`, `EntityList`).

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, GlobalElementId, Hsla,
    InspectorElementId, KeyDownEvent, LayoutId, MouseButton, PathBuilder, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, WeakEntity, Window, canvas,
    deferred, div, fill, point, px, size,
};
use indexmap::IndexMap;
use openui_gpui::core::js;
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::ordered::{OrderedJson, OrderedObject};
use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};
use openui_gpui::{
    ActionContext, ActionPlan, ActionStep, ElementNode, OpenUiView, RenderScope, Value,
};

use crate::components::forms::{
    FieldStatus, error_row, field_error, field_name_arc, focus_ring_shadow, form_state_entity,
    make_field_writer,
};
use crate::components::layout::{
    any_schema, array_schema, bindable, enum_schema, enum_signature, optional, prop, text_preset,
    text_value, value_text,
};
use crate::primitives::{PopupPositioner, PopupSide};
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme};

const MIN_CALENDAR_YEAR: i32 = 1900;
const MAX_CALENDAR_YEAR: i32 = 2100;
const DAY_CELL_SIZE: f32 = 36.0;

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

fn defaulted(mut prop: TypedProp, default: OrderedJson) -> TypedProp {
    prop.default = Some(default);
    prop
}

fn entity_list_row_schema() -> OrderedJson {
    let mut right_variant = OrderedObject::with_capacity(3);
    right_variant.insert("default", OrderedJson::String("text".to_owned()));
    right_variant.insert("type", OrderedJson::String("string".to_owned()));
    right_variant.insert(
        "enum",
        OrderedJson::Array(vec![
            OrderedJson::String("text".to_owned()),
            OrderedJson::String("number".to_owned()),
        ]),
    );

    let mut properties = OrderedObject::with_capacity(3);
    properties.insert("left", typed_schema("string"));
    properties.insert("right", typed_schema("string"));
    properties.insert("rightVariant", OrderedJson::Object(right_variant));

    OrderedJson::object([
        ("type", OrderedJson::String("object".to_owned())),
        ("properties", OrderedJson::Object(properties)),
        (
            "required",
            OrderedJson::Array(vec![
                OrderedJson::String("left".to_owned()),
                OrderedJson::String("right".to_owned()),
            ]),
        ),
    ])
}

fn editable_column_schema() -> OrderedJson {
    let mut key_prop = OrderedObject::with_capacity(2);
    key_prop.insert("default", OrderedJson::String("default".to_owned()));
    key_prop.insert("type", OrderedJson::String("string".to_owned()));

    let mut header_prop = OrderedObject::with_capacity(2);
    header_prop.insert("default", OrderedJson::String(String::new()));
    header_prop.insert("type", OrderedJson::String("string".to_owned()));

    let option_schema = OrderedJson::object([
        ("type", OrderedJson::String("object".to_owned())),
        (
            "properties",
            OrderedJson::object([
                ("value", typed_schema("string")),
                ("label", typed_schema("string")),
            ]),
        ),
        (
            "required",
            OrderedJson::Array(vec![
                OrderedJson::String("value".to_owned()),
                OrderedJson::String("label".to_owned()),
            ]),
        ),
    ]);

    let mut properties = OrderedObject::with_capacity(5);
    properties.insert(
        "type",
        enum_schema(&["text", "number", "date-single", "select", "url"]),
    );
    properties.insert("key", OrderedJson::Object(key_prop));
    properties.insert("header", OrderedJson::Object(header_prop));
    properties.insert("width", typed_schema("number"));
    properties.insert("options", array_schema(option_schema));

    OrderedJson::object([
        ("type", OrderedJson::String("object".to_owned())),
        ("properties", OrderedJson::Object(properties)),
        (
            "required",
            OrderedJson::Array(vec![OrderedJson::String("type".to_owned())]),
        ),
    ])
}

fn editable_row_schema() -> OrderedJson {
    let cell_union = OrderedJson::object([(
        "anyOf",
        OrderedJson::Array(vec![typed_schema("string"), typed_schema("number")]),
    )]);
    let mut properties = OrderedObject::with_capacity(2);
    properties.insert("id", typed_schema("string"));
    properties.insert("values", array_schema(cell_union));
    OrderedJson::object([
        ("type", OrderedJson::String("object".to_owned())),
        ("properties", OrderedJson::Object(properties)),
        (
            "required",
            OrderedJson::Array(vec![
                OrderedJson::String("id".to_owned()),
                OrderedJson::String("values".to_owned()),
            ]),
        ),
    ])
}

/// Registers `DatePicker`, `EditableTable`, and `EntityList`.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(
            ComponentSpec::new(
                "DatePicker",
                Some(
                    "Date or date-range picker with a calendar popover. mode is single (YYYY-MM-DD) or range ({ from, to })."
                        .to_owned(),
                ),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional(prop(
                        "mode",
                        enum_schema(&["single", "range"]),
                        &enum_signature(&["single", "range"]),
                    )),
                    optional(prop("rules", any_schema(), "object")),
                    optional(bindable(prop("value", any_schema(), "value"))),
                ],
            ),
            render_date_picker,
        )
        .component_spec(
            ComponentSpec::new(
                "EditableTable",
                Some(
                    "Spreadsheet-like table whose cells the user can edit inline (text, number, url, date-single, select columns); edits are saved back as a form field"
                        .to_owned(),
                ),
                vec![
                    defaulted(
                        prop("name", typed_schema("string"), "string"),
                        OrderedJson::String(String::new()),
                    ),
                    defaulted(
                        prop(
                            "columns",
                            array_schema(editable_column_schema()),
                            "{type: \"text\" | \"number\" | \"date-single\" | \"select\" | \"url\", key?: string, header?: string, width?: number, options?: {value: string, label: string}[]}[]",
                        ),
                        OrderedJson::Array(Vec::new()),
                    ),
                    defaulted(
                        prop(
                            "data",
                            array_schema(editable_row_schema()),
                            "{id: string, values: (string | number)[]}[]",
                        ),
                        OrderedJson::Array(Vec::new()),
                    ),
                ],
            ),
            render_editable_table,
        )
        .component_spec(
            ComponentSpec::new(
                "EntityList",
                Some(
                    "Two-column key/value rows (left label, right value). size 'default' supports optional header and footer rows; rightVariant 'number' uses tabular numbers."
                        .to_owned(),
                ),
                vec![
                    defaulted(
                        prop(
                            "rows",
                            array_schema(entity_list_row_schema()),
                            "{left: string, right: string, rightVariant?: \"text\" | \"number\"}[]",
                        ),
                        OrderedJson::Array(Vec::new()),
                    ),
                    defaulted(
                        prop(
                            "size",
                            enum_schema(&["small", "default"]),
                            &enum_signature(&["small", "default"]),
                        ),
                        OrderedJson::String("default".to_owned()),
                    ),
                    optional(prop(
                        "header",
                        entity_list_row_schema(),
                        "{left: string, right: string, rightVariant?: \"text\" | \"number\"}",
                    )),
                    optional(prop(
                        "footer",
                        entity_list_row_schema(),
                        "{left: string, right: string, rightVariant?: \"text\" | \"number\"}",
                    )),
                ],
            ),
            render_entity_list,
        )
}

// ---------------------------------------------------------------------------
// Pure Calendar Math (zero external date crates)
// ---------------------------------------------------------------------------

/// A proleptic Gregorian calendar date (`year`, `month` 1..=12, `day` 1..=31).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimpleDate {
    /// Full year (e.g. `2026`).
    pub year: i32,
    /// Month of year (`1..=12`).
    pub month: u8,
    /// Day of month (`1..=31`).
    pub day: u8,
}

impl SimpleDate {
    /// Constructs a validated calendar date, returning `None` if invalid.
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1..=12).contains(&month) || !(1..=9999).contains(&year) {
            return None;
        }
        let max_day = days_in_month(year, month);
        if day == 0 || day > max_day {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Parses `"YYYY-MM-DD"` or an ISO timestamp prefix `"YYYY-MM-DDT..."`.
    pub fn parse_iso(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let date_part = trimmed.split(['T', ' ']).next().unwrap_or(trimmed);
        let mut parts = date_part.split('-');
        let year_str = parts.next()?;
        let month_str = parts.next()?;
        let day_str = parts.next()?;
        if parts.next().is_some()
            || year_str.len() != 4
            || !(1..=2).contains(&month_str.len())
            || !(1..=2).contains(&day_str.len())
            || !year_str.bytes().all(|b| b.is_ascii_digit())
            || !month_str.bytes().all(|b| b.is_ascii_digit())
            || !day_str.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let year = year_str.parse::<i32>().ok()?;
        let month = month_str.parse::<u8>().ok()?;
        let day = day_str.parse::<u8>().ok()?;
        Self::new(year, month, day)
    }

    /// Formats as `"YYYY-MM-DD"`.
    pub fn to_iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Formats as `"MMM d, yyyy"` (matching React's `date-fns` display format).
    pub fn format_display(self) -> String {
        format!(
            "{} {}, {:04}",
            month_short_name(self.month),
            self.day,
            self.year
        )
    }

    /// Current UTC calendar date from `SystemTime`.
    pub fn today() -> Self {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        date_from_unix_days(secs.div_euclid(86_400))
    }

    /// Shifts by `delta` calendar days, clamped within supported calendar bounds.
    pub fn add_days(self, delta: i32) -> Self {
        let min_days = unix_days_from_date(SimpleDate {
            year: MIN_CALENDAR_YEAR,
            month: 1,
            day: 1,
        });
        let max_days = unix_days_from_date(SimpleDate {
            year: MAX_CALENDAR_YEAR,
            month: 12,
            day: 31,
        });
        let next = (unix_days_from_date(self) + i64::from(delta)).clamp(min_days, max_days);
        date_from_unix_days(next)
    }

    /// Shifts by `delta` months, clamping day to the target month's length.
    pub fn add_months(self, delta: i32) -> Self {
        let (next_year, next_month) = step_month(self.year, self.month, delta);
        let clamped_day = self.day.min(days_in_month(next_year, next_month));
        SimpleDate {
            year: next_year,
            month: next_month,
            day: clamped_day,
        }
    }
}

fn unix_days_from_date(date: SimpleDate) -> i64 {
    let y = i64::from(date.year) - i64::from(date.month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(date.month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(date.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts days since `1970-01-01` into a [`SimpleDate`] (Howard Hinnant's civil algorithm).
pub fn date_from_unix_days(days_since_epoch: i64) -> SimpleDate {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + if month <= 2 { 1 } else { 0 }) as i32;
    SimpleDate { year, month, day }
}

/// Returns `true` when `year` is a Gregorian leap year.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Returns the number of days in `(year, month)` (`month` in `1..=12`).
pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Returns weekday `0..=6` where `0 = Sunday`, `6 = Saturday` (Tomohiko Sakamoto's algorithm).
pub fn weekday_sun0(year: i32, month: u8, day: u8) -> u8 {
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let adjusted_year = if month < 3 { year - 1 } else { year };
    let offset = OFFSETS[usize::from(month.saturating_sub(1).min(11))];
    (adjusted_year + adjusted_year / 4 - adjusted_year / 100
        + adjusted_year / 400
        + offset
        + i32::from(day))
    .rem_euclid(7) as u8
}

/// Full English month name for `month` in `1..=12`.
pub fn month_name(month: u8) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Invalid Month",
    }
}

/// Abbreviated 3-letter English month name for `month` in `1..=12`.
pub fn month_short_name(month: u8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "Invalid",
    }
}

/// Builds the Sunday-first week grid for `(year, month)`.
///
/// Leading and trailing slots outside the month are `None`.
pub fn month_grid(year: i32, month: u8) -> Vec<Vec<Option<SimpleDate>>> {
    let total_days = days_in_month(year, month);
    if total_days == 0 {
        return Vec::new();
    }
    let first_weekday = usize::from(weekday_sun0(year, month, 1));
    let total_cells = first_weekday + usize::from(total_days);
    let week_count = total_cells.div_ceil(7);
    let mut weeks = Vec::with_capacity(week_count);
    let mut day_num: u8 = 1;
    for week_index in 0..week_count {
        let mut row = Vec::with_capacity(7);
        for col_index in 0..7 {
            let slot = week_index * 7 + col_index;
            if slot < first_weekday || day_num > total_days {
                row.push(None);
            } else {
                row.push(SimpleDate::new(year, month, day_num));
                day_num += 1;
            }
        }
        weeks.push(row);
    }
    weeks
}

fn step_month(year: i32, month: u8, delta: i32) -> (i32, u8) {
    let total_months = (year * 12 + i32::from(month) - 1) + delta;
    let clamped = total_months.clamp(MIN_CALENDAR_YEAR * 12, MAX_CALENDAR_YEAR * 12 + 11);
    let next_year = clamped.div_euclid(12);
    let next_month = (clamped.rem_euclid(12) + 1) as u8;
    (next_year, next_month)
}

/// Builds `(date, outside_month)` cells for UI calendar grids, filling leading
/// and trailing week slots with muted adjacent-month days.
fn calendar_grid_cells(year: i32, month: u8) -> Vec<Vec<(SimpleDate, bool)>> {
    let total_days = days_in_month(year, month);
    if total_days == 0 {
        return Vec::new();
    }
    let first_weekday = usize::from(weekday_sun0(year, month, 1));
    let total_cells = first_weekday + usize::from(total_days);
    let week_count = total_cells.div_ceil(7);
    let first_of_month = SimpleDate {
        year,
        month,
        day: 1,
    };
    let mut cursor = first_of_month.add_days(-(first_weekday as i32));
    let mut weeks = Vec::with_capacity(week_count);
    for _ in 0..week_count {
        let mut row = Vec::with_capacity(7);
        for _ in 0..7 {
            let outside = cursor.year != year || cursor.month != month;
            row.push((cursor, outside));
            cursor = cursor.add_days(1);
        }
        weeks.push(row);
    }
    weeks
}

/// Selected range value `{ from, to }` in ISO string form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DateRangeValue {
    /// Start date (inclusive).
    pub from: Option<SimpleDate>,
    /// End date (inclusive).
    pub to: Option<SimpleDate>,
}

impl DateRangeValue {
    /// Parses a range from a `Value` (`{ from, to }`, `[from, to]`, or `"from..to"`).
    pub fn from_value(value: &Value) -> Self {
        match value {
            Value::Object(object) => {
                let from = object
                    .get("from")
                    .and_then(Value::as_str)
                    .and_then(SimpleDate::parse_iso);
                let to = object
                    .get("to")
                    .and_then(Value::as_str)
                    .and_then(SimpleDate::parse_iso);
                normalize_range(from, to)
            }
            Value::Array(items) => {
                let from = items
                    .first()
                    .and_then(Value::as_str)
                    .and_then(SimpleDate::parse_iso);
                let to = items
                    .get(1)
                    .and_then(Value::as_str)
                    .and_then(SimpleDate::parse_iso);
                normalize_range(from, to)
            }
            Value::String(text) => {
                if let Some((left, right)) = text.split_once("..").or_else(|| text.split_once(" - "))
                {
                    normalize_range(SimpleDate::parse_iso(left), SimpleDate::parse_iso(right))
                } else {
                    Self {
                        from: SimpleDate::parse_iso(text),
                        to: None,
                    }
                }
            }
            _ => Self::default(),
        }
    }

    /// Serializes to `{ from: "YYYY-MM-DD", to: "YYYY-MM-DD" }` (or `Value::Null` when empty).
    pub fn to_value(&self) -> Value {
        let Some(from) = self.from else {
            return Value::Null;
        };
        let mut object = IndexMap::new();
        object.insert("from".to_owned(), Value::string(from.to_iso()));
        if let Some(to) = self.to {
            object.insert("to".to_owned(), Value::string(to.to_iso()));
        }
        Value::object(object)
    }

    /// Formats for display (matching React's `formatDateRange`).
    pub fn format_display(&self) -> Option<String> {
        let from = self.from?;
        match self.to {
            Some(to) if to != from => Some(format!(
                "{} - {}",
                from.format_display(),
                to.format_display()
            )),
            _ => Some(from.format_display()),
        }
    }
}

fn normalize_range(from: Option<SimpleDate>, to: Option<SimpleDate>) -> DateRangeValue {
    match (from, to) {
        (Some(f), Some(t)) if t < f => DateRangeValue {
            from: Some(t),
            to: Some(f),
        },
        (f, t) => DateRangeValue { from: f, to: t },
    }
}

// ---------------------------------------------------------------------------
// Shared Calendar Panel & Icons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CalendarViewMode {
    #[default]
    Days,
    Months,
    Years,
}

#[derive(Clone, Debug)]
struct CalendarState {
    view_year: i32,
    view_month: u8,
    view_mode: CalendarViewMode,
    focused_day: Option<SimpleDate>,
}

impl Default for CalendarState {
    fn default() -> Self {
        let today = SimpleDate::today();
        Self {
            view_year: today.year.clamp(MIN_CALENDAR_YEAR, MAX_CALENDAR_YEAR),
            view_month: today.month,
            view_mode: CalendarViewMode::Days,
            focused_day: None,
        }
    }
}

impl CalendarState {
    fn jump_to(&mut self, date: SimpleDate) {
        self.view_year = date.year.clamp(MIN_CALENDAR_YEAR, MAX_CALENDAR_YEAR);
        self.view_month = date.month;
        self.focused_day = Some(date);
    }

    fn ensure_focused_day(&mut self, anchor: Option<SimpleDate>) -> SimpleDate {
        if let Some(day) = self.focused_day {
            if day.year == self.view_year && day.month == self.view_month {
                return day;
            }
        }
        if let Some(a) = anchor {
            if a.year == self.view_year && a.month == self.view_month {
                self.focused_day = Some(a);
                return a;
            }
        }
        let today = SimpleDate::today();
        let fallback = if today.year == self.view_year && today.month == self.view_month {
            today
        } else {
            SimpleDate {
                year: self.view_year,
                month: self.view_month,
                day: 1,
            }
        };
        self.focused_day = Some(fallback);
        fallback
    }

    fn move_focused_day(&mut self, next: SimpleDate) {
        self.focused_day = Some(next);
        self.view_year = next.year.clamp(MIN_CALENDAR_YEAR, MAX_CALENDAR_YEAR);
        self.view_month = next.month;
    }
}

#[derive(Clone, Copy)]
enum DatePickerMode {
    Single,
    Range,
}

fn point_in_bounds(bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
    position.x >= bounds.left()
        && position.x <= bounds.left() + bounds.size.width
        && position.y >= bounds.top()
        && position.y <= bounds.top() + bounds.size.height
}

fn render_chevron(color: Hsla, up: bool) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(14.0))
        .h(px(14.0))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let width = bounds.size.width;
                    let height = bounds.size.height;
                    let center_x = bounds.origin.x + width / 2.0;
                    let center_y = bounds.origin.y + height / 2.0;
                    let half = width * 0.28;
                    let dy = height * 0.16;
                    let (first_y, tip_y) = if up {
                        (center_y + dy, center_y - dy)
                    } else {
                        (center_y - dy, center_y + dy)
                    };
                    let mut path = PathBuilder::stroke(px(1.75));
                    path.move_to(point(center_x - half, first_y));
                    path.line_to(point(center_x, tip_y));
                    path.line_to(point(center_x + half, first_y));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

fn render_side_arrow(color: Hsla, right: bool) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(14.0))
        .h(px(14.0))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let width = bounds.size.width;
                    let height = bounds.size.height;
                    let center_x = bounds.origin.x + width / 2.0;
                    let center_y = bounds.origin.y + height / 2.0;
                    let dx = width * 0.16;
                    let half = height * 0.28;
                    let (base_x, tip_x) = if right {
                        (center_x - dx, center_x + dx)
                    } else {
                        (center_x + dx, center_x - dx)
                    };
                    let mut path = PathBuilder::stroke(px(1.75));
                    path.move_to(point(base_x, center_y - half));
                    path.line_to(point(tip_x, center_y));
                    path.line_to(point(base_x, center_y + half));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

type CalendarAction = Rc<dyn Fn(&mut App)>;
type CalendarMonthAction = Rc<dyn Fn(u8, &mut App)>;
type CalendarYearAction = Rc<dyn Fn(i32, &mut App)>;
type CalendarDayAction = Rc<dyn Fn(SimpleDate, &mut Window, &mut App)>;

struct CalendarCallbacks {
    on_prev_month: CalendarAction,
    on_next_month: CalendarAction,
    on_toggle_months: CalendarAction,
    on_toggle_years: CalendarAction,
    on_select_month: CalendarMonthAction,
    on_select_year: CalendarYearAction,
    on_select_day: CalendarDayAction,
}

struct CalendarPanelSpec<'a> {
    id_prefix: &'a str,
    debug_prefix: &'a str,
    theme: &'a OpenUiTheme,
    cal: &'a CalendarState,
    mode: DatePickerMode,
    selected_single: Option<SimpleDate>,
    selected_range: &'a DateRangeValue,
}

fn render_calendar_panel(spec: CalendarPanelSpec<'_>, callbacks: CalendarCallbacks) -> AnyElement {
    let CalendarPanelSpec {
        id_prefix,
        debug_prefix,
        theme,
        cal,
        mode,
        selected_single,
        selected_range,
    } = spec;
    let today = SimpleDate::today();
    let grid_width = px(DAY_CELL_SIZE * 7.0);

    let on_prev = callbacks.on_prev_month;
    let on_next = callbacks.on_next_month;
    let on_toggle_months = callbacks.on_toggle_months;
    let on_toggle_years = callbacks.on_toggle_years;
    let on_select_month = callbacks.on_select_month;
    let on_select_year = callbacks.on_select_year;
    let on_select_day = callbacks.on_select_day;

    let nav_button = |id_suffix: &str, right: bool, handler: CalendarAction| {
        let sel = format!("openui-cal-{id_suffix}-{debug_prefix}");
        div()
            .id(SharedString::from(format!("{id_prefix}-{id_suffix}")))
            .debug_selector(move || sel.clone())
            .flex()
            .items_center()
            .justify_center()
            .w(px(28.0))
            .h(px(28.0))
            .rounded(theme.radius.s)
            .border_1()
            .border_color(theme.border.default)
            .bg(theme.surface.highlight_subtle)
            .cursor_pointer()
            .hover(|style| {
                style
                    .bg(theme.surface.highlight)
                    .border_color(theme.border.interactive)
            })
            .on_click(move |_event, _window, cx| handler(cx))
            .child(render_side_arrow(theme.text.neutral_primary, right))
    };

    let month_trigger = div()
        .id(SharedString::from(format!("{id_prefix}-month-btn")))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.two_xs)
        .px(theme.spacing.s)
        .py(theme.spacing.three_xs)
        .rounded(theme.radius.s)
        .border_1()
        .border_color(if cal.view_mode == CalendarViewMode::Months {
            theme.border.interactive
        } else {
            theme.surface.foreground.opacity(0.0)
        })
        .bg(if cal.view_mode == CalendarViewMode::Months {
            theme.surface.highlight_subtle
        } else {
            theme.surface.foreground.opacity(0.0)
        })
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(theme.surface.highlight_subtle)
                .border_color(theme.border.interactive)
        })
        .on_click(move |_event, _window, cx| on_toggle_months(cx))
        .child(
            text_preset(div(), &theme.typography.body_sm_heavy())
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(month_name(cal.view_month))),
        )
        .child(render_chevron(
            theme.text.neutral_secondary,
            cal.view_mode == CalendarViewMode::Months,
        ));

    let year_trigger = div()
        .id(SharedString::from(format!("{id_prefix}-year-btn")))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.two_xs)
        .px(theme.spacing.s)
        .py(theme.spacing.three_xs)
        .rounded(theme.radius.s)
        .border_1()
        .border_color(if cal.view_mode == CalendarViewMode::Years {
            theme.border.interactive
        } else {
            theme.surface.foreground.opacity(0.0)
        })
        .bg(if cal.view_mode == CalendarViewMode::Years {
            theme.surface.highlight_subtle
        } else {
            theme.surface.foreground.opacity(0.0)
        })
        .cursor_pointer()
        .hover(|style| {
            style
                .bg(theme.surface.highlight_subtle)
                .border_color(theme.border.interactive)
        })
        .on_click(move |_event, _window, cx| on_toggle_years(cx))
        .child(
            text_preset(div(), &theme.typography.body_sm_heavy())
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(format!("{:04}", cal.view_year))),
        )
        .child(render_chevron(
            theme.text.neutral_secondary,
            cal.view_mode == CalendarViewMode::Years,
        ));

    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w(grid_width)
        .mb(theme.spacing.s)
        .child(nav_button("prev", false, on_prev))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(theme.spacing.two_xs)
                .child(month_trigger)
                .child(year_trigger),
        )
        .child(nav_button("next", true, on_next));

    let body: AnyElement = match cal.view_mode {
        CalendarViewMode::Months => {
            let mut rows = div().flex().flex_col().gap(theme.spacing.two_xs).w(grid_width);
            for chunk_start in (1u8..=12).step_by(3) {
                let mut row = div().flex().flex_row().gap(theme.spacing.two_xs).w_full();
                for month in chunk_start..(chunk_start + 3) {
                    let active = month == cal.view_month;
                    let on_select = Rc::clone(&on_select_month);
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-m-{month}")))
                            .flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .h(px(34.0))
                            .rounded(theme.radius.m)
                            .cursor_pointer()
                            .bg(if active {
                                theme.interactive.accent_default
                            } else {
                                theme.surface.highlight_subtle
                            })
                            .hover(|style| {
                                if active {
                                    style
                                } else {
                                    style.bg(theme.surface.highlight)
                                }
                            })
                            .on_click(move |_event, _window, cx| on_select(month, cx))
                            .child(
                                text_preset(div(), &theme.typography.label_sm())
                                    .text_color(if active {
                                        theme.text.accent_primary
                                    } else {
                                        theme.text.neutral_primary
                                    })
                                    .child(SharedString::from(month_short_name(month))),
                            ),
                    );
                }
                rows = rows.child(row);
            }
            rows.into_any_element()
        }
        CalendarViewMode::Years => {
            // Show a 5x4 (20-year) window centered near `view_year`, with bounds clamped.
            let start_year = (cal.view_year - 8).clamp(MIN_CALENDAR_YEAR, MAX_CALENDAR_YEAR - 19);
            let mut rows = div().flex().flex_col().gap(theme.spacing.two_xs).w(grid_width);
            for row_idx in 0..5 {
                let mut row = div().flex().flex_row().gap(theme.spacing.two_xs).w_full();
                for col_idx in 0..4 {
                    let year = start_year + row_idx * 4 + col_idx;
                    let active = year == cal.view_year;
                    let on_select = Rc::clone(&on_select_year);
                    row = row.child(
                        div()
                            .id(SharedString::from(format!("{id_prefix}-y-{year}")))
                            .flex()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .h(px(32.0))
                            .rounded(theme.radius.m)
                            .cursor_pointer()
                            .bg(if active {
                                theme.interactive.accent_default
                            } else {
                                theme.surface.highlight_subtle
                            })
                            .hover(|style| {
                                if active {
                                    style
                                } else {
                                    style.bg(theme.surface.highlight)
                                }
                            })
                            .on_click(move |_event, _window, cx| on_select(year, cx))
                            .child(
                                text_preset(div(), &theme.typography.label_sm())
                                    .text_color(if active {
                                        theme.text.accent_primary
                                    } else {
                                        theme.text.neutral_primary
                                    })
                                    .child(SharedString::from(format!("{year}"))),
                            ),
                    );
                }
                rows = rows.child(row);
            }
            rows.into_any_element()
        }
        CalendarViewMode::Days => {
            let mut weekday_row = div().flex().flex_row().w(grid_width);
            for label in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
                weekday_row = weekday_row.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(DAY_CELL_SIZE))
                        .h(px(28.0))
                        .child(
                            text_preset(div(), &theme.typography.label_xs())
                                .text_color(theme.text.neutral_secondary)
                                .child(SharedString::from(label)),
                        ),
                );
            }

            let weeks = calendar_grid_cells(cal.view_year, cal.view_month);
            let mut weeks_col = div().flex().flex_col().gap(px(2.0)).w(grid_width);
            for (week_idx, week) in weeks.into_iter().enumerate() {
                let mut row = div().flex().flex_row().w(grid_width);
                for (col_idx, (date, outside_month)) in week.into_iter().enumerate() {
                    let is_today = date == today;
                    let is_focused = cal.focused_day == Some(date);
                    let (is_endpoint, is_range_mid, is_range_start, is_range_end) = match mode {
                        DatePickerMode::Single => {
                            let selected = selected_single == Some(date);
                            (selected, false, selected, selected)
                        }
                        DatePickerMode::Range => {
                            let from = selected_range.from;
                            let to = selected_range.to;
                            let start = from == Some(date);
                            let end = to == Some(date);
                            let mid = matches!((from, to), (Some(f), Some(t)) if date > f && date < t);
                            (start || end, mid, start, end)
                        }
                    };

                    let on_select = Rc::clone(&on_select_day);
                    let day_sel = format!("openui-cal-day-{debug_prefix}-{}", date.to_iso());
                    let mut day_box = div()
                        .id(SharedString::from(format!(
                            "{id_prefix}-d-{week_idx}-{col_idx}"
                        )))
                        .debug_selector(move || day_sel.clone())
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(DAY_CELL_SIZE))
                        .h(px(DAY_CELL_SIZE))
                        .cursor_pointer();

                    if is_endpoint {
                        day_box = day_box.bg(theme.interactive.accent_default);
                        if is_range_start && is_range_end {
                            day_box = day_box.rounded(theme.radius.m);
                        } else if is_range_start {
                            day_box = day_box
                                .rounded_tl(theme.radius.m)
                                .rounded_bl(theme.radius.m);
                        } else {
                            day_box = day_box
                                .rounded_tr(theme.radius.m)
                                .rounded_br(theme.radius.m);
                        }
                    } else if is_range_mid {
                        day_box = day_box.bg(theme.surface.highlight);
                    } else if is_today {
                        day_box = day_box
                            .bg(theme.surface.sunk)
                            .border_1()
                            .border_color(theme.border.interactive)
                            .rounded(theme.radius.m);
                    } else {
                        day_box = day_box.rounded(theme.radius.m);
                    }

                    if is_focused {
                        day_box = day_box
                            .border_1()
                            .border_color(theme.border.interactive_emphasis)
                            .shadow(focus_ring_shadow(theme.border.interactive));
                    } else if is_today && is_range_mid {
                        day_box = day_box
                            .border_1()
                            .border_color(theme.border.interactive);
                    }

                    if !is_endpoint {
                        day_box = day_box.hover(|style| style.bg(theme.surface.highlight_subtle));
                    }

                    let text_color = if is_endpoint {
                        theme.text.accent_primary
                    } else if outside_month {
                        theme.text.neutral_tertiary
                    } else {
                        theme.text.neutral_primary
                    };

                    day_box = day_box
                        .when(outside_month && !is_endpoint, |box_el| box_el.opacity(0.65))
                        .on_click(move |_event, window, cx| on_select(date, window, cx))
                        .child(
                            text_preset(div(), &theme.typography.label_sm())
                                .text_color(text_color)
                                .child(SharedString::from(format!("{}", date.day))),
                        );
                    row = row.child(day_box);
                }
                weeks_col = weeks_col.child(row);
            }

            div()
                .flex()
                .flex_col()
                .child(weekday_row)
                .child(weeks_col)
                .into_any_element()
        }
    };

    div()
        .flex()
        .flex_col()
        .p(theme.spacing.l)
        .rounded(theme.radius.two_xl)
        .bg(theme.surface.foreground)
        .border_1()
        .border_color(theme.border.interactive)
        .shadow(theme.shadow.s.clone())
        .child(header)
        .child(body)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// DatePicker
// ---------------------------------------------------------------------------

struct DatePickerState {
    focus_handle: FocusHandle,
    open: bool,
    single: Option<SimpleDate>,
    range: DateRangeValue,
    calendar: CalendarState,
    trigger_bounds: Option<Bounds<Pixels>>,
    initialized: bool,
    last_emitted: Option<Value>,
}

impl DatePickerState {
    fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            open: false,
            single: None,
            range: DateRangeValue::default(),
            calendar: CalendarState::default(),
            trigger_bounds: None,
            initialized: false,
            last_emitted: None,
        }
    }
}

fn apply_datepicker_day_selection(
    state: &Entity<DatePickerState>,
    writer: &(impl Fn(Value, &mut App) + ?Sized),
    weak: &WeakEntity<OpenUiView>,
    mode: DatePickerMode,
    date: SimpleDate,
    window: &mut Window,
    cx: &mut App,
) {
    let (emitted, closed, focus_handle) = state.update(cx, |s, cx| {
        s.calendar.move_focused_day(date);
        let val = match mode {
            DatePickerMode::Single => {
                if s.single == Some(date) {
                    s.single = None;
                    s.open = false;
                    Value::string("")
                } else {
                    s.single = Some(date);
                    s.open = false;
                    Value::string(date.to_iso())
                }
            }
            DatePickerMode::Range => {
                match (s.range.from, s.range.to) {
                    (Some(from), None) => {
                        s.range = normalize_range(Some(from), Some(date));
                        s.open = false;
                    }
                    _ => {
                        s.range = DateRangeValue {
                            from: Some(date),
                            to: None,
                        };
                    }
                }
                s.range.to_value()
            }
        };
        s.last_emitted = Some(val.clone());
        let closed = !s.open;
        let focus_handle = s.focus_handle.clone();
        cx.notify();
        (val, closed, focus_handle)
    });
    if closed {
        focus_handle.focus(window);
    }
    writer(emitted, cx);
    let _ = weak.update(cx, |_v, cx| cx.notify());
}

fn render_date_picker(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = field_name_arc(text_value(&element.props, "name"));
    let mode = if text_value(&element.props, "mode").as_deref() == Some("range") {
        DatePickerMode::Range
    } else {
        DatePickerMode::Single
    };
    let placeholder = text_value(&element.props, "placeholder").unwrap_or_else(|| match mode {
        DatePickerMode::Single => "Select a date".to_owned(),
        DatePickerMode::Range => "Select a range".to_owned(),
    });
    let value_prop = element.props.get("value");
    let binding = value_prop.and_then(Value::as_binding).cloned();
    let literal = value_prop
        .filter(|value| value.as_binding().is_none())
        .cloned()
        .or_else(|| element.props.get("defaultValue").cloned());
    let external = binding
        .as_ref()
        .and_then(|binding| scope.state(&binding.target))
        .or(literal);
    let rules = element
        .props
        .get("rules")
        .cloned()
        .unwrap_or_else(Value::empty_object);
    let form = scope.form_name();
    let view = scope.weak_view();
    let enabled = !scope.streaming();
    let status = scope.widget::<FieldStatus>(cx, |_| FieldStatus::default());
    let form_state = form
        .as_deref()
        .and_then(|name| form_state_entity(&view, name));

    if let Some(field_name) = name.as_deref() {
        if !rules.is_nullish() {
            scope.register_field(field_name, rules.clone());
        }
        let seed = external.clone().unwrap_or(Value::string(""));
        scope.ensure_field(field_name, seed, "select");
    }

    let writer = make_field_writer(
        view.clone(),
        form.clone(),
        name.clone(),
        binding.clone(),
        rules,
        "select",
        status.clone(),
        form_state,
        true,
    );

    let state = scope.widget::<DatePickerState>(cx, DatePickerState::new);
    state.update(cx, |state, _cx| {
        let should_sync = !state.initialized
            || (binding.is_some()
                && !state.open
                && external.as_ref() != state.last_emitted.as_ref());
        if should_sync {
            if let Some(ext) = &external {
                match mode {
                    DatePickerMode::Single => {
                        state.single = value_text(ext).and_then(|s| SimpleDate::parse_iso(&s));
                        if let Some(date) = state.single {
                            state.calendar.jump_to(date);
                        }
                    }
                    DatePickerMode::Range => {
                        state.range = DateRangeValue::from_value(ext);
                        if let Some(date) = state.range.from {
                            state.calendar.jump_to(date);
                        }
                    }
                }
            } else if !state.initialized {
                state.single = None;
                state.range = DateRangeValue::default();
            }
            state.initialized = true;
        }
    });

    let (open, single, range, cal_snapshot, focus_handle) = {
        let s = state.read(cx);
        (
            s.open,
            s.single,
            s.range.clone(),
            s.calendar.clone(),
            s.focus_handle.clone(),
        )
    };

    let display_text = match mode {
        DatePickerMode::Single => single.map(SimpleDate::format_display),
        DatePickerMode::Range => range.format_display(),
    };
    let has_value = match mode {
        DatePickerMode::Single => single.is_some(),
        DatePickerMode::Range => range.from.is_some() && range.to.is_some(),
    };
    let error = name
        .as_deref()
        .and_then(|field| field_error(cx, &view, form.as_ref(), field, &status));
    let node_key = scope.node_key();
    let weak = scope.weak_view();
    let stmt_id = element
        .statement_id
        .as_deref()
        .unwrap_or(node_key.as_str());

    let focus_border = if error.is_some() {
        theme.border.danger_emphasis
    } else {
        theme.border.interactive_emphasis
    };
    let focus_ring = if error.is_some() {
        theme.border.danger
    } else {
        theme.border.interactive
    };
    let track_trigger_focus = enabled || focus_handle.is_focused(window);

    let mut trigger = div()
        .id(SharedString::from(format!("datepicker-trigger-{node_key}")))
        .debug_selector({
            let id = element
                .statement_id
                .as_deref()
                .map_or_else(|| node_key.clone(), str::to_owned);
            move || format!("openui-datepicker-{id}")
        })
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(theme.spacing.s)
        .w_full()
        .px(theme.spacing.m)
        .py(theme.spacing.s)
        .rounded(theme.radius.m)
        .border_1()
        .border_color(if error.is_some() {
            theme.border.danger_emphasis
        } else if open {
            theme.border.interactive
        } else {
            theme.border.default
        })
        .bg(theme.surface.sunk)
        .shadow(theme.shadow.s.clone())
        .when(track_trigger_focus, |trigger| {
            trigger.track_focus(&focus_handle.clone().tab_stop(enabled))
        })
        .child(
            text_preset(div(), &theme.typography.body_default())
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_color(if has_value || display_text.is_some() {
                    theme.text.neutral_primary
                } else {
                    theme.text.neutral_secondary
                })
                .child(SharedString::from(display_text.unwrap_or(placeholder))),
        )
        .child(render_chevron(theme.text.neutral_secondary, open));

    if enabled {
        let state_click = state.clone();
        let state_keys = state.clone();
        let focus_click = focus_handle.clone();
        let focus_keys = focus_handle.clone();
        let weak_click = weak.clone();
        let weak_keys = weak.clone();
        let writer_keys = writer.clone();
        trigger = trigger
            .cursor_pointer()
            .hover(|style| style.border_color(theme.border.interactive))
            .focus(move |style| {
                style
                    .border_color(focus_border)
                    .shadow(focus_ring_shadow(focus_ring))
            })
            .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                focus_click.focus(window);
                state_click.update(cx, |s, cx| {
                    s.open = !s.open;
                    if s.open {
                        s.calendar.view_mode = CalendarViewMode::Days;
                        let anchor = s.single.or(s.range.from);
                        s.calendar.ensure_focused_day(anchor);
                    }
                    cx.notify();
                });
                let _ = weak_click.update(cx, |_view, cx| cx.notify());
            })
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let mut activate_day: Option<SimpleDate> = None;
                let mut handled = false;
                let mut refocus = false;
                state_keys.update(cx, |s, cx| {
                    if !s.open {
                        if matches!(key, "enter" | "space" | "down") {
                            s.open = true;
                            s.calendar.view_mode = CalendarViewMode::Days;
                            let anchor = s.single.or(s.range.from);
                            s.calendar.ensure_focused_day(anchor);
                            handled = true;
                            cx.notify();
                        }
                        return;
                    }
                    let anchor = s.single.or(s.range.from);
                    match key {
                        "escape" => {
                            if s.calendar.view_mode != CalendarViewMode::Days {
                                s.calendar.view_mode = CalendarViewMode::Days;
                            } else {
                                s.open = false;
                                refocus = true;
                            }
                            handled = true;
                            cx.notify();
                        }
                        "left" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            s.calendar.move_focused_day(cur.add_days(-1));
                            handled = true;
                            cx.notify();
                        }
                        "right" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            s.calendar.move_focused_day(cur.add_days(1));
                            handled = true;
                            cx.notify();
                        }
                        "up" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            s.calendar.move_focused_day(cur.add_days(-7));
                            handled = true;
                            cx.notify();
                        }
                        "down" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            s.calendar.move_focused_day(cur.add_days(7));
                            handled = true;
                            cx.notify();
                        }
                        "home" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            let wd = i32::from(weekday_sun0(cur.year, cur.month, cur.day));
                            s.calendar.move_focused_day(cur.add_days(-wd));
                            handled = true;
                            cx.notify();
                        }
                        "end" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            let wd = i32::from(weekday_sun0(cur.year, cur.month, cur.day));
                            s.calendar.move_focused_day(cur.add_days(6 - wd));
                            handled = true;
                            cx.notify();
                        }
                        "pageup" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            let delta = if event.keystroke.modifiers.shift {
                                -12
                            } else {
                                -1
                            };
                            s.calendar.move_focused_day(cur.add_months(delta));
                            handled = true;
                            cx.notify();
                        }
                        "pagedown" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            let delta = if event.keystroke.modifiers.shift {
                                12
                            } else {
                                1
                            };
                            s.calendar.move_focused_day(cur.add_months(delta));
                            handled = true;
                            cx.notify();
                        }
                        "enter" | "space" if s.calendar.view_mode == CalendarViewMode::Days => {
                            let cur = s.calendar.ensure_focused_day(anchor);
                            activate_day = Some(cur);
                            handled = true;
                        }
                        _ => {}
                    }
                });
                if handled {
                    cx.stop_propagation();
                }
                if refocus {
                    focus_keys.focus(window);
                }
                if let Some(date) = activate_day {
                    apply_datepicker_day_selection(
                        &state_keys,
                        &*writer_keys,
                        &weak_keys,
                        mode,
                        date,
                        window,
                        cx,
                    );
                } else if handled {
                    let _ = weak_keys.update(cx, |_view, cx| cx.notify());
                }
            });
    } else {
        trigger = trigger.opacity(0.6).cursor_default();
    }

    let state_bounds = state.clone();
    let mut field = div()
        .relative()
        .w_full()
        .on_children_prepainted(move |bounds, _window, cx| {
            let first = bounds.first().copied();
            state_bounds.update(cx, |s, _cx| {
                s.trigger_bounds = first;
            });
        })
        .child(trigger);

    if open && enabled {
        let state_out = state.clone();
        let weak_out = weak.clone();
        let state_prev = state.clone();
        let weak_prev = weak.clone();
        let state_next = state.clone();
        let weak_next = weak.clone();
        let state_tm = state.clone();
        let weak_tm = weak.clone();
        let state_ty = state.clone();
        let weak_ty = weak.clone();
        let state_sm = state.clone();
        let weak_sm = weak.clone();
        let state_sy = state.clone();
        let weak_sy = weak.clone();
        let state_day = state.clone();
        let weak_day = weak.clone();
        let writer_day = writer.clone();

        let cal_panel = render_calendar_panel(
            CalendarPanelSpec {
                id_prefix: &format!("dp-{node_key}"),
                debug_prefix: stmt_id,
                theme: &theme,
                cal: &cal_snapshot,
                mode,
                selected_single: single,
                selected_range: &range,
            },
            CalendarCallbacks {
                on_prev_month: Rc::new(move |cx| {
                    state_prev.update(cx, |s, cx| {
                        let (y, m) = step_month(s.calendar.view_year, s.calendar.view_month, -1);
                        s.calendar.view_year = y;
                        s.calendar.view_month = m;
                        cx.notify();
                    });
                    let _ = weak_prev.update(cx, |_v, cx| cx.notify());
                }),
                on_next_month: Rc::new(move |cx| {
                    state_next.update(cx, |s, cx| {
                        let (y, m) = step_month(s.calendar.view_year, s.calendar.view_month, 1);
                        s.calendar.view_year = y;
                        s.calendar.view_month = m;
                        cx.notify();
                    });
                    let _ = weak_next.update(cx, |_v, cx| cx.notify());
                }),
                on_toggle_months: Rc::new(move |cx| {
                    state_tm.update(cx, |s, cx| {
                        s.calendar.view_mode = if s.calendar.view_mode == CalendarViewMode::Months {
                            CalendarViewMode::Days
                        } else {
                            CalendarViewMode::Months
                        };
                        cx.notify();
                    });
                    let _ = weak_tm.update(cx, |_v, cx| cx.notify());
                }),
                on_toggle_years: Rc::new(move |cx| {
                    state_ty.update(cx, |s, cx| {
                        s.calendar.view_mode = if s.calendar.view_mode == CalendarViewMode::Years {
                            CalendarViewMode::Days
                        } else {
                            CalendarViewMode::Years
                        };
                        cx.notify();
                    });
                    let _ = weak_ty.update(cx, |_v, cx| cx.notify());
                }),
                on_select_month: Rc::new(move |month, cx| {
                    state_sm.update(cx, |s, cx| {
                        s.calendar.view_month = month;
                        s.calendar.view_mode = CalendarViewMode::Days;
                        cx.notify();
                    });
                    let _ = weak_sm.update(cx, |_v, cx| cx.notify());
                }),
                on_select_year: Rc::new(move |year, cx| {
                    state_sy.update(cx, |s, cx| {
                        s.calendar.view_year = year.clamp(MIN_CALENDAR_YEAR, MAX_CALENDAR_YEAR);
                        s.calendar.view_mode = CalendarViewMode::Days;
                        cx.notify();
                    });
                    let _ = weak_sy.update(cx, |_v, cx| cx.notify());
                }),
                on_select_day: Rc::new(move |date, window, cx| {
                    apply_datepicker_day_selection(
                        &state_day,
                        &*writer_day,
                        &weak_day,
                        mode,
                        date,
                        window,
                        cx,
                    );
                }),
            },
        );

        let popup_container = div()
            .id(SharedString::from(format!("datepicker-menu-{node_key}")))
            .on_mouse_down_out(move |event, _window, cx| {
                let inside_trigger = state_out
                    .read(cx)
                    .trigger_bounds
                    .is_some_and(|bounds| point_in_bounds(bounds, event.position));
                if !inside_trigger {
                    state_out.update(cx, |s, cx| {
                        s.open = false;
                        cx.notify();
                    });
                    let _ = weak_out.update(cx, |_v, cx| cx.notify());
                }
            })
            .child(cal_panel);

        let trigger_bounds = state.read(cx).trigger_bounds;
        let overlay: AnyElement = if let Some(bounds) = trigger_bounds {
            PopupPositioner::new(bounds)
                .preferred(PopupSide::Bottom)
                .offset(px(5.0))
                .margin(px(8.0))
                .occlude()
                .child(popup_container)
                .into_any_element()
        } else {
            div()
                .absolute()
                .top(px(42.0))
                .left_0()
                .child(popup_container)
                .into_any_element()
        };
        field = field.child(deferred(overlay).with_priority(10));
    }

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    column = column.child(field);
    if let Some(message) = error {
        column = column.child(error_row(&theme, &message));
    }
    motion::enter(column, scope)
}

// ---------------------------------------------------------------------------
// EditableTable
// ---------------------------------------------------------------------------

/// Column editor kind for [`EditableTable`](super).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditableCellType {
    /// Free text string.
    #[default]
    Text,
    /// Numeric value parsed to `f64`.
    Number,
    /// Single ISO date (`"YYYY-MM-DD"`).
    DateSingle,
    /// Select dropdown with `{ value, label }` options.
    Select,
    /// URL string with link badge.
    Url,
}

impl EditableCellType {
    fn from_str(raw: Option<&str>) -> Self {
        match raw {
            Some("number") => Self::Number,
            Some("date-single") => Self::DateSingle,
            Some("select") => Self::Select,
            Some("url") => Self::Url,
            _ => Self::Text,
        }
    }
}

/// Option for a `select` column inside `EditableTable`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditableSelectOption {
    /// Option value written to the row cell.
    pub value: String,
    /// Human-readable option label.
    pub label: String,
}

/// Resolved column definition for `EditableTable`.
#[derive(Clone, Debug, PartialEq)]
pub struct EditableColumnDef {
    /// Column key.
    pub key: String,
    /// Display header label.
    pub header: String,
    /// Editor type.
    pub kind: EditableCellType,
    /// Column minimum/target width in pixels.
    pub width: f32,
    /// Options for `select` columns.
    pub options: Vec<EditableSelectOption>,
}

/// One row of `EditableTable` data.
#[derive(Clone, Debug, PartialEq)]
pub struct EditableRowData {
    /// Stable row id.
    pub id: String,
    /// Positional cell values aligned to `columns`.
    pub cells: Vec<Value>,
}

/// Parses `EditableTable` columns from evaluated props.
pub fn parse_editable_columns(element: &ElementNode) -> Vec<EditableColumnDef> {
    let Some(values) = props::array(&element.props, "columns") else {
        return Vec::new();
    };
    let mut columns = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let Some(obj) = value.as_object() else {
            continue;
        };
        let kind = EditableCellType::from_str(obj.get("type").and_then(Value::as_str));
        let key = obj
            .get("key")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("col_{index}"), str::to_owned);
        let header = obj
            .get("header")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let width = obj
            .get("width")
            .and_then(Value::as_number)
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(120.0, |w| (w as f32).max(60.0));
        let options = obj
            .get("options")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let o = item.as_object()?;
                        let val = o.get("value").and_then(value_text)?;
                        let label = o
                            .get("label")
                            .and_then(value_text)
                            .unwrap_or_else(|| val.clone());
                        Some(EditableSelectOption { value: val, label })
                    })
                    .collect()
            })
            .unwrap_or_default();
        columns.push(EditableColumnDef {
            key,
            header,
            kind,
            width,
            options,
        });
    }
    columns
}

/// Parses `EditableTable` rows from evaluated props (`[{ id, values }]`).
pub fn parse_editable_rows(
    element: &ElementNode,
    col_count: usize,
) -> Vec<EditableRowData> {
    let Some(values) = props::array(&element.props, "data") else {
        return Vec::new();
    };
    parse_rows_from_slice(values, col_count)
}

fn parse_rows_from_slice(values: &[Value], col_count: usize) -> Vec<EditableRowData> {
    let mut rows = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let Some(obj) = value.as_object() else {
            continue;
        };
        let id = obj
            .get("id")
            .and_then(value_text)
            .unwrap_or_else(|| index.to_string());
        let raw_cells = obj
            .get("values")
            .and_then(Value::as_array)
            .unwrap_or(&[]);
        let mut cells = Vec::with_capacity(col_count);
        for col_idx in 0..col_count {
            cells.push(raw_cells.get(col_idx).cloned().unwrap_or_else(|| Value::string("")));
        }
        rows.push(EditableRowData { id, cells });
    }
    rows
}

/// Counts how many cells differ between `baseline` and `current`, matched by row `id`.
pub fn count_changed_cells(
    baseline: &[EditableRowData],
    current: &[EditableRowData],
    col_count: usize,
) -> usize {
    let mut changed = 0;
    for base_row in baseline {
        let Some(cur_row) = current.iter().find(|r| r.id == base_row.id) else {
            continue;
        };
        for col in 0..col_count {
            let a = base_row.cells.get(col);
            let b = cur_row.cells.get(col);
            if a != b {
                changed += 1;
            }
        }
    }
    changed
}

/// Serializes rows back to `[{ id, values }]` matching React's `EditableTableData`.
pub fn rows_to_value(rows: &[EditableRowData]) -> Value {
    Value::array(
        rows.iter()
            .map(|row| {
                let mut obj = IndexMap::new();
                obj.insert("id".to_owned(), Value::string(row.id.clone()));
                obj.insert("values".to_owned(), Value::array(row.cells.clone()));
                Value::object(obj)
            })
            .collect(),
    )
}

/// Parses an edited number string using React's `EditableNumberCell` rule (`NaN` -> `0.0`).
pub fn parse_editable_number(raw: &str) -> f64 {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(0.0)
}

fn cell_display_text(value: &Value) -> String {
    match value {
        Value::Undefined | Value::Null => String::new(),
        Value::String(s) => s.to_string(),
        Value::Number(n) => js::number_to_string(*n),
        Value::Bool(b) => b.to_string(),
        other => other.to_json().to_json_string(),
    }
}

fn is_valid_http_or_domain_url(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return false;
    }
    let without_scheme = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let host = without_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let host_no_port = host.split(':').next().unwrap_or("");
    host_no_port.contains('.')
        && !host_no_port.starts_with('.')
        && !host_no_port.ends_with('.')
}

fn safe_open_url(raw: &str) -> Option<String> {
    let s = raw.trim();
    if !is_valid_http_or_domain_url(s) {
        return None;
    }
    if s.starts_with("https://") || s.starts_with("http://") {
        Some(s.to_owned())
    } else {
        Some(format!("https://{s}"))
    }
}

// --- Inline cell text editor entity (supports IME, clipboard, selection, keyboard nav) ---

type CellCommitCallback = Rc<dyn Fn(String, Option<(isize, isize)>, &mut App)>;
type CellCancelCallback = Rc<dyn Fn(&mut App)>;

struct CellTextEditor {
    focus_handle: FocusHandle,
    needs_focus: bool,
    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    text_color: Hsla,
    selection_color: Hsla,
    cursor_color: Hsla,
    on_commit: Option<CellCommitCallback>,
    on_cancel: Option<CellCancelCallback>,
}

impl CellTextEditor {
    fn new(
        initial: String,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let len = initial.len();
        Self {
            focus_handle: cx.focus_handle(),
            needs_focus: true,
            content: initial,
            selected_range: 0..len,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
            text_color: gpui::black(),
            selection_color: gpui::black(),
            cursor_color: gpui::black(),
            on_commit: None,
            on_cancel: None,
        }
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn prev_char_boundary(s: &str, offset: usize) -> usize {
        let offset = offset.min(s.len());
        if offset == 0 {
            return 0;
        }
        s[..offset]
            .char_indices()
            .next_back()
            .map_or(0, |(idx, _)| idx)
    }

    fn next_char_boundary(s: &str, offset: usize) -> usize {
        let offset = offset.min(s.len());
        if offset >= s.len() {
            return s.len();
        }
        s[offset..]
            .char_indices()
            .nth(1)
            .map_or(s.len(), |(idx, _)| offset + idx)
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<'_, Self>) {
        let offset = offset.min(self.content.len());
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<'_, Self>) {
        let offset = offset.min(self.content.len());
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        cx.notify();
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        let mut utf8 = 0;
        for ch in self.content.chars() {
            if utf8 >= offset {
                break;
            }
            utf8 += ch.len_utf8();
            utf16 += ch.len_utf16();
        }
        utf16
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn handle_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let ks = &event.keystroke;
        let shift = ks.modifiers.shift;
        if ks.modifiers.secondary() {
            match ks.key.as_str() {
                "a" => {
                    self.selected_range = 0..self.content.len();
                    self.selection_reversed = false;
                    cx.notify();
                }
                "c" if !self.selected_range.is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.content[self.selected_range.clone()].to_owned(),
                    ));
                }
                "x" if !self.selected_range.is_empty() => {
                    let text = self.content[self.selected_range.clone()].to_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.replace_text_in_range(None, "", window, cx);
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let cleaned = text.replace(['\n', '\r'], " ");
                        self.replace_text_in_range(None, &cleaned, window, cx);
                    }
                }
                _ => {}
            }
            return;
        }

        match ks.key.as_str() {
            "enter" => {
                if let Some(on_commit) = self.on_commit.clone() {
                    on_commit(self.content.clone(), Some((1, 0)), cx);
                }
            }
            "tab" => {
                if let Some(on_commit) = self.on_commit.clone() {
                    let delta = if shift { (0, -1) } else { (0, 1) };
                    on_commit(self.content.clone(), Some(delta), cx);
                }
            }
            "escape" => {
                if let Some(on_cancel) = self.on_cancel.clone() {
                    on_cancel(cx);
                }
            }
            "backspace" => {
                if self.selected_range.is_empty() {
                    let prev = Self::prev_char_boundary(&self.content, self.cursor_offset());
                    self.select_to(prev, cx);
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "delete" => {
                if self.selected_range.is_empty() {
                    let next = Self::next_char_boundary(&self.content, self.cursor_offset());
                    self.select_to(next, cx);
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            "left" => {
                let target = Self::prev_char_boundary(&self.content, self.cursor_offset());
                if shift {
                    self.select_to(target, cx);
                } else if self.selected_range.is_empty() {
                    self.move_to(target, cx);
                } else {
                    self.move_to(self.selected_range.start, cx);
                }
            }
            "right" => {
                let target = Self::next_char_boundary(&self.content, self.cursor_offset());
                if shift {
                    self.select_to(target, cx);
                } else if self.selected_range.is_empty() {
                    self.move_to(target, cx);
                } else {
                    self.move_to(self.selected_range.end, cx);
                }
            }
            "home" => {
                if shift {
                    self.select_to(0, cx);
                } else {
                    self.move_to(0, cx);
                }
            }
            "end" => {
                let end = self.content.len();
                if shift {
                    self.select_to(end, cx);
                } else {
                    self.move_to(end, cx);
                }
            }
            _ => {}
        }
    }
}

impl EntityInputHandler for CellTextEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());
        if self.content.is_char_boundary(start) && self.content.is_char_boundary(end) {
            self.content = format!(
                "{}{}{}",
                &self.content[..start],
                new_text,
                &self.content[end..]
            );
            let cursor = start + new_text.len();
            self.selected_range = cursor..cursor;
            self.selection_reversed = false;
            self.marked_range = None;
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());
        if self.content.is_char_boundary(start) && self.content.is_char_boundary(end) {
            self.content = format!(
                "{}{}{}",
                &self.content[..start],
                new_text,
                &self.content[end..]
            );
            if !new_text.is_empty() {
                self.marked_range = Some(start..start + new_text.len());
            }
            if let Some(sel) = new_selected_range_utf16 {
                let rel = self.range_from_utf16(&sel);
                let s = (start + rel.start).min(self.content.len());
                let e = (start + rel.end).min(self.content.len());
                self.selected_range = s.min(e)..s.max(e);
                self.selection_reversed = e < s;
            } else {
                let cursor = start + new_text.len();
                self.selected_range = cursor..cursor;
                self.selection_reversed = false;
            }
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.last_layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        let start = range.start.min(self.content.len());
        let end = range.end.min(self.content.len());
        Some(Bounds::from_corners(
            point(bounds.left() + layout.x_for_index(start), bounds.top()),
            point(bounds.left() + layout.x_for_index(end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let layout = self.last_layout.as_ref()?;
        let local_x = point.x - bounds.left();
        let idx = layout.closest_index_for_x(local_x).min(self.content.len());
        Some(self.offset_to_utf16(idx))
    }
}

struct CellTextElement {
    editor: Entity<CellTextEditor>,
}

struct CellTextPrepaint {
    line: ShapedLine,
    selection: Option<gpui::PaintQuad>,
    cursor: Option<gpui::PaintQuad>,
}

impl IntoElement for CellTextElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CellTextElement {
    type RequestLayoutState = ();
    type PrepaintState = CellTextPrepaint;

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
        let line_height = window.line_height().max(px(16.0));
        let mut style = Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = line_height.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let editor = self.editor.read(cx);
        let focused = editor.focus_handle.is_focused(window);
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height().max(px(16.0));
        let text: SharedString = if editor.content.is_empty() {
            " ".into()
        } else {
            editor.content.clone().into()
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color: editor.text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let selection = if !editor.content.is_empty() && !editor.selected_range.is_empty() {
            let s = editor.selected_range.start.min(editor.content.len());
            let e = editor.selected_range.end.min(editor.content.len());
            Some(fill(
                Bounds::from_corners(
                    point(bounds.left() + shaped.x_for_index(s), bounds.top()),
                    point(
                        bounds.left() + shaped.x_for_index(e),
                        bounds.top() + line_height,
                    ),
                ),
                editor.selection_color,
            ))
        } else {
            None
        };
        let cursor = if focused && (editor.content.is_empty() || editor.selected_range.is_empty()) {
            let offset = editor.cursor_offset().min(editor.content.len());
            let x = if editor.content.is_empty() {
                px(0.0)
            } else {
                shaped.x_for_index(offset)
            };
            Some(fill(
                Bounds::new(
                    point(bounds.left() + x, bounds.top()),
                    size(px(1.5), line_height),
                ),
                editor.cursor_color,
            ))
        } else {
            None
        };
        CellTextPrepaint {
            line: shaped,
            selection,
            cursor,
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
        let (focus_handle, line_height) = {
            let editor = self.editor.read(cx);
            (editor.focus_handle.clone(), window.line_height().max(px(16.0)))
        };
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        if let Some(sel) = prepaint.selection.take() {
            window.paint_quad(sel);
        }
        let _ = prepaint
            .line
            .paint(bounds.origin, line_height, window, cx);
        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let line = prepaint.line.clone();
        self.editor.update(cx, |editor, _cx| {
            editor.last_layout = Some(line);
            editor.last_bounds = Some(bounds);
        });
    }
}

/// Retained edit buffer and interaction state for `EditableTable`.
pub struct EditableTableState {
    focus_handle: FocusHandle,
    rows: Vec<EditableRowData>,
    baseline: Option<Vec<EditableRowData>>,
    selected: Option<(usize, usize)>,
    editing: Option<(usize, usize)>,
    cell_editor: Option<Entity<CellTextEditor>>,
    editing_bounds: Option<Bounds<Pixels>>,
    popup_calendar: CalendarState,
    data_fingerprint: String,
    initialized: bool,
}

impl EditableTableState {
    fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            rows: Vec::new(),
            baseline: None,
            selected: None,
            editing: None,
            cell_editor: None,
            editing_bounds: None,
            popup_calendar: CalendarState::default(),
            data_fingerprint: String::new(),
            initialized: false,
        }
    }

    /// Returns the current edited rows.
    pub fn rows(&self) -> &[EditableRowData] {
        &self.rows
    }

    /// Number of dirty cells relative to baseline.
    pub fn changed_cell_count(&self, col_count: usize) -> usize {
        self.baseline
            .as_deref()
            .map_or(0, |base| count_changed_cells(base, &self.rows, col_count))
    }

    /// Updates a single cell programmatically and clears editing state.
    pub fn set_cell(&mut self, row: usize, col: usize, value: Value) {
        if let Some(target_row) = self.rows.get_mut(row)
            && let Some(cell) = target_row.cells.get_mut(col)
        {
            *cell = value;
        }
    }

    /// Resets all edited cells back to the baseline.
    pub fn reset(&mut self) {
        if let Some(base) = &self.baseline {
            self.rows = base.clone();
        }
        self.selected = None;
        self.editing = None;
        self.cell_editor = None;
    }

    /// Marks the current rows as the new saved baseline.
    pub fn commit_baseline(&mut self) {
        self.baseline = Some(self.rows.clone());
        self.selected = None;
        self.editing = None;
        self.cell_editor = None;
    }

    fn move_selection(&mut self, d_row: isize, d_col: isize, col_count: usize) {
        let Some((r, c)) = self.selected else {
            return;
        };
        if self.rows.is_empty() || col_count == 0 {
            return;
        }
        let next_r = (r as isize + d_row).clamp(0, self.rows.len() as isize - 1) as usize;
        let next_c = (c as isize + d_col).clamp(0, col_count as isize - 1) as usize;
        self.selected = Some((next_r, next_c));
    }
}

fn data_fingerprint(rows: &[EditableRowData]) -> String {
    rows_to_value(rows).to_json().to_json_string()
}

fn render_column_type_icon(kind: EditableCellType, color: Hsla) -> AnyElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(14.0))
        .h(px(14.0))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let l = bounds.origin.x + px(2.0);
                    let r = bounds.origin.x + bounds.size.width - px(2.0);
                    let t = bounds.origin.y + px(2.0);
                    let b = bounds.origin.y + bounds.size.height - px(2.0);
                    let cx = bounds.origin.x + bounds.size.width / 2.0;
                    let cy = bounds.origin.y + bounds.size.height / 2.0;
                    let mut path = PathBuilder::stroke(px(1.4));
                    match kind {
                        EditableCellType::Text | EditableCellType::Number => {
                            path.move_to(point(l, t + px(1.0)));
                            path.line_to(point(r, t + px(1.0)));
                            path.move_to(point(cx, t + px(1.0)));
                            path.line_to(point(cx, b));
                        }
                        EditableCellType::Url => {
                            path.move_to(point(l, cy + px(2.0)));
                            path.line_to(point(cx, cy - px(2.0)));
                            path.move_to(point(cx - px(1.5), cy + px(2.0)));
                            path.line_to(point(r, cy - px(2.0)));
                        }
                        EditableCellType::DateSingle => {
                            path.move_to(point(l, t + px(2.0)));
                            path.line_to(point(r, t + px(2.0)));
                            path.line_to(point(r, b));
                            path.line_to(point(l, b));
                            path.line_to(point(l, t + px(2.0)));
                            path.move_to(point(l, t + px(5.0)));
                            path.line_to(point(r, t + px(5.0)));
                        }
                        EditableCellType::Select => {
                            for offset in [px(2.5), px(6.0), px(9.5)] {
                                path.move_to(point(l, t + offset));
                                path.line_to(point(r, t + offset));
                            }
                        }
                    }
                    if let Ok(built) = path.build() {
                        window.paint_path(built, color);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[derive(Clone, Copy)]
struct CellTarget {
    row: usize,
    col: usize,
    kind: EditableCellType,
    col_count: usize,
}

fn commit_cell_edit(
    state: &Entity<EditableTableState>,
    target: CellTarget,
    raw: String,
    nav: Option<(isize, isize)>,
    cx: &mut App,
) {
    let val = match target.kind {
        EditableCellType::Number => Value::Number(parse_editable_number(&raw)),
        _ => Value::string(raw),
    };
    state.update(cx, |s, cx| {
        s.set_cell(target.row, target.col, val);
        s.editing = None;
        s.cell_editor = None;
        if let Some((dr, dc)) = nav {
            s.move_selection(dr, dc, target.col_count);
        }
        cx.notify();
    });
}

fn begin_text_cell_edit(
    state: &Entity<EditableTableState>,
    weak: &WeakEntity<OpenUiView>,
    target: CellTarget,
    theme: &OpenUiTheme,
    window: &mut Window,
    cx: &mut App,
) {
    let initial = state
        .read(cx)
        .rows
        .get(target.row)
        .and_then(|r| r.cells.get(target.col))
        .map(cell_display_text)
        .unwrap_or_default();

    let state_commit = state.clone();
    let weak_commit = weak.clone();
    let state_cancel = state.clone();
    let weak_cancel = weak.clone();
    let text_color = theme.text.neutral_primary;
    let selection_color = theme.interactive.accent_default.opacity(0.22);
    let cursor_color = theme.text.neutral_primary;

    let editor = cx.new(|cx| {
        let mut ed = CellTextEditor::new(initial, cx);
        ed.text_color = text_color;
        ed.selection_color = selection_color;
        ed.cursor_color = cursor_color;
        ed.on_commit = Some(Rc::new(move |raw, nav, cx| {
            commit_cell_edit(&state_commit, target, raw, nav, cx);
            let _ = weak_commit.update(cx, |_v, cx| cx.notify());
        }));
        ed.on_cancel = Some(Rc::new(move |cx| {
            state_cancel.update(cx, |s, cx| {
                s.editing = None;
                s.cell_editor = None;
                cx.notify();
            });
            let _ = weak_cancel.update(cx, |_v, cx| cx.notify());
        }));
        ed
    });

    let focus = editor.read(cx).focus_handle.clone();
    focus.focus(window);

    state.update(cx, |s, cx| {
        s.selected = Some((target.row, target.col));
        s.editing = Some((target.row, target.col));
        s.cell_editor = Some(editor);
        cx.notify();
    });
    let _ = weak.update(cx, |_v, cx| cx.notify());
}

fn render_text_cell_editor(
    editor: &Entity<CellTextEditor>,
    state: &Entity<EditableTableState>,
    weak: &WeakEntity<OpenUiView>,
    target: CellTarget,
    theme: &OpenUiTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (focus_handle, needs_focus) = {
        let ed = editor.read(cx);
        (ed.focus_handle.clone(), ed.needs_focus)
    };
    if needs_focus {
        editor.update(cx, |ed, _cx| ed.needs_focus = false);
        focus_handle.focus(window);
    }
    let ed_key = editor.clone();
    let ed_out = editor.clone();
    let state_out = state.clone();
    let weak_out = weak.clone();
    div()
        .w_full()
        .cursor(CursorStyle::IBeam)
        .track_focus(&focus_handle)
        .on_key_down(move |event, window, cx| {
            ed_key.update(cx, |ed, cx| ed.handle_key(event, window, cx));
        })
        .on_mouse_down_out(move |_event, _window, cx| {
            let raw = ed_out.read(cx).content.clone();
            commit_cell_edit(&state_out, target, raw, None, cx);
            let _ = weak_out.update(cx, |_v, cx| cx.notify());
        })
        .child(
            text_preset(div(), &theme.typography.body_sm())
                .w_full()
                .text_color(theme.text.neutral_primary)
                .child(CellTextElement {
                    editor: editor.clone(),
                }),
        )
        .into_any_element()
}

fn render_editable_table(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let table_name = text_value(&element.props, "name").unwrap_or_default();
    let columns = parse_editable_columns(element);
    let col_count = columns.len();
    let prop_rows = parse_editable_rows(element, col_count);
    let fp = data_fingerprint(&prop_rows);

    let form = scope.form_name();
    let effective_form = form.clone().or_else(|| {
        (!table_name.is_empty()).then(|| Arc::<str>::from(table_name.as_str()))
    });
    let view = scope.weak_view();
    let streaming = scope.streaming();
    let interactive = !streaming;
    let node_key = scope.node_key();

    let existing_rows = if !table_name.is_empty() {
        scope
            .field(effective_form.as_deref(), &table_name)
            .and_then(|field| field.value.as_array().map(|slice| parse_rows_from_slice(slice, col_count)))
    } else {
        None
    };

    let state = scope.widget::<EditableTableState>(cx, EditableTableState::new);
    state.update(cx, |s, _cx| {
        if !s.initialized || (streaming && s.data_fingerprint != fp) {
            let seed = existing_rows.clone().unwrap_or_else(|| prop_rows.clone());
            s.rows = seed.clone();
            s.data_fingerprint = fp.clone();
            if !streaming {
                s.baseline = Some(seed);
            }
            s.initialized = true;
        } else if !streaming && s.baseline.is_none() {
            s.baseline = Some(s.rows.clone());
        } else if !streaming && s.data_fingerprint != fp && s.changed_cell_count(col_count) == 0 {
            s.rows = prop_rows.clone();
            s.baseline = Some(prop_rows.clone());
            s.data_fingerprint = fp.clone();
        }
    });

    let (rows, selected, editing, cell_editor, cal_snapshot, focus_handle) = {
        let s = state.read(cx);
        (
            s.rows.clone(),
            s.selected,
            s.editing,
            s.cell_editor.clone(),
            s.popup_calendar.clone(),
            s.focus_handle.clone(),
        )
    };
    let changed_count = if interactive {
        state.read(cx).changed_cell_count(col_count)
    } else {
        0
    };

    let min_width = px(columns
        .iter()
        .map(|c| c.width)
        .sum::<f32>()
        .max(120.0));

    // --- Header ---
    let mut header_cells = Vec::with_capacity(col_count);
    for (col_idx, col) in columns.iter().enumerate() {
        let mut cell = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s)
            .flex_1()
            .flex_shrink_0()
            .min_w(px(col.width))
            .h(px(48.0))
            .px(theme.spacing.m)
            .py(theme.spacing.s)
            .bg(theme.surface.highlight_subtle)
            .border_color(theme.border.default)
            .child(
                text_preset(div(), &theme.typography.body_sm_heavy())
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_color(theme.text.neutral_secondary)
                    .child(SharedString::from(col.header.clone())),
            )
            .child(render_column_type_icon(
                col.kind,
                theme.text.neutral_secondary,
            ));
        if col_idx + 1 != col_count {
            cell = cell.border_r_1();
        }
        header_cells.push(cell.into_any_element());
    }

    let header_row = div()
        .flex()
        .flex_row()
        .w_full()
        .border_b_1()
        .border_color(theme.border.default)
        .children(header_cells);

    // --- Body Rows ---
    let mut body_rows = Vec::with_capacity(rows.len());
    if col_count == 0 || rows.is_empty() {
        body_rows.push(
            div()
                .px(theme.spacing.m)
                .py(theme.spacing.l)
                .child(
                    text_preset(div(), &theme.typography.body_sm())
                        .text_color(theme.text.neutral_secondary)
                        .child(SharedString::from(if streaming {
                            "Loading\u{2026}"
                        } else {
                            "No data"
                        })),
                )
                .into_any_element(),
        );
    } else {
        for (row_idx, row_data) in rows.iter().enumerate() {
            let mut row_cells = Vec::with_capacity(col_count);
            for (col_idx, col) in columns.iter().enumerate() {
                let value = row_data
                    .cells
                    .get(col_idx)
                    .cloned()
                    .unwrap_or_else(|| Value::string(""));
                let is_selected = selected == Some((row_idx, col_idx));
                let is_editing = editing == Some((row_idx, col_idx));

                let stmt_id = element
                    .statement_id
                    .as_deref()
                    .unwrap_or(node_key.as_str());
                let cell_sel = format!("openui-et-cell-{stmt_id}-{row_idx}-{col_idx}");
                let mut cell = div()
                    .id(SharedString::from(format!(
                        "et-cell-{node_key}-{row_idx}-{col_idx}"
                    )))
                    .debug_selector(move || cell_sel.clone())
                    .relative()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .h(px(48.0))
                    .px(theme.spacing.m)
                    .py(theme.spacing.s)
                    .border_color(if is_selected || is_editing {
                        theme.border.interactive_selected
                    } else {
                        theme.border.default
                    });

                if is_editing {
                    cell = cell.border_2();
                } else if is_selected {
                    cell = cell.border_1();
                } else if col_idx + 1 != col_count {
                    cell = cell.border_r_1();
                }

                let target = CellTarget {
                    row: row_idx,
                    col: col_idx,
                    kind: col.kind,
                    col_count,
                };
                let inner: AnyElement = match col.kind {
                    EditableCellType::Text | EditableCellType::Number => {
                        if interactive && is_editing && let Some(editor) = &cell_editor {
                            render_text_cell_editor(
                                editor, &state, &view, target, &theme, window, cx,
                            )
                        } else {
                            let display = cell_display_text(&value);
                            let preset = if col.kind == EditableCellType::Number {
                                theme.typography.numbers_sm()
                            } else {
                                theme.typography.body_sm()
                            };
                            let mut text_div = text_preset(div(), &preset)
                                .w_full()
                                .min_w(px(0.0))
                                .truncate()
                                .text_color(theme.text.neutral_primary);
                            if col.kind == EditableCellType::Number {
                                text_div = text_div.text_right();
                            }
                            text_div
                                .child(SharedString::from(display))
                                .into_any_element()
                        }
                    }
                    EditableCellType::Url => {
                        if interactive && is_editing && let Some(editor) = &cell_editor {
                            render_text_cell_editor(
                                editor, &state, &view, target, &theme, window, cx,
                            )
                        } else {
                            let raw_url = cell_display_text(&value);
                            let openable = safe_open_url(&raw_url);
                            let mut icon_btn = div()
                                .id(SharedString::from(format!(
                                    "et-url-{node_key}-{row_idx}-{col_idx}"
                                )))
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .child(render_column_type_icon(
                                    EditableCellType::Url,
                                    theme.text.neutral_secondary,
                                ));
                            if let Some(target_url) = openable {
                                let weak_url = view.clone();
                                icon_btn = icon_btn.cursor_pointer().on_mouse_down(
                                    MouseButton::Left,
                                    move |_event, _window, cx| {
                                        cx.stop_propagation();
                                        let plan = ActionPlan {
                                            steps: vec![ActionStep::OpenUrl {
                                                url: target_url.clone(),
                                            }],
                                        };
                                        let ctx = ActionContext {
                                            form_name: None,
                                            component_type: Some("EditableTable.Url".into()),
                                        };
                                        if weak_url
                                            .update(cx, |v, cx| v.dispatch_action(&plan, ctx, cx))
                                            .is_err()
                                        {
                                            cx.open_url(&target_url);
                                        }
                                    },
                                );
                            }
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(theme.spacing.s)
                                .w_full()
                                .min_w(px(0.0))
                                .child(icon_btn)
                                .child(
                                    text_preset(div(), &theme.typography.body_sm())
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_color(theme.text.neutral_primary)
                                        .child(SharedString::from(raw_url)),
                                )
                                .into_any_element()
                        }
                    }
                    EditableCellType::Select => {
                        let raw_val = cell_display_text(&value);
                        let matched_label = col
                            .options
                            .iter()
                            .find(|opt| opt.value == raw_val)
                            .map(|opt| opt.label.clone());
                        let display = matched_label.clone().unwrap_or_else(|| {
                            if raw_val.is_empty() {
                                "Select an option".to_owned()
                            } else {
                                raw_val.clone()
                            }
                        });
                        let is_placeholder = raw_val.is_empty() && matched_label.is_none();

                        let mut trigger_inner = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(theme.spacing.xs)
                            .w_full()
                            .min_w(px(0.0))
                            .child(
                                text_preset(div(), &theme.typography.body_sm())
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_color(if is_placeholder {
                                        theme.text.neutral_secondary
                                    } else {
                                        theme.text.neutral_primary
                                    })
                                    .child(SharedString::from(display)),
                            )
                            .child(render_chevron(theme.text.neutral_secondary, is_editing));

                        if interactive && is_editing {
                            let state_out = state.clone();
                            let weak_out = view.clone();
                            let mut menu = div()
                                .id(SharedString::from(format!(
                                    "et-select-menu-{node_key}-{row_idx}-{col_idx}"
                                )))
                                .flex()
                                .flex_col()
                                .min_w(px(col.width.max(140.0)))
                                .max_h(px(240.0))
                                .overflow_y_scroll()
                                .p(px(4.0))
                                .rounded(theme.radius.xl)
                                .bg(theme.surface.menu)
                                .border_1()
                                .border_color(theme.border.default)
                                .shadow(theme.shadow.xl.clone())
                                .on_mouse_down_out(move |_event, _window, cx| {
                                    state_out.update(cx, |s, cx| {
                                        s.editing = None;
                                        cx.notify();
                                    });
                                    let _ = weak_out.update(cx, |_v, cx| cx.notify());
                                });

                            for (opt_idx, opt) in col.options.iter().enumerate() {
                                let selected_opt = opt.value == raw_val;
                                let state_opt = state.clone();
                                let weak_opt = view.clone();
                                let opt_val = opt.value.clone();
                                let opt_sel = format!(
                                    "openui-et-opt-{stmt_id}-{row_idx}-{col_idx}-{opt_idx}"
                                );
                                let focus_opt = focus_handle.clone();
                                menu = menu.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "et-opt-{node_key}-{row_idx}-{col_idx}-{opt_idx}"
                                        )))
                                        .debug_selector(move || opt_sel.clone())
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .h(px(30.0))
                                        .px(theme.spacing.m)
                                        .rounded(theme.radius.m)
                                        .cursor_pointer()
                                        .when(selected_opt, |el| el.bg(theme.surface.highlight))
                                        .hover(|style| style.bg(theme.surface.highlight))
                                        .on_click(move |_event, window, cx| {
                                            state_opt.update(cx, |s, cx| {
                                                s.set_cell(
                                                    row_idx,
                                                    col_idx,
                                                    Value::string(opt_val.clone()),
                                                );
                                                s.editing = None;
                                                cx.notify();
                                            });
                                            focus_opt.focus(window);
                                            let _ = weak_opt.update(cx, |_v, cx| cx.notify());
                                        })
                                        .child(
                                            text_preset(div(), &theme.typography.body_sm())
                                                .text_color(theme.text.neutral_primary)
                                                .child(SharedString::from(opt.label.clone())),
                                        )
                                        .when(selected_opt, |el| {
                                            el.child(
                                                text_preset(div(), &theme.typography.body_sm())
                                                    .text_color(theme.text.neutral_primary)
                                                    .child(SharedString::from("\u{2713}")),
                                            )
                                        }),
                                );
                            }

                            let overlay: AnyElement = if let Some(bounds) =
                                state.read(cx).editing_bounds
                            {
                                PopupPositioner::new(bounds)
                                    .preferred(PopupSide::Bottom)
                                    .offset(px(4.0))
                                    .margin(px(8.0))
                                    .occlude()
                                    .child(menu)
                                    .into_any_element()
                            } else {
                                div()
                                    .absolute()
                                    .top(px(38.0))
                                    .left_0()
                                    .child(menu)
                                    .into_any_element()
                            };
                            trigger_inner =
                                trigger_inner.child(deferred(overlay).with_priority(10));
                        }

                        trigger_inner.into_any_element()
                    }
                    EditableCellType::DateSingle => {
                        let raw_val = cell_display_text(&value);
                        let parsed_date = SimpleDate::parse_iso(&raw_val);
                        let display = parsed_date
                            .map(SimpleDate::format_display)
                            .unwrap_or_else(|| {
                                if raw_val.is_empty() {
                                    "Select a date".to_owned()
                                } else {
                                    raw_val.clone()
                                }
                            });
                        let is_placeholder = parsed_date.is_none() && raw_val.is_empty();

                        let mut trigger_inner = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(theme.spacing.xs)
                            .w_full()
                            .min_w(px(0.0))
                            .child(
                                text_preset(div(), &theme.typography.body_sm())
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_color(if is_placeholder {
                                        theme.text.neutral_secondary
                                    } else {
                                        theme.text.neutral_primary
                                    })
                                    .child(SharedString::from(display)),
                            )
                            .child(render_chevron(theme.text.neutral_secondary, is_editing));

                        if interactive && is_editing {
                            let state_out = state.clone();
                            let weak_out = view.clone();
                            let state_prev = state.clone();
                            let weak_prev = view.clone();
                            let state_next = state.clone();
                            let weak_next = view.clone();
                            let state_tm = state.clone();
                            let weak_tm = view.clone();
                            let state_ty = state.clone();
                            let weak_ty = view.clone();
                            let state_sm = state.clone();
                            let weak_sm = view.clone();
                            let state_sy = state.clone();
                            let weak_sy = view.clone();
                            let state_day = state.clone();
                            let weak_day = view.clone();

                            let cal = render_calendar_panel(
                                CalendarPanelSpec {
                                    id_prefix: &format!("et-cal-{node_key}-{row_idx}-{col_idx}"),
                                    debug_prefix: &format!("et-{stmt_id}-{row_idx}-{col_idx}"),
                                    theme: &theme,
                                    cal: &cal_snapshot,
                                    mode: DatePickerMode::Single,
                                    selected_single: parsed_date,
                                    selected_range: &DateRangeValue::default(),
                                },
                                CalendarCallbacks {
                                    on_prev_month: Rc::new(move |cx| {
                                        state_prev.update(cx, |s, cx| {
                                            let (y, m) = step_month(
                                                s.popup_calendar.view_year,
                                                s.popup_calendar.view_month,
                                                -1,
                                            );
                                            s.popup_calendar.view_year = y;
                                            s.popup_calendar.view_month = m;
                                            cx.notify();
                                        });
                                        let _ = weak_prev.update(cx, |_v, cx| cx.notify());
                                    }),
                                    on_next_month: Rc::new(move |cx| {
                                        state_next.update(cx, |s, cx| {
                                            let (y, m) = step_month(
                                                s.popup_calendar.view_year,
                                                s.popup_calendar.view_month,
                                                1,
                                            );
                                            s.popup_calendar.view_year = y;
                                            s.popup_calendar.view_month = m;
                                            cx.notify();
                                        });
                                        let _ = weak_next.update(cx, |_v, cx| cx.notify());
                                    }),
                                    on_toggle_months: Rc::new(move |cx| {
                                        state_tm.update(cx, |s, cx| {
                                            s.popup_calendar.view_mode =
                                                if s.popup_calendar.view_mode
                                                    == CalendarViewMode::Months
                                                {
                                                    CalendarViewMode::Days
                                                } else {
                                                    CalendarViewMode::Months
                                                };
                                            cx.notify();
                                        });
                                        let _ = weak_tm.update(cx, |_v, cx| cx.notify());
                                    }),
                                    on_toggle_years: Rc::new(move |cx| {
                                        state_ty.update(cx, |s, cx| {
                                            s.popup_calendar.view_mode =
                                                if s.popup_calendar.view_mode
                                                    == CalendarViewMode::Years
                                                {
                                                    CalendarViewMode::Days
                                                } else {
                                                    CalendarViewMode::Years
                                                };
                                            cx.notify();
                                        });
                                        let _ = weak_ty.update(cx, |_v, cx| cx.notify());
                                    }),
                                    on_select_month: Rc::new(move |month, cx| {
                                        state_sm.update(cx, |s, cx| {
                                            s.popup_calendar.view_month = month;
                                            s.popup_calendar.view_mode = CalendarViewMode::Days;
                                            cx.notify();
                                        });
                                        let _ = weak_sm.update(cx, |_v, cx| cx.notify());
                                    }),
                                    on_select_year: Rc::new(move |year, cx| {
                                        state_sy.update(cx, |s, cx| {
                                            s.popup_calendar.view_year =
                                                year.clamp(MIN_CALENDAR_YEAR, MAX_CALENDAR_YEAR);
                                            s.popup_calendar.view_mode = CalendarViewMode::Days;
                                            cx.notify();
                                        });
                                        let _ = weak_sy.update(cx, |_v, cx| cx.notify());
                                    }),
                                    on_select_day: {
                                        let focus_day = focus_handle.clone();
                                        Rc::new(move |date, window, cx| {
                                            state_day.update(cx, |s, cx| {
                                                s.set_cell(
                                                    row_idx,
                                                    col_idx,
                                                    Value::string(date.to_iso()),
                                                );
                                                s.editing = None;
                                                cx.notify();
                                            });
                                            focus_day.focus(window);
                                            let _ = weak_day.update(cx, |_v, cx| cx.notify());
                                        })
                                    },
                                },
                            );

                            let popup = div()
                                .id(SharedString::from(format!(
                                    "et-date-menu-{node_key}-{row_idx}-{col_idx}"
                                )))
                                .on_mouse_down_out(move |_event, _window, cx| {
                                    state_out.update(cx, |s, cx| {
                                        s.editing = None;
                                        cx.notify();
                                    });
                                    let _ = weak_out.update(cx, |_v, cx| cx.notify());
                                })
                                .child(cal);

                            let overlay: AnyElement = if let Some(bounds) =
                                state.read(cx).editing_bounds
                            {
                                PopupPositioner::new(bounds)
                                    .preferred(PopupSide::Bottom)
                                    .offset(px(4.0))
                                    .margin(px(8.0))
                                    .occlude()
                                    .child(popup)
                                    .into_any_element()
                            } else {
                                div()
                                    .absolute()
                                    .top(px(38.0))
                                    .left_0()
                                    .child(popup)
                                    .into_any_element()
                            };
                            trigger_inner =
                                trigger_inner.child(deferred(overlay).with_priority(10));
                        }

                        trigger_inner.into_any_element()
                    }
                };

                cell = cell.child(inner);

                if interactive && !is_editing {
                    let state_click = state.clone();
                    let weak_click = view.clone();
                    let focus_click = focus_handle.clone();
                    let kind = col.kind;
                    let theme_click = theme.clone();
                    let parsed_for_cal = SimpleDate::parse_iso(&cell_display_text(&value));
                    cell = cell.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        move |event, window, cx| {
                            if !is_selected && event.click_count < 2 {
                                focus_click.focus(window);
                                state_click.update(cx, |s, cx| {
                                    s.selected = Some((row_idx, col_idx));
                                    s.editing = None;
                                    s.cell_editor = None;
                                    cx.notify();
                                });
                                let _ = weak_click.update(cx, |_v, cx| cx.notify());
                            } else {
                                match kind {
                                    EditableCellType::Text
                                    | EditableCellType::Number
                                    | EditableCellType::Url => {
                                        begin_text_cell_edit(
                                            &state_click,
                                            &weak_click,
                                            target,
                                            &theme_click,
                                            window,
                                            cx,
                                        );
                                    }
                                    EditableCellType::Select | EditableCellType::DateSingle => {
                                        state_click.update(cx, |s, cx| {
                                            s.selected = Some((row_idx, col_idx));
                                            s.editing = Some((row_idx, col_idx));
                                            s.cell_editor = None;
                                            if kind == EditableCellType::DateSingle {
                                                s.popup_calendar.view_mode = CalendarViewMode::Days;
                                                if let Some(d) = parsed_for_cal {
                                                    s.popup_calendar.jump_to(d);
                                                }
                                            }
                                            cx.notify();
                                        });
                                        let _ = weak_click.update(cx, |_v, cx| cx.notify());
                                    }
                                }
                            }
                        },
                    );
                }

                let mut cell_wrapper = div()
                    .relative()
                    .flex()
                    .flex_1()
                    .flex_shrink_0()
                    .min_w(px(col.width))
                    .h(px(48.0));
                if interactive && is_editing {
                    let state_bounds = state.clone();
                    cell_wrapper = cell_wrapper.on_children_prepainted(move |bounds, _window, cx| {
                        let first = bounds.first().copied();
                        state_bounds.update(cx, |s, _cx| {
                            s.editing_bounds = first;
                        });
                    });
                }
                row_cells.push(cell_wrapper.child(cell).into_any_element());
            }

            let hover_bg = theme.surface.highlight_subtle;
            let mut row = div()
                .flex()
                .flex_row()
                .w_full()
                .items_center()
                .border_color(theme.border.default)
                .hover(move |style| style.bg(hover_bg))
                .children(row_cells);
            if row_idx + 1 != rows.len() {
                row = row.border_b_1();
            }
            body_rows.push(row.into_any_element());
        }
    }

    let table_inner = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(min_width)
        .child(header_row)
        .children(body_rows);

    let mut table_wrapper = div()
        .id(SharedString::from(format!("et-root-{node_key}")))
        .debug_selector({
            let id = element
                .statement_id
                .as_deref()
                .map_or_else(|| node_key.clone(), str::to_owned);
            move || format!("openui-editable-table-{id}")
        })
        .w_full()
        .border_1()
        .border_color(theme.border.default)
        .rounded(theme.radius.xl)
        .overflow_hidden()
        .track_focus(&focus_handle)
        .child(
            div()
                .id(SharedString::from(format!("et-scroll-{node_key}")))
                .w_full()
                .overflow_x_scroll()
                .child(table_inner),
        );

    if interactive {
        let state_keys = state.clone();
        let weak_keys = view.clone();
        let cols_keys = columns.clone();
        let theme_keys = theme.clone();
        let focus_keys = focus_handle.clone();
        let focus_border = theme.border.interactive_emphasis;
        let focus_ring = theme.border.interactive;
        table_wrapper = table_wrapper
            .focus(move |style| {
                style
                    .border_color(focus_border)
                    .shadow(focus_ring_shadow(focus_ring))
            })
            .on_key_down(move |event, window, cx| {
                let s_read = state_keys.read(cx);
                let key = event.keystroke.key.as_str();
                if s_read.editing.is_some() {
                    if key == "escape" {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            s.editing = None;
                            s.cell_editor = None;
                            cx.notify();
                        });
                        focus_keys.focus(window);
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    return;
                }
                let Some((r, c)) = s_read.selected else {
                    return;
                };
                match key {
                    "up" => {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            s.move_selection(-1, 0, col_count);
                            cx.notify();
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    "down" => {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            s.move_selection(1, 0, col_count);
                            cx.notify();
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    "left" => {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            s.move_selection(0, -1, col_count);
                            cx.notify();
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    "right" | "tab" => {
                        cx.stop_propagation();
                        let delta = if key == "tab" && event.keystroke.modifiers.shift {
                            -1
                        } else {
                            1
                        };
                        state_keys.update(cx, |s, cx| {
                            s.move_selection(0, delta, col_count);
                            cx.notify();
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    "home" => {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            if let Some((row, _)) = s.selected {
                                s.selected = Some((row, 0));
                                cx.notify();
                            }
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    "end" if col_count > 0 => {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            if let Some((row, _)) = s.selected {
                                s.selected = Some((row, col_count - 1));
                                cx.notify();
                            }
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    "enter" | "space" => {
                        if let Some(col) = cols_keys.get(c) {
                            match col.kind {
                                EditableCellType::Text
                                | EditableCellType::Number
                                | EditableCellType::Url
                                    if key == "enter" =>
                                {
                                    cx.stop_propagation();
                                    begin_text_cell_edit(
                                        &state_keys,
                                        &weak_keys,
                                        CellTarget {
                                            row: r,
                                            col: c,
                                            kind: col.kind,
                                            col_count,
                                        },
                                        &theme_keys,
                                        window,
                                        cx,
                                    );
                                }
                                EditableCellType::Select | EditableCellType::DateSingle => {
                                    cx.stop_propagation();
                                    state_keys.update(cx, |s, cx| {
                                        s.editing = Some((r, c));
                                        if col.kind == EditableCellType::DateSingle {
                                            s.popup_calendar.view_mode = CalendarViewMode::Days;
                                        }
                                        cx.notify();
                                    });
                                    let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                                }
                                _ => {}
                            }
                        }
                    }
                    "escape" => {
                        cx.stop_propagation();
                        state_keys.update(cx, |s, cx| {
                            s.selected = None;
                            cx.notify();
                        });
                        let _ = weak_keys.update(cx, |_v, cx| cx.notify());
                    }
                    _ => {}
                }
            });
    }

    let stmt_id = element
        .statement_id
        .as_deref()
        .unwrap_or(node_key.as_str());
    let container_sel = format!("openui-et-container-{stmt_id}");
    let mut container = div()
        .debug_selector(move || container_sel.clone())
        .flex()
        .flex_col()
        .gap(theme.spacing.s)
        .w_full();
    container = container.child(table_wrapper);

    if changed_count > 0 {
        let state_reset = state.clone();
        let weak_reset = view.clone();
        let state_save = state.clone();
        let weak_save = view.clone();
        let name_save = table_name.clone();
        let form_save = effective_form.clone();

        let reset_sel = format!("openui-et-reset-{stmt_id}");
        let save_sel = format!("openui-et-save-{stmt_id}");

        let reset_btn = div()
            .id(SharedString::from(format!("et-reset-{node_key}")))
            .debug_selector(move || reset_sel.clone())
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .px(px(10.0))
            .py(px(6.25))
            .rounded(px(7.0))
            .border_1()
            .border_color(theme.border.interactive)
            .cursor_pointer()
            .hover(|style| style.bg(theme.surface.highlight))
            .on_click(move |_event, _window, cx| {
                state_reset.update(cx, |s, cx| {
                    s.reset();
                    cx.notify();
                });
                let _ = weak_reset.update(cx, |_v, cx| cx.notify());
            })
            .child(
                text_preset(div(), &theme.typography.label_sm_heavy())
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from("Reset")),
            );

        let save_btn = div()
            .id(SharedString::from(format!("et-save-{node_key}")))
            .debug_selector(move || save_sel.clone())
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .px(px(10.0))
            .py(px(6.25))
            .rounded(px(7.0))
            .border_1()
            .border_color(theme.border.accent)
            .bg(theme.interactive.accent_default)
            .shadow(theme.shadow.m.clone())
            .cursor_pointer()
            .hover(|style| style.bg(theme.interactive.accent_hover))
            .on_click(move |_event, _window, cx| {
                let payload_val = state_save.update(cx, |s, cx| {
                    let val = rows_to_value(s.rows());
                    s.commit_baseline();
                    cx.notify();
                    val
                });
                let _ = weak_save.update(cx, |v, cx| {
                    if !name_save.is_empty() {
                        v.set_field(
                            form_save.as_deref(),
                            &name_save,
                            payload_val,
                            "EditableTable",
                            cx,
                        );
                    }
                    let plan = ActionPlan {
                        steps: vec![ActionStep::ContinueConversation {
                            message: Value::string("Save Changes"),
                            context: None,
                        }],
                    };
                    let ctx = ActionContext {
                        form_name: form_save.clone(),
                        component_type: Some("EditableTable".into()),
                    };
                    v.dispatch_action(&plan, ctx, cx);
                });
            })
            .child(
                text_preset(div(), &theme.typography.label_sm_heavy())
                    .text_color(theme.text.accent_primary)
                    .child(SharedString::from("Save Changes")),
            );

        let changes_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(theme.spacing.s)
            .pl(theme.spacing.m)
            .pr(theme.spacing.s)
            .py(theme.spacing.s)
            .bg(theme.surface.elevated)
            .rounded(theme.radius.xl)
            .border_1()
            .border_color(theme.border.default)
            .shadow(theme.shadow.s.clone())
            .child(
                text_preset(div(), &theme.typography.body_default())
                    .text_color(theme.text.neutral_primary)
                    .child(SharedString::from(format!("{changed_count} changes made"))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(theme.spacing.s)
                    .child(reset_btn)
                    .child(save_btn),
            );

        container = container.child(changes_bar);
    }

    motion::enter(container, scope)
}

// ---------------------------------------------------------------------------
// EntityList
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntityListSize {
    Default,
    Small,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntityListRowType {
    Header,
    Body,
    Footer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EntityListRowData {
    left: String,
    right: String,
    right_number: bool,
}

fn parse_entity_list_row(value: &Value) -> Option<EntityListRowData> {
    let obj = value.as_object()?;
    let left = obj.get("left").and_then(value_text).unwrap_or_default();
    let right = obj.get("right").and_then(value_text).unwrap_or_default();
    let right_number = obj.get("rightVariant").and_then(Value::as_str) == Some("number");
    Some(EntityListRowData {
        left,
        right,
        right_number,
    })
}

fn render_entity_list_row(
    theme: &OpenUiTheme,
    row: &EntityListRowData,
    list_size: EntityListSize,
    row_type: EntityListRowType,
    is_last: bool,
) -> AnyElement {
    let (left_style, left_color, right_style, right_color) = match (list_size, row_type) {
        (EntityListSize::Small, _) => (
            theme.typography.body_sm(),
            theme.text.neutral_primary,
            if row.right_number {
                theme.typography.numbers_sm_heavy()
            } else {
                theme.typography.body_sm_heavy()
            },
            theme.text.neutral_primary,
        ),
        (EntityListSize::Default, EntityListRowType::Header) => (
            theme.typography.body_default(),
            theme.text.neutral_secondary,
            if row.right_number {
                theme.typography.numbers_default_heavy()
            } else {
                theme.typography.body_default_heavy()
            },
            theme.text.neutral_secondary,
        ),
        (EntityListSize::Default, EntityListRowType::Body) => (
            theme.typography.body_default(),
            theme.text.neutral_primary,
            if row.right_number {
                theme.typography.numbers_default_heavy()
            } else {
                theme.typography.body_default_heavy()
            },
            theme.text.neutral_primary,
        ),
        (EntityListSize::Default, EntityListRowType::Footer) => (
            theme.typography.body_default(),
            theme.text.neutral_primary,
            if row.right_number {
                theme.typography.numbers_lg_heavy()
            } else {
                theme.typography.body_lg_heavy()
            },
            theme.text.neutral_primary,
        ),
    };

    let mut container = div()
        .flex()
        .flex_row()
        .justify_between()
        .items_start()
        .gap(theme.spacing.m)
        .w_full()
        .py(theme.spacing.m)
        .border_color(theme.border.default);
    if !is_last {
        container = container.border_b_1();
    }

    container
        .child(
            text_preset(div(), &left_style)
                .flex_1()
                .min_w(px(0.0))
                .text_color(left_color)
                .child(SharedString::from(row.left.clone())),
        )
        .child(
            text_preset(div(), &right_style)
                .flex_1()
                .min_w(px(0.0))
                .text_right()
                .text_color(right_color)
                .child(SharedString::from(row.right.clone())),
        )
        .into_any_element()
}

fn render_entity_list(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let list_size = if text_value(&element.props, "size").as_deref() == Some("small") {
        EntityListSize::Small
    } else {
        EntityListSize::Default
    };
    let show_header_footer = list_size == EntityListSize::Default;

    let mut entries: Vec<(EntityListRowType, EntityListRowData)> = Vec::new();
    if show_header_footer
        && let Some(header) = element.props.get("header").and_then(parse_entity_list_row)
    {
        entries.push((EntityListRowType::Header, header));
    }
    if let Some(rows) = props::array(&element.props, "rows") {
        for row_val in rows {
            if let Some(row) = parse_entity_list_row(row_val) {
                entries.push((EntityListRowType::Body, row));
            }
        }
    }
    if show_header_footer
        && let Some(footer) = element.props.get("footer").and_then(parse_entity_list_row)
    {
        entries.push((EntityListRowType::Footer, footer));
    }

    let total = entries.len();
    let rendered_rows: Vec<AnyElement> = entries
        .iter()
        .enumerate()
        .map(|(index, (row_type, row))| {
            render_entity_list_row(&theme, row, list_size, *row_type, index + 1 == total)
        })
        .collect();

    let node_key = scope.node_key();
    motion::enter(
        div()
            .debug_selector({
                let id = element
                    .statement_id
                    .as_deref()
                    .map_or_else(|| node_key, str::to_owned);
                move || format!("openui-entity-list-{id}")
            })
            .flex()
            .flex_col()
            .w_full()
            .children(rendered_rows),
        scope,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_open_url_rejects_malformed_http_prefixes() {
        assert_eq!(safe_open_url("https://"), None);
        assert_eq!(safe_open_url("http://"), None);
        assert_eq!(safe_open_url("https://bad url.com"), None);
        assert_eq!(safe_open_url("https://localhost"), None);
        assert_eq!(
            safe_open_url("  https://example.com/docs  ").as_deref(),
            Some("https://example.com/docs")
        );
        assert_eq!(
            safe_open_url("example.com/path").as_deref(),
            Some("https://example.com/path")
        );
    }
}
