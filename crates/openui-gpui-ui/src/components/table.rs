//! Data display: the column-oriented `Table` and its `Col` data model.
//!
//! OpenUI tables are declared column-first:
//! `Table([Col("Name", data.names), Col("Score", data.scores)])`. Every column
//! carries its own header and cell array; the renderer joins them by row index.

use std::cmp::Ordering;

use gpui::prelude::*;
use gpui::{AnyElement, App, FocusHandle, InteractiveElement, SharedString, Window, div, px};
use openui_gpui::core::js;
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};
use openui_gpui::{ElementNode, OrderedJson, OrderedObject, Value};

use crate::components::forms::focus_ring_shadow;
use crate::props;
use crate::theme::ActiveTheme;

/// One resolved table column: a header label and its cell values.
///
/// Values are evaluated [`Value`]s, so an element cell keeps its identity and
/// renders through the library like any other child.
#[derive(Clone, Debug)]
pub struct TableColumn {
    /// The header label.
    pub label: SharedString,
    /// Cell values, top to bottom.
    pub cells: Vec<Value>,
    /// Optional display type hint (`"string"`, `"number"`, or `"action"`).
    pub kind: Option<String>,
}

impl TableColumn {
    /// Builds a column.
    pub fn new(label: impl Into<SharedString>, cells: Vec<Value>) -> Self {
        Self {
            label: label.into(),
            cells,
            kind: None,
        }
    }

    /// Builds a column with an optional `type` hint (`"string"`, `"number"`, or
    /// `"action"`).
    pub fn with_kind(
        label: impl Into<SharedString>,
        cells: Vec<Value>,
        kind: Option<String>,
    ) -> Self {
        Self {
            label: label.into(),
            cells,
            kind,
        }
    }
}

/// The retained click-to-sort state for one table node.
#[derive(Clone, Debug, Default)]
pub struct SortState {
    /// The sorted column index and ascending flag.
    pub sort: Option<(usize, bool)>,
    focus_handles: Vec<FocusHandle>,
}

impl SortState {
    /// Sorts by `column`, toggling direction when it is already active.
    pub fn toggle(&mut self, column: usize) {
        self.sort = match self.sort {
            Some((active, ascending)) if active == column => Some((column, !ascending)),
            _ => Some((column, true)),
        };
    }
}

/// Resolves the evaluated `columns` prop into table columns.
///
/// Accepts `Col` elements (the wire shape), plain `{ label, data }` objects,
/// and a convenience `(columns: string[], rows: any[][])` shape. Malformed
/// entries are skipped rather than rejected.
pub fn table_columns(element: &ElementNode) -> Vec<TableColumn> {
    let mut columns = Vec::new();

    if let Some(values) = props::array(&element.props, "columns") {
        for value in values {
            match value {
                Value::Element(child) if child.type_name.as_ref() == "Col" => {
                    let label = props::text(&child.props, "label").unwrap_or_default();
                    let cells = props::array(&child.props, "data")
                        .map(<[Value]>::to_vec)
                        .unwrap_or_default();
                    let kind = props::text(&child.props, "type");
                    columns.push(TableColumn::with_kind(label, cells, kind));
                }
                Value::Object(object) => {
                    let label = object
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let cells = object
                        .get("data")
                        .and_then(Value::as_array)
                        .map(<[Value]>::to_vec)
                        .unwrap_or_default();
                    let kind = object
                        .get("type")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    columns.push(TableColumn::with_kind(label, cells, kind));
                }
                other => {
                    let label = column_label(other).unwrap_or_default();
                    columns.push(TableColumn::new(label, Vec::new()));
                }
            }
        }
    }

    let rows = props::array(&element.props, "rows").unwrap_or(&[]);
    let has_data = columns.iter().any(|column| !column.cells.is_empty());
    if !has_data && !rows.is_empty() {
        fill_from_rows(&mut columns, rows);
    }

    columns
}

/// Displays one scalar cell value, or `None` for components and nullish values.
pub fn cell_text(value: &Value) -> Option<String> {
    match value {
        Value::Undefined | Value::Null => None,
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(js::number_to_string(*number)),
        Value::String(text) => Some(text.to_string()),
        Value::Object(_) | Value::Array(_) => Some(value.to_json().to_json_string()),
        Value::Element(_) | Value::Plan(_) | Value::Binding(_) | Value::Expression(_) => None,
    }
}

/// Whether a column is numeric enough to right-align (all non-null cells are
/// numbers, and at least one is present).
pub fn column_is_numeric(column: &TableColumn) -> bool {
    match column.kind.as_deref() {
        Some("number") => return true,
        Some("string" | "action") => return false,
        _ => {}
    }
    let mut any = false;
    for cell in &column.cells {
        match cell {
            Value::Number(_) => any = true,
            Value::Null | Value::Undefined => {}
            _ => return false,
        }
    }
    any
}

/// Parses a formatted numeric string such as `"$2.10M"`, `"44%"`, or `"-1,250.5"`.
pub fn parse_formatted_number(raw: &str) -> Option<f64> {
    let mut text = raw.trim();
    if text.is_empty() {
        return None;
    }
    let mut sign = 1.0_f64;
    if let Some(rest) = text.strip_prefix('-') {
        sign = -1.0;
        text = rest.trim_start();
    } else if let Some(rest) = text.strip_prefix('+') {
        text = rest.trim_start();
    }
    if let Some(rest) = text.strip_prefix(['$', '\u{20ac}', '\u{00a3}', '\u{00a5}']) {
        text = rest.trim_start();
        if let Some(after) = text.strip_prefix('-') {
            sign = -sign;
            text = after.trim_start();
        }
    }
    let mut multiplier = 1.0_f64;
    if let Some(rest) = text.strip_suffix('%') {
        text = rest.trim_end();
    } else if let Some(last) = text.chars().last() {
        let suffix_mult = match last {
            'k' | 'K' => Some(1_000.0),
            'm' | 'M' => Some(1_000_000.0),
            'b' | 'B' => Some(1_000_000_000.0),
            't' | 'T' => Some(1_000_000_000_000.0),
            _ => None,
        };
        if let Some(mult) = suffix_mult {
            multiplier = mult;
            text = text[..text.len() - last.len_utf8()].trim_end();
        }
    }
    if text.is_empty() {
        return None;
    }
    let cleaned: String = text.chars().filter(|c| *c != ',').collect();
    let parsed = cleaned.parse::<f64>().ok()?;
    let value = sign * parsed * multiplier;
    value.is_finite().then_some(value)
}

/// The row order for a table, honoring an optional `(column, ascending)` sort.
///
/// Null and undefined cells always sort last; numbers compare numerically,
/// strings case-insensitively, and mixed columns fall back to a stable kind
/// order. Rows beyond a column's length are treated as null.
pub fn sort_row_order(columns: &[TableColumn], sort: Option<(usize, bool)>) -> Vec<usize> {
    let rows = columns
        .iter()
        .map(|column| column.cells.len())
        .max()
        .unwrap_or(0);
    let mut order: Vec<usize> = (0..rows).collect();
    let Some((column, ascending)) = sort else {
        return order;
    };
    let Some(column) = columns.get(column) else {
        return order;
    };

    let keys: Vec<SortKey> = (0..rows)
        .map(|row| column.cells.get(row).map(sort_key).unwrap_or(SortKey::None))
        .collect();
    order.sort_by(|left, right| compare_sort_keys(&keys[*left], &keys[*right], ascending));
    order
}

#[derive(Clone, Debug)]
enum SortKey {
    Number(f64),
    Bool(bool),
    Text(String),
    None,
}

fn sort_key(value: &Value) -> SortKey {
    match value {
        Value::Number(number) if number.is_finite() => SortKey::Number(*number),
        Value::Bool(flag) => SortKey::Bool(*flag),
        Value::String(text) => {
            if let Some(number) = parse_formatted_number(text) {
                SortKey::Number(number)
            } else {
                SortKey::Text(text.to_lowercase())
            }
        }
        Value::Element(element) => SortKey::Text(element.type_name.to_lowercase()),
        Value::Object(_) | Value::Array(_) => SortKey::Text(
            value
                .to_json()
                .to_json_string()
                .trim_matches('"')
                .to_lowercase(),
        ),
        _ => SortKey::None,
    }
}

fn compare_sort_keys(left: &SortKey, right: &SortKey, ascending: bool) -> Ordering {
    match (left, right) {
        (SortKey::None, SortKey::None) => Ordering::Equal,
        (SortKey::None, _) => Ordering::Greater,
        (_, SortKey::None) => Ordering::Less,
        (SortKey::Number(a), SortKey::Number(b)) => {
            let ordering = a.partial_cmp(b).unwrap_or(Ordering::Equal);
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        }
        (SortKey::Bool(a), SortKey::Bool(b)) => {
            let ordering = a.cmp(b);
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        }
        (SortKey::Text(a), SortKey::Text(b)) => {
            let ordering = a.cmp(b);
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        }
        // Mixed kinds keep a stable grouping rather than interleaving.
        (a, b) => sort_rank(a).cmp(&sort_rank(b)),
    }
}

fn sort_rank(key: &SortKey) -> u8 {
    match key {
        SortKey::Number(_) => 0,
        SortKey::Bool(_) => 1,
        SortKey::Text(_) => 2,
        SortKey::None => 3,
    }
}

fn column_label(value: &Value) -> Option<String> {
    cell_text(value).or_else(|| match value {
        Value::Element(element) => props::text(&element.props, "label"),
        _ => None,
    })
}

fn fill_from_rows(columns: &mut [TableColumn], rows: &[Value]) {
    if columns.is_empty() {
        return;
    }
    for (row_index, row) in rows.iter().enumerate() {
        match row {
            Value::Array(cells) => {
                for (column_index, column) in columns.iter_mut().enumerate() {
                    while column.cells.len() < row_index {
                        column.cells.push(Value::Null);
                    }
                    column
                        .cells
                        .push(cells.get(column_index).cloned().unwrap_or(Value::Null));
                }
            }
            Value::Object(object) => {
                for column in columns.iter_mut() {
                    while column.cells.len() < row_index {
                        column.cells.push(Value::Null);
                    }
                    let cell = object
                        .get(column.label.as_ref())
                        .cloned()
                        .unwrap_or(Value::Null);
                    column.cells.push(cell);
                }
            }
            other => {
                for (column_index, column) in columns.iter_mut().enumerate() {
                    while column.cells.len() < row_index {
                        column.cells.push(Value::Null);
                    }
                    column.cells.push(if column_index == 0 {
                        other.clone()
                    } else {
                        Value::Null
                    });
                }
            }
        }
    }
}

/// Registers `Table` and `Col`.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(table_spec(), |element, scope, window, cx| {
            render_table(element, scope, window, cx)
        })
        .component_spec(col_spec(), |_element, _scope, _window, _cx| {
            // `Col` is a data model: its parent reads the props directly.
            div().into_any_element()
        })
}

fn table_spec() -> ComponentSpec {
    let mut columns = TypedProp::new("columns", array_of(ref_schema("Col")), "Col[]");
    columns.description =
        Some("Columns in display order; each `Col` carries its own data".to_owned());
    let mut rows = optional(TypedProp::new("rows", typed_schema("array"), "any[]"));
    rows.description = Some("Optional row-major fallback when columns carry no data".to_owned());
    let mut striped = optional(TypedProp::new(
        "striped",
        typed_schema("boolean"),
        "boolean",
    ));
    striped.description = Some("Zebra-stripe body rows (default true)".to_owned());
    let mut hover = optional(TypedProp::new("hover", typed_schema("boolean"), "boolean"));
    hover.description = Some("Highlight the row under the pointer (default true)".to_owned());
    let mut sortable = optional(TypedProp::new(
        "sortable",
        typed_schema("boolean"),
        "boolean",
    ));
    sortable.description = Some("Click headers to sort locally (default true)".to_owned());
    ComponentSpec::new(
        "Table",
        Some(
            "Data table — column-oriented. Each `Col` holds its own data array; \
             numbers right-align and headers sort locally."
                .to_owned(),
        ),
        vec![columns, rows, striped, hover, sortable],
    )
}

fn col_spec() -> ComponentSpec {
    let mut label = TypedProp::new("label", typed_schema("string"), "string");
    label.description = Some("Column header".to_owned());
    let mut data = TypedProp::new("data", typed_schema("array"), "any[]");
    data.description = Some("Cell values, one per row; components render inline".to_owned());
    let mut kind = optional(TypedProp::new(
        "type",
        enum_schema(&["string", "number", "action"]),
        enum_signature(&["string", "number", "action"]),
    ));
    kind.description = Some("Optional display type hint for the column".to_owned());
    ComponentSpec::new(
        "Col",
        Some("One table column: a header and its cell values".to_owned()),
        vec![label, data, kind],
    )
}

fn enum_schema(values: &[&str]) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(2);
    object.insert("type", OrderedJson::String("string".to_owned()));
    object.insert(
        "enum",
        OrderedJson::Array(
            values
                .iter()
                .map(|value| OrderedJson::String((*value).to_owned()))
                .collect(),
        ),
    );
    OrderedJson::Object(object)
}

fn enum_signature(values: &[&str]) -> String {
    values
        .iter()
        .map(|value| format!("\"{value}\""))
        .collect::<Vec<_>>()
        .join(" | ")
}

fn optional(mut prop: TypedProp) -> TypedProp {
    prop.required = false;
    prop
}

fn ref_schema(name: &str) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(1);
    object.insert("$ref", OrderedJson::String(format!("#/$defs/{name}")));
    OrderedJson::Object(object)
}

fn array_of(items: OrderedJson) -> OrderedJson {
    let mut object = OrderedObject::with_capacity(2);
    object.insert("type", OrderedJson::String("array".to_owned()));
    object.insert("items", items);
    OrderedJson::Object(object)
}

fn render_table(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let columns = table_columns(element);
    let interactive = !scope.streaming();
    let striped = props::boolean(&element.props, "striped").unwrap_or(true);
    let hover_rows = props::boolean(&element.props, "hover").unwrap_or(true);
    let sortable = interactive && props::boolean(&element.props, "sortable").unwrap_or(true);

    let sort_state = scope.widget(cx, |_| SortState::default());
    let column_count = columns.len();
    if sortable && column_count >= 1 {
        sort_state.update(cx, |state, cx| {
            while state.focus_handles.len() < column_count {
                state.focus_handles.push(cx.focus_handle());
            }
        });
    }
    let sort = if interactive {
        sort_state.read(cx).sort
    } else {
        None
    };
    let header_focus_handles: Vec<FocusHandle> = if sortable && column_count >= 1 {
        sort_state
            .read(cx)
            .focus_handles
            .iter()
            .take(column_count)
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let weak_view = scope.weak_view();
    let order = sort_row_order(&columns, sort);
    let numeric: Vec<bool> = columns.iter().map(column_is_numeric).collect();
    let min_width = px((column_count.max(1) as f32) * 124.0);
    let node_key = scope.node_key();

    let border = theme.border.default;
    let header_bg = theme.surface.highlight_subtle;
    let zebra = theme.surface.highlight_subtle;
    let hover_bg = theme.surface.highlight;
    let primary = theme.text.neutral_primary;
    let secondary = theme.text.neutral_secondary;
    let radius = theme.radius.two_xl;
    let cell_width = px(124.0);
    let font = theme.typography.font_body.clone();
    let font_size = theme.typography.size_sm;
    let line_height = theme.typography.line_height_body;
    let weight = theme.typography.regular_weight();
    let heavy = theme.typography.heavy_weight();
    let cell_padding_x = theme.spacing.m;
    let cell_padding_y = theme.spacing.s;

    let mut header_cells: Vec<AnyElement> = Vec::with_capacity(column_count);
    for (index, column) in columns.iter().enumerate() {
        let right = numeric.get(index).copied().unwrap_or(false);
        let active = sort.is_some_and(|(active, _)| active == index);
        let indicator = match sort {
            Some((active, ascending)) if active == index => {
                if ascending {
                    " \u{2191}"
                } else {
                    " \u{2193}"
                }
            }
            _ => "",
        };
        let label = format!("{}{}", column.label, indicator);

        let mut header = div()
            .id(SharedString::from(format!(
                "openui-table-head-{node_key}-{index}"
            )))
            .flex()
            .items_center()
            .flex_1()
            .flex_shrink_0()
            .min_w(cell_width)
            .h(px(38.0))
            .px(cell_padding_x)
            .py(cell_padding_y)
            .border_color(border)
            .text_size(font_size)
            .font_family(font.clone())
            .font_weight(if active { heavy } else { weight })
            .line_height(gpui::relative(line_height))
            .text_color(if active { primary } else { secondary })
            .whitespace_nowrap()
            .truncate();
        if right {
            header = header.justify_end().text_right();
        }
        header = header.child(label);
        if sortable && column_count >= 1 {
            let entity_click = sort_state.clone();
            let view_click = weak_view.clone();
            let entity_keys = sort_state.clone();
            let view_keys = weak_view.clone();
            let header_hover_bg = theme.surface.highlight;
            let focus_ring = theme.border.interactive;
            let col_focus = header_focus_handles[index].clone();
            let col_focus_click = col_focus.clone();
            header = header
                .cursor_pointer()
                .track_focus(&col_focus)
                .hover(move |style| style.bg(header_hover_bg).text_color(primary))
                .focus(move |style| style.bg(header_hover_bg).shadow(focus_ring_shadow(focus_ring)))
                .on_click(move |_event, window, cx| {
                    col_focus_click.focus(window);
                    entity_click.update(cx, |state, _cx| state.toggle(index));
                    let _ = view_click.update(cx, |_view, cx| cx.notify());
                })
                .on_key_down(move |event, _window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        entity_keys.update(cx, |state, _cx| state.toggle(index));
                        let _ = view_keys.update(cx, |_view, cx| cx.notify());
                    }
                });
        }
        header_cells.push(header.into_any_element());
    }

    let header = div()
        .flex()
        .w_full()
        .bg(header_bg)
        .border_b_1()
        .border_color(border)
        .children(header_cells);

    let mut body_rows: Vec<AnyElement> = Vec::with_capacity(order.len());
    if column_count == 0 || order.is_empty() {
        let message = if scope.streaming() {
            "Loading\u{2026}"
        } else {
            "No data"
        };
        body_rows.push(
            div()
                .px(cell_padding_x)
                .py(theme.spacing.l)
                .text_size(font_size)
                .font_family(font.clone())
                .line_height(gpui::relative(line_height))
                .text_color(secondary)
                .child(message)
                .into_any_element(),
        );
    } else {
        for (position, row_index) in order.iter().enumerate() {
            let mut cells: Vec<AnyElement> = Vec::with_capacity(column_count);
            for (column_index, column) in columns.iter().enumerate() {
                let right = numeric.get(column_index).copied().unwrap_or(false);
                let mut cell = div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .flex_shrink_0()
                    .min_w(cell_width)
                    .px(cell_padding_x)
                    .py(px(11.0))
                    .text_size(font_size)
                    .font_family(font.clone())
                    .font_weight(weight)
                    .line_height(gpui::relative(line_height))
                    .text_color(primary)
                    .whitespace_nowrap()
                    .truncate();
                if right {
                    cell = cell.justify_end().text_right();
                }

                match column.cells.get(*row_index) {
                    Some(Value::Element(child)) => {
                        let prop_path = format!("columns.{column_index}.data");
                        cell = cell.child(scope.render_element(
                            &prop_path,
                            Some(*row_index),
                            child,
                            window,
                            cx,
                        ));
                    }
                    value => {
                        let text = value.and_then(cell_text).unwrap_or_default();
                        cell = cell.child(text);
                    }
                }
                cells.push(cell.into_any_element());
            }

            let mut row = div()
                .flex()
                .w_full()
                .items_center()
                .border_color(border)
                .children(cells);
            if position + 1 != order.len() {
                row = row.border_b_1();
            }
            if striped && position % 2 == 1 {
                row = row.bg(zebra);
            }
            if hover_rows {
                row = row.hover(move |style| style.bg(hover_bg));
            }
            body_rows.push(row.into_any_element());
        }
    }

    let body = div().flex().flex_col().w_full().children(body_rows);
    let inner = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(min_width)
        .child(header)
        .child(body);

    motion::enter(
        div()
            .w_full()
            .border_1()
            .border_color(border)
            .rounded(radius)
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("openui-table-{node_key}")))
                    .w_full()
                    .overflow_x_scroll()
                    .child(inner),
            ),
        scope,
    )
}
