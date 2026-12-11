//! Icon and inline card-building primitives (`Icon`, `IconButton`, `InlineHeader`,
//! `BoldText`, `IconText`, `ImageText`, `ImageTextLarge`).

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, FocusHandle, Hsla, MouseButton, ObjectFit, PathBuilder, Pixels, Point,
    SharedString, StatefulInteractiveElement, Window, canvas, div, img, point, px,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::ordered::OrderedJson;
use openui_gpui::typed::{ComponentSpec, TypedProp, ref_schema, typed_schema};
use openui_gpui::{ActionContext, ActionPlan, ActionStep, ElementNode, RenderScope, Value};

use crate::components::layout::{
    any_schema, enum_schema, enum_signature, optional, prop, text_preset, text_value, value_text,
};
use crate::icons_catalog;
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme};

// ---------------------------------------------------------------------------
// Public catalog & SVG parsing helpers (used by tests and sibling modules)
// ---------------------------------------------------------------------------

/// Returns the number of embedded Lucide icons in the static catalog.
pub fn lucide_icon_count() -> usize {
    icons_catalog::LUCIDE_ICONS.len()
}

/// Returns all `(kebab-name, svg-inner-markup)` entries in the static catalog.
pub fn catalog_entries() -> &'static [(&'static str, &'static str)] {
    icons_catalog::LUCIDE_ICONS
}

/// Normalizes PascalCase/camelCase/snake_case input into ordered kebab-case candidates.
pub fn to_kebab_icon_candidates(name: &str) -> Vec<String> {
    icons_catalog::to_kebab_icon_candidates(name)
}

/// Resolves an icon name (with optional category fallback) to `(resolved_name, svg_inner_markup)`.
pub fn lookup_icon_svg(name: &str, category: Option<&str>) -> (&'static str, &'static str) {
    icons_catalog::lookup_icon_svg(name, category)
}

/// Returns the fallback icon name for an optional category.
pub fn get_fallback_icon_name(category: Option<&str>) -> &'static str {
    icons_catalog::get_fallback_icon_name(category)
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

fn defaulted(mut prop: TypedProp, value: &str) -> TypedProp {
    prop.default = Some(OrderedJson::String(value.to_owned()));
    prop
}

fn defaulted_bool(mut prop: TypedProp, value: bool) -> TypedProp {
    prop.default = Some(OrderedJson::Bool(value));
    prop
}

/// Registers icon and inline text/media components.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(
            ComponentSpec::new(
                "Icon",
                Some(
                    "A lucide icon by kebab-case name (e.g. 'circle-check'). Optional category picks a topical fallback when the name doesn't resolve."
                        .to_owned(),
                ),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    optional(prop("category", typed_schema("string"), "string")),
                ],
            ),
            render_icon_component,
        )
        .component_spec(
            ComponentSpec::new(
                "IconButton",
                Some(
                    "Icon-only button. name is the accessible label and the action label; icon is an Icon; action fires on click."
                        .to_owned(),
                ),
                vec![
                    prop("name", typed_schema("string"), "string"),
                    prop("icon", ref_schema("Icon"), "Icon"),
                    optional(prop("action", any_schema(), "action")),
                    optional(prop(
                        "variant",
                        enum_schema(&["primary", "secondary", "tertiary"]),
                        &enum_signature(&["primary", "secondary", "tertiary"]),
                    )),
                    optional(prop(
                        "size",
                        enum_schema(&["extra-small", "small", "medium", "large"]),
                        &enum_signature(&["extra-small", "small", "medium", "large"]),
                    )),
                    optional(prop(
                        "shape",
                        enum_schema(&["square", "circle"]),
                        &enum_signature(&["square", "circle"]),
                    )),
                ],
            ),
            render_icon_button,
        )
        .component_spec(
            ComponentSpec::new(
                "InlineHeader",
                Some(
                    "Compact section heading with an optional one-line description, for use inside cards."
                        .to_owned(),
                ),
                vec![
                    prop("heading", typed_schema("string"), "string"),
                    optional(prop("description", typed_schema("string"), "string")),
                ],
            ),
            render_inline_header,
        )
        .component_spec(
            ComponentSpec::new(
                "BoldText",
                Some(
                    "Emphasized (bold) text line with optional subtext. variant 'number' uses tabular number styling; subtextVariant 'metric' colors a leading +/- subtext green/red."
                        .to_owned(),
                ),
                vec![
                    defaulted(
                        prop(
                            "variant",
                            enum_schema(&["text", "number"]),
                            &enum_signature(&["text", "number"]),
                        ),
                        "text",
                    ),
                    prop("value", typed_schema("string"), "string"),
                    optional(prop("subtext", typed_schema("string"), "string")),
                    defaulted(
                        prop(
                            "subtextVariant",
                            enum_schema(&["text", "number", "metric"]),
                            &enum_signature(&["text", "number", "metric"]),
                        ),
                        "text",
                    ),
                    defaulted(
                        prop(
                            "size",
                            enum_schema(&["xs", "sm", "md", "lg"]),
                            &enum_signature(&["xs", "sm", "md", "lg"]),
                        ),
                        "sm",
                    ),
                ],
            ),
            render_bold_text,
        )
        .component_spec(
            ComponentSpec::new(
                "IconText",
                Some(
                    "An icon badge with a title and optional subtitle, laid out horizontally or vertically. iconVariant sets the badge color."
                        .to_owned(),
                ),
                vec![
                    prop("icon", ref_schema("Icon"), "Icon"),
                    defaulted(
                        prop(
                            "iconVariant",
                            enum_schema(&[
                                "neutral",
                                "info",
                                "success",
                                "warning",
                                "danger",
                                "inverted",
                                "filled",
                                "soft",
                            ]),
                            &enum_signature(&[
                                "neutral",
                                "info",
                                "success",
                                "warning",
                                "danger",
                                "inverted",
                                "filled",
                                "soft",
                            ]),
                        ),
                        "neutral",
                    ),
                    defaulted(
                        prop(
                            "iconSize",
                            enum_schema(&["xs", "s", "m", "l", "xl", "sm", "md", "lg"]),
                            &enum_signature(&["xs", "s", "m", "l", "xl", "sm", "md", "lg"]),
                        ),
                        "m",
                    ),
                    prop("title", typed_schema("string"), "string"),
                    optional(prop("subtitle", typed_schema("string"), "string")),
                    defaulted_bool(prop("bold", typed_schema("boolean"), "boolean"), false),
                    defaulted(
                        prop(
                            "layout",
                            enum_schema(&["horizontal", "vertical"]),
                            &enum_signature(&["horizontal", "vertical"]),
                        ),
                        "horizontal",
                    ),
                ],
            ),
            render_icon_text,
        )
        .component_spec(
            ComponentSpec::new(
                "ImageText",
                Some(
                    "A small square image (thumbnail/avatar) with a title and optional subtitle. src must be a real image URL."
                        .to_owned(),
                ),
                vec![
                    prop("src", typed_schema("string"), "string"),
                    defaulted(prop("alt", typed_schema("string"), "string"), ""),
                    prop("title", typed_schema("string"), "string"),
                    optional(prop("subtitle", typed_schema("string"), "string")),
                    defaulted_bool(prop("bold", typed_schema("boolean"), "boolean"), false),
                    defaulted(
                        prop(
                            "layout",
                            enum_schema(&["horizontal", "vertical"]),
                            &enum_signature(&["horizontal", "vertical"]),
                        ),
                        "horizontal",
                    ),
                    optional(prop("imageSize", typed_schema("number"), "number")),
                ],
            ),
            render_image_text,
        )
        .component_spec(
            ComponentSpec::new(
                "ImageTextLarge",
                Some(
                    "A full-width banner image above a bold title and optional subtitle. src must be a real image URL."
                        .to_owned(),
                ),
                vec![
                    prop("src", typed_schema("string"), "string"),
                    defaulted(prop("alt", typed_schema("string"), "string"), ""),
                    prop("title", typed_schema("string"), "string"),
                    optional(prop("subtitle", typed_schema("string"), "string")),
                    defaulted_bool(prop("bold", typed_schema("boolean"), "boolean"), false),
                ],
            ),
            render_image_text_large,
        )
}

// ---------------------------------------------------------------------------
// SVG path & geometry parser (24x24 viewBox)
// ---------------------------------------------------------------------------

/// A single SVG `<path d="...">` command.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgPathCommand {
    MoveTo {
        abs: bool,
        x: f32,
        y: f32,
    },
    LineTo {
        abs: bool,
        x: f32,
        y: f32,
    },
    HorizontalLineTo {
        abs: bool,
        v: f32,
    },
    VerticalLineTo {
        abs: bool,
        v: f32,
    },
    CurveTo {
        abs: bool,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x: f32,
        y: f32,
    },
    SmoothCurveTo {
        abs: bool,
        x2: f32,
        y2: f32,
        x: f32,
        y: f32,
    },
    QuadTo {
        abs: bool,
        x1: f32,
        y1: f32,
        x: f32,
        y: f32,
    },
    SmoothQuadTo {
        abs: bool,
        x: f32,
        y: f32,
    },
    ArcTo {
        abs: bool,
        rx: f32,
        ry: f32,
        x_rot: f32,
        large_arc: bool,
        sweep: bool,
        x: f32,
        y: f32,
    },
    Close,
}

/// A parsed SVG inner primitive in a 24x24 viewBox.
#[derive(Clone, Debug, PartialEq)]
pub enum SvgShape {
    Path {
        commands: Vec<SvgPathCommand>,
        opacity: f32,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        filled: bool,
        opacity: f32,
    },
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        rx: f32,
        ry: f32,
        opacity: f32,
    },
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        opacity: f32,
    },
    Polyline {
        points: Vec<(f32, f32)>,
        closed: bool,
        opacity: f32,
    },
    Ellipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        opacity: f32,
    },
}

struct PathScanner<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathScanner<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_separators(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn has_number(&mut self) -> bool {
        self.skip_separators();
        match self.peek() {
            Some(b) => b.is_ascii_digit() || b == b'+' || b == b'-' || b == b'.',
            None => false,
        }
    }

    fn next_number(&mut self) -> Option<f32> {
        self.skip_separators();
        let start = self.pos;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    saw_digit = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let exp_start = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while let Some(b) = self.peek() {
                if b.is_ascii_digit() {
                    exp_digits = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if !exp_digits {
                self.pos = exp_start;
            }
        }
        let slice = std::str::from_utf8(self.bytes.get(start..self.pos)?).ok()?;
        let value = slice.parse::<f32>().ok()?;
        value.is_finite().then_some(value)
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_separators();
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                Some(false)
            }
            Some(b'1') => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

/// Parses an SVG `d` attribute into [`SvgPathCommand`] items without panicking.
pub fn parse_svg_path(d: &str) -> Vec<SvgPathCommand> {
    let mut scanner = PathScanner::new(d);
    let mut commands = Vec::new();
    let mut current_cmd: Option<u8> = None;

    loop {
        scanner.skip_separators();
        let Some(byte) = scanner.peek() else {
            break;
        };
        let cmd = if byte.is_ascii_alphabetic() {
            scanner.pos += 1;
            current_cmd = Some(byte);
            byte
        } else if let Some(prev) = current_cmd {
            match prev {
                b'M' => b'L',
                b'm' => b'l',
                other => other,
            }
        } else {
            scanner.pos += 1;
            continue;
        };

        let abs = cmd.is_ascii_uppercase();
        match cmd {
            b'Z' | b'z' => {
                commands.push(SvgPathCommand::Close);
                current_cmd = None;
            }
            b'M' | b'm' => {
                if let (Some(x), Some(y)) = (scanner.next_number(), scanner.next_number()) {
                    commands.push(SvgPathCommand::MoveTo { abs, x, y });
                    while scanner.has_number() {
                        if let (Some(lx), Some(ly)) = (scanner.next_number(), scanner.next_number())
                        {
                            commands.push(SvgPathCommand::LineTo { abs, x: lx, y: ly });
                        } else {
                            break;
                        }
                    }
                }
            }
            b'L' | b'l' => {
                while scanner.has_number() {
                    if let (Some(x), Some(y)) = (scanner.next_number(), scanner.next_number()) {
                        commands.push(SvgPathCommand::LineTo { abs, x, y });
                    } else {
                        break;
                    }
                }
            }
            b'H' | b'h' => {
                while scanner.has_number() {
                    if let Some(v) = scanner.next_number() {
                        commands.push(SvgPathCommand::HorizontalLineTo { abs, v });
                    } else {
                        break;
                    }
                }
            }
            b'V' | b'v' => {
                while scanner.has_number() {
                    if let Some(v) = scanner.next_number() {
                        commands.push(SvgPathCommand::VerticalLineTo { abs, v });
                    } else {
                        break;
                    }
                }
            }
            b'C' | b'c' => {
                while scanner.has_number() {
                    if let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                    ) {
                        commands.push(SvgPathCommand::CurveTo {
                            abs,
                            x1,
                            y1,
                            x2,
                            y2,
                            x,
                            y,
                        });
                    } else {
                        break;
                    }
                }
            }
            b'S' | b's' => {
                while scanner.has_number() {
                    if let (Some(x2), Some(y2), Some(x), Some(y)) = (
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                    ) {
                        commands.push(SvgPathCommand::SmoothCurveTo { abs, x2, y2, x, y });
                    } else {
                        break;
                    }
                }
            }
            b'Q' | b'q' => {
                while scanner.has_number() {
                    if let (Some(x1), Some(y1), Some(x), Some(y)) = (
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                    ) {
                        commands.push(SvgPathCommand::QuadTo { abs, x1, y1, x, y });
                    } else {
                        break;
                    }
                }
            }
            b'T' | b't' => {
                while scanner.has_number() {
                    if let (Some(x), Some(y)) = (scanner.next_number(), scanner.next_number()) {
                        commands.push(SvgPathCommand::SmoothQuadTo { abs, x, y });
                    } else {
                        break;
                    }
                }
            }
            b'A' | b'a' => {
                while scanner.has_number() {
                    if let (
                        Some(rx),
                        Some(ry),
                        Some(x_rot),
                        Some(large_arc),
                        Some(sweep),
                        Some(x),
                        Some(y),
                    ) = (
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_number(),
                        scanner.next_flag(),
                        scanner.next_flag(),
                        scanner.next_number(),
                        scanner.next_number(),
                    ) {
                        commands.push(SvgPathCommand::ArcTo {
                            abs,
                            rx,
                            ry,
                            x_rot,
                            large_arc,
                            sweep,
                            x,
                            y,
                        });
                    } else {
                        break;
                    }
                }
            }
            _ => {
                current_cmd = None;
            }
        }
    }

    commands
}

fn parse_points_list(input: &str) -> Vec<(f32, f32)> {
    let mut scanner = PathScanner::new(input);
    let mut points = Vec::new();
    while scanner.has_number() {
        if let (Some(x), Some(y)) = (scanner.next_number(), scanner.next_number()) {
            points.push((x, y));
        } else {
            break;
        }
    }
    points
}

fn parse_tag_attrs(attr_str: &str) -> Vec<(&str, &str)> {
    let bytes = attr_str.as_bytes();
    let mut attrs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i <= key_start {
            break;
        }
        let key = &attr_str[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some(&quote) = bytes.get(i) else {
            break;
        };
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let val = &attr_str[val_start..i];
        if i < bytes.len() {
            i += 1;
        }
        attrs.push((key, val));
    }
    attrs
}

fn attr_f32(attrs: &[(&str, &str)], name: &str) -> Option<f32> {
    attrs
        .iter()
        .find(|(k, _)| *k == name)
        .and_then(|(_, v)| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
}

fn attr_str<'a>(attrs: &[(&'a str, &'a str)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

/// Parses Lucide SVG inner markup (`<path>`, `<circle>`, `<rect>`, `<line>`, `<polyline>`, `<polygon>`, `<ellipse>`).
pub fn parse_svg_shapes(svg_inner: &str) -> Vec<SvgShape> {
    let mut shapes = Vec::new();
    let mut rest = svg_inner;

    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if rest.starts_with('/') || rest.starts_with('!') || rest.starts_with('?') {
            if let Some(gt) = rest.find('>') {
                rest = &rest[gt + 1..];
            } else {
                break;
            }
            continue;
        }
        let Some(gt) = rest.find('>') else {
            break;
        };
        let tag_body = rest[..gt].trim();
        rest = &rest[gt + 1..];

        let tag_body = tag_body.strip_suffix('/').unwrap_or(tag_body).trim();
        let split_idx = tag_body
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(tag_body.len());
        let tag_name = &tag_body[..split_idx];
        let attrs = parse_tag_attrs(&tag_body[split_idx..]);
        let opacity = attr_f32(&attrs, "opacity")
            .map(|o| o.clamp(0.0, 1.0))
            .unwrap_or(1.0);

        match tag_name {
            "path" => {
                if let Some(d) = attr_str(&attrs, "d") {
                    let commands = parse_svg_path(d);
                    if !commands.is_empty() {
                        shapes.push(SvgShape::Path { commands, opacity });
                    }
                }
            }
            "circle" => {
                let cx = attr_f32(&attrs, "cx").unwrap_or(0.0);
                let cy = attr_f32(&attrs, "cy").unwrap_or(0.0);
                let r = attr_f32(&attrs, "r").unwrap_or(0.0);
                if r > 0.0 {
                    let filled = attr_str(&attrs, "fill")
                        .is_some_and(|f| !f.trim().eq_ignore_ascii_case("none"));
                    shapes.push(SvgShape::Circle {
                        cx,
                        cy,
                        r,
                        filled,
                        opacity,
                    });
                }
            }
            "rect" => {
                let x = attr_f32(&attrs, "x").unwrap_or(0.0);
                let y = attr_f32(&attrs, "y").unwrap_or(0.0);
                let width = attr_f32(&attrs, "width").unwrap_or(0.0);
                let height = attr_f32(&attrs, "height").unwrap_or(0.0);
                let rx_opt = attr_f32(&attrs, "rx");
                let ry_opt = attr_f32(&attrs, "ry");
                let (mut rx, mut ry) = match (rx_opt, ry_opt) {
                    (Some(rx), Some(ry)) => (rx, ry),
                    (Some(rx), None) => (rx, rx),
                    (None, Some(ry)) => (ry, ry),
                    (None, None) => (0.0, 0.0),
                };
                if width > 0.0 && height > 0.0 {
                    rx = rx.max(0.0).min(width * 0.5);
                    ry = ry.max(0.0).min(height * 0.5);
                    shapes.push(SvgShape::Rect {
                        x,
                        y,
                        width,
                        height,
                        rx,
                        ry,
                        opacity,
                    });
                }
            }
            "line" => {
                let x1 = attr_f32(&attrs, "x1").unwrap_or(0.0);
                let y1 = attr_f32(&attrs, "y1").unwrap_or(0.0);
                let x2 = attr_f32(&attrs, "x2").unwrap_or(0.0);
                let y2 = attr_f32(&attrs, "y2").unwrap_or(0.0);
                shapes.push(SvgShape::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    opacity,
                });
            }
            "polyline" => {
                if let Some(pts_str) = attr_str(&attrs, "points") {
                    let points = parse_points_list(pts_str);
                    if points.len() >= 2 {
                        shapes.push(SvgShape::Polyline {
                            points,
                            closed: false,
                            opacity,
                        });
                    }
                }
            }
            "polygon" => {
                if let Some(pts_str) = attr_str(&attrs, "points") {
                    let points = parse_points_list(pts_str);
                    if points.len() >= 2 {
                        shapes.push(SvgShape::Polyline {
                            points,
                            closed: true,
                            opacity,
                        });
                    }
                }
            }
            "ellipse" => {
                let cx = attr_f32(&attrs, "cx").unwrap_or(0.0);
                let cy = attr_f32(&attrs, "cy").unwrap_or(0.0);
                let rx = attr_f32(&attrs, "rx").unwrap_or(0.0);
                let ry = attr_f32(&attrs, "ry").unwrap_or(0.0);
                if rx > 0.0 && ry > 0.0 {
                    shapes.push(SvgShape::Ellipse {
                        cx,
                        cy,
                        rx,
                        ry,
                        opacity,
                    });
                }
            }
            _ => {}
        }
    }

    shapes
}

// ---------------------------------------------------------------------------
// GPUI Canvas Icon Renderer
// ---------------------------------------------------------------------------

struct CanvasTransform {
    origin_x: f32,
    origin_y: f32,
    scale: f32,
}

impl CanvasTransform {
    fn from_bounds(bounds: Bounds<Pixels>) -> Option<Self> {
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let side = w.min(h);
        if !side.is_finite() || side <= 0.0 {
            return None;
        }
        Some(Self {
            origin_x: f32::from(bounds.origin.x) + (w - side) * 0.5,
            origin_y: f32::from(bounds.origin.y) + (h - side) * 0.5,
            scale: side / 24.0,
        })
    }

    fn pt(&self, x: f32, y: f32) -> Point<Pixels> {
        point(
            px(self.origin_x + x * self.scale),
            px(self.origin_y + y * self.scale),
        )
    }
}

fn emit_ellipse_to_builder(
    builder: &mut PathBuilder,
    tf: &CanvasTransform,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
) {
    let radii = point(px(rx * tf.scale), px(ry * tf.scale));
    let right = tf.pt(cx + rx, cy);
    let left = tf.pt(cx - rx, cy);
    builder.move_to(right);
    builder.arc_to(radii, px(0.0), false, true, left);
    builder.arc_to(radii, px(0.0), false, true, right);
    builder.close();
}

fn emit_path_commands_to_builder(
    builder: &mut PathBuilder,
    tf: &CanvasTransform,
    commands: &[SvgPathCommand],
) -> bool {
    let mut cur = (0.0_f32, 0.0_f32);
    let mut subpath_start = (0.0_f32, 0.0_f32);
    let mut has_moved = false;
    let mut has_segment = false;
    let mut last_cubic_ctrl: Option<(f32, f32)> = None;
    let mut last_quad_ctrl: Option<(f32, f32)> = None;

    for cmd in commands {
        match *cmd {
            SvgPathCommand::MoveTo { abs, x, y } => {
                cur = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                subpath_start = cur;
                builder.move_to(tf.pt(cur.0, cur.1));
                has_moved = true;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            SvgPathCommand::LineTo { abs, x, y } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                cur = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                builder.line_to(tf.pt(cur.0, cur.1));
                has_segment = true;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            SvgPathCommand::HorizontalLineTo { abs, v } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                cur.0 = if abs { v } else { cur.0 + v };
                builder.line_to(tf.pt(cur.0, cur.1));
                has_segment = true;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            SvgPathCommand::VerticalLineTo { abs, v } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                cur.1 = if abs { v } else { cur.1 + v };
                builder.line_to(tf.pt(cur.0, cur.1));
                has_segment = true;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            SvgPathCommand::CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                let c1 = if abs {
                    (x1, y1)
                } else {
                    (cur.0 + x1, cur.1 + y1)
                };
                let c2 = if abs {
                    (x2, y2)
                } else {
                    (cur.0 + x2, cur.1 + y2)
                };
                let end = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                builder.cubic_bezier_to(tf.pt(end.0, end.1), tf.pt(c1.0, c1.1), tf.pt(c2.0, c2.1));
                cur = end;
                has_segment = true;
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
            }
            SvgPathCommand::SmoothCurveTo { abs, x2, y2, x, y } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                let c1 = match last_cubic_ctrl {
                    Some((lx, ly)) => (2.0 * cur.0 - lx, 2.0 * cur.1 - ly),
                    None => cur,
                };
                let c2 = if abs {
                    (x2, y2)
                } else {
                    (cur.0 + x2, cur.1 + y2)
                };
                let end = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                builder.cubic_bezier_to(tf.pt(end.0, end.1), tf.pt(c1.0, c1.1), tf.pt(c2.0, c2.1));
                cur = end;
                has_segment = true;
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
            }
            SvgPathCommand::QuadTo { abs, x1, y1, x, y } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                let c1 = if abs {
                    (x1, y1)
                } else {
                    (cur.0 + x1, cur.1 + y1)
                };
                let end = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                builder.curve_to(tf.pt(end.0, end.1), tf.pt(c1.0, c1.1));
                cur = end;
                has_segment = true;
                last_quad_ctrl = Some(c1);
                last_cubic_ctrl = None;
            }
            SvgPathCommand::SmoothQuadTo { abs, x, y } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                let c1 = match last_quad_ctrl {
                    Some((lx, ly)) => (2.0 * cur.0 - lx, 2.0 * cur.1 - ly),
                    None => cur,
                };
                let end = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                builder.curve_to(tf.pt(end.0, end.1), tf.pt(c1.0, c1.1));
                cur = end;
                has_segment = true;
                last_quad_ctrl = Some(c1);
                last_cubic_ctrl = None;
            }
            SvgPathCommand::ArcTo {
                abs,
                rx,
                ry,
                x_rot,
                large_arc,
                sweep,
                x,
                y,
            } => {
                if !has_moved {
                    builder.move_to(tf.pt(cur.0, cur.1));
                    has_moved = true;
                }
                let end = if abs { (x, y) } else { (cur.0 + x, cur.1 + y) };
                if (end.0 - cur.0).abs() > 1e-5 || (end.1 - cur.1).abs() > 1e-5 {
                    let arx = rx.abs();
                    let ary = ry.abs();
                    if arx < 1e-5 || ary < 1e-5 {
                        builder.line_to(tf.pt(end.0, end.1));
                    } else {
                        builder.arc_to(
                            point(px(arx * tf.scale), px(ary * tf.scale)),
                            px(x_rot),
                            large_arc,
                            sweep,
                            tf.pt(end.0, end.1),
                        );
                    }
                    has_segment = true;
                }
                cur = end;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            SvgPathCommand::Close => {
                if has_moved {
                    builder.close();
                    cur = subpath_start;
                }
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
        }
    }
    has_segment
}

fn paint_svg_shape(
    shape: &SvgShape,
    tf: &CanvasTransform,
    stroke_width: Pixels,
    base_color: Hsla,
    window: &mut Window,
) {
    let opacity = match shape {
        SvgShape::Path { opacity, .. }
        | SvgShape::Circle { opacity, .. }
        | SvgShape::Rect { opacity, .. }
        | SvgShape::Line { opacity, .. }
        | SvgShape::Polyline { opacity, .. }
        | SvgShape::Ellipse { opacity, .. } => *opacity,
    };
    let color = if (opacity - 1.0).abs() > f32::EPSILON {
        base_color.opacity(opacity)
    } else {
        base_color
    };

    if let SvgShape::Circle {
        cx,
        cy,
        r,
        filled: true,
        ..
    } = shape
    {
        let mut fill = PathBuilder::fill();
        emit_ellipse_to_builder(&mut fill, tf, *cx, *cy, *r, *r);
        if let Ok(path) = fill.build() {
            window.paint_path(path, color);
        }
    }

    let mut stroke = PathBuilder::stroke(stroke_width);
    let has_geometry = match shape {
        SvgShape::Path { commands, .. } => emit_path_commands_to_builder(&mut stroke, tf, commands),
        SvgShape::Circle { cx, cy, r, .. } => {
            emit_ellipse_to_builder(&mut stroke, tf, *cx, *cy, *r, *r);
            true
        }
        SvgShape::Ellipse { cx, cy, rx, ry, .. } => {
            emit_ellipse_to_builder(&mut stroke, tf, *cx, *cy, *rx, *ry);
            true
        }
        SvgShape::Line { x1, y1, x2, y2, .. } => {
            stroke.move_to(tf.pt(*x1, *y1));
            stroke.line_to(tf.pt(*x2, *y2));
            true
        }
        SvgShape::Polyline { points, closed, .. } => {
            if let Some((first, rest)) = points.split_first() {
                stroke.move_to(tf.pt(first.0, first.1));
                for &(x, y) in rest {
                    stroke.line_to(tf.pt(x, y));
                }
                if *closed {
                    stroke.close();
                }
                true
            } else {
                false
            }
        }
        SvgShape::Rect {
            x,
            y,
            width,
            height,
            rx,
            ry,
            ..
        } => {
            let (x, y, w, h, rx, ry) = (*x, *y, *width, *height, *rx, *ry);
            if rx > 1e-5 && ry > 1e-5 {
                let radii = point(px(rx * tf.scale), px(ry * tf.scale));
                stroke.move_to(tf.pt(x + rx, y));
                stroke.line_to(tf.pt(x + w - rx, y));
                stroke.arc_to(radii, px(0.0), false, true, tf.pt(x + w, y + ry));
                stroke.line_to(tf.pt(x + w, y + h - ry));
                stroke.arc_to(radii, px(0.0), false, true, tf.pt(x + w - rx, y + h));
                stroke.line_to(tf.pt(x + rx, y + h));
                stroke.arc_to(radii, px(0.0), false, true, tf.pt(x, y + h - ry));
                stroke.line_to(tf.pt(x, y + ry));
                stroke.arc_to(radii, px(0.0), false, true, tf.pt(x + rx, y));
                stroke.close();
            } else {
                stroke.move_to(tf.pt(x, y));
                stroke.line_to(tf.pt(x + w, y));
                stroke.line_to(tf.pt(x + w, y + h));
                stroke.line_to(tf.pt(x, y + h));
                stroke.close();
            }
            true
        }
    };

    if has_geometry && let Ok(path) = stroke.build() {
        window.paint_path(path, color);
    }
}

/// Renders a Lucide icon by name and optional category at `size` in `color`.
pub(crate) fn render_lucide_icon(
    name: &str,
    category: Option<&str>,
    size: Pixels,
    color: Hsla,
) -> AnyElement {
    let (_resolved, svg_inner) = icons_catalog::lookup_icon_svg(name, category);
    let shapes = Arc::new(parse_svg_shapes(svg_inner));

    div()
        .flex_none()
        .size(size)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| {
                    let Some(tf) = CanvasTransform::from_bounds(bounds) else {
                        return;
                    };
                    let stroke_width = px((2.0 * tf.scale).max(0.9));
                    for shape in shapes.iter() {
                        paint_svg_shape(shape, &tf, stroke_width, color, window);
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Extracts an icon spec from a `Value` (`Element("Icon")`, object, or string) and renders it.
pub(crate) fn render_icon_value(value: &Value, size: Pixels, color: Hsla) -> Option<AnyElement> {
    match value {
        Value::Element(el) if el.type_name.as_ref() == "Icon" => {
            let name = text_value(&el.props, "name")?;
            if name.trim().is_empty() {
                return None;
            }
            let category = text_value(&el.props, "category");
            Some(render_lucide_icon(&name, category.as_deref(), size, color))
        }
        Value::Object(map) => {
            let props_map = map.get("props").and_then(Value::as_object).unwrap_or(map);
            let name = props_map
                .get("name")
                .and_then(value_text)
                .filter(|n| !n.trim().is_empty())?;
            let category = props_map.get("category").and_then(value_text);
            Some(render_lucide_icon(&name, category.as_deref(), size, color))
        }
        Value::String(name) if !name.trim().is_empty() => {
            Some(render_lucide_icon(name, None, size, color))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Component renderers
// ---------------------------------------------------------------------------

fn render_icon_component(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let name = text_value(&element.props, "name").unwrap_or_default();
    if name.trim().is_empty() {
        return div().into_any_element();
    }
    let category = text_value(&element.props, "category");
    let theme = cx.openui_theme();
    let icon = render_lucide_icon(
        &name,
        category.as_deref(),
        px(14.0),
        theme.text.neutral_primary,
    );
    motion::enter_any(icon, scope)
}

struct IconButtonFeedback {
    presses: u64,
    focus_handle: FocusHandle,
}

fn continue_plan(message: String) -> ActionPlan {
    ActionPlan {
        steps: vec![ActionStep::ContinueConversation {
            message: Value::string(message),
            context: None,
        }],
    }
}

fn resolve_icon_button_plan(plan: Option<Arc<ActionPlan>>, name: &str) -> Arc<ActionPlan> {
    match plan {
        Some(plan) if !plan.steps.is_empty() => {
            let needs_label = plan.steps.iter().any(|step| {
                matches!(
                    step,
                    ActionStep::ContinueConversation { message, context: None }
                        if message.as_str().is_none_or(|t| t.trim().is_empty())
                )
            });
            if needs_label && !name.trim().is_empty() {
                let steps = plan
                    .steps
                    .iter()
                    .map(|step| match step {
                        ActionStep::ContinueConversation {
                            message,
                            context: None,
                        } if message.as_str().is_none_or(|t| t.trim().is_empty()) => {
                            ActionStep::ContinueConversation {
                                message: Value::string(name.to_owned()),
                                context: None,
                            }
                        }
                        other => other.clone(),
                    })
                    .collect();
                Arc::new(ActionPlan { steps })
            } else {
                plan
            }
        }
        _ => Arc::new(continue_plan(name.to_owned())),
    }
}

fn render_icon_button(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let name = text_value(&element.props, "name").unwrap_or_default();
    let variant = text_value(&element.props, "variant").unwrap_or_else(|| "secondary".to_owned());
    let size_name = text_value(&element.props, "size").unwrap_or_else(|| "medium".to_owned());
    let shape = text_value(&element.props, "shape").unwrap_or_else(|| "square".to_owned());
    let action = props::plan(&element.props, "action").cloned();
    let disabled = scope.streaming() || props::boolean(&element.props, "disabled") == Some(true);

    let (box_px, icon_px, square_radius) = match size_name.as_str() {
        "3-extra-small" => (px(20.0), px(10.0), theme.radius.s),
        "2-extra-small" => (px(24.0), px(12.0), px(5.0)),
        "extra-small" => (px(28.0), px(14.0), theme.radius.s),
        "small" => (px(32.0), px(16.0), px(7.0)),
        "large" => (px(40.0), px(16.0), theme.radius.l),
        _ => (px(36.0), px(16.0), theme.radius.m),
    };
    let radius = if shape == "circle" {
        theme.radius.full
    } else {
        square_radius
    };

    let (bg, icon_color, border, shadow) = match variant.as_str() {
        "primary" => (
            if disabled {
                theme.interactive.accent_disabled
            } else {
                theme.interactive.accent_default
            },
            theme.text.accent_primary,
            theme.border.accent,
            if disabled {
                theme.shadow.none.clone()
            } else {
                theme.shadow.m.clone()
            },
        ),
        "tertiary" => (
            theme.surface.foreground.opacity(0.0),
            if disabled {
                theme.text.neutral_tertiary
            } else {
                theme.text.neutral_primary
            },
            if disabled {
                theme.border.default
            } else {
                theme.surface.foreground.opacity(0.0)
            },
            theme.shadow.none.clone(),
        ),
        _ => (
            theme.surface.foreground.opacity(0.0),
            if disabled {
                theme.text.neutral_tertiary
            } else {
                theme.text.neutral_primary
            },
            theme.border.interactive,
            theme.shadow.none.clone(),
        ),
    };

    let feedback = scope.widget::<IconButtonFeedback>(cx, |cx| IconButtonFeedback {
        presses: 0,
        focus_handle: cx.focus_handle(),
    });
    let (focus_handle, _) = {
        let state = feedback.read(cx);
        (state.focus_handle.clone(), state.presses)
    };
    let is_focused = focus_handle.is_focused(window);
    let focus_border = if is_focused && !disabled {
        if variant == "primary" {
            theme.text.accent_primary.opacity(0.6)
        } else {
            theme.border.info_emphasis
        }
    } else {
        border
    };

    let icon_el = element
        .props
        .get("icon")
        .and_then(|val| render_icon_value(val, icon_px, icon_color))
        .unwrap_or_else(|| render_lucide_icon("", None, icon_px, icon_color));

    let node_key = scope.node_key();
    let mut button = div()
        .id(SharedString::from(format!("icon-button-{node_key}")))
        .debug_selector({
            let label = name.clone();
            move || format!("openui-icon-button-{label}")
        })
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(box_px)
        .rounded(radius)
        .border_1()
        .border_color(focus_border)
        .bg(bg)
        .shadow(shadow)
        .child(icon_el);

    if is_focused && !disabled {
        let ring_color = if variant == "primary" {
            theme.border.accent_emphasis
        } else {
            theme.border.info_emphasis.opacity(0.45)
        };
        button = button.child(
            div()
                .absolute()
                .top(px(-3.0))
                .left(px(-3.0))
                .right(px(-3.0))
                .bottom(px(-3.0))
                .rounded(radius + px(2.0))
                .border_2()
                .border_color(ring_color),
        );
    }

    // Keep current focus in the dispatch tree when activation disables this
    // button, while skipping disabled buttons during normal Tab traversal.
    if !disabled || is_focused {
        button = button.track_focus(&focus_handle.clone().tab_index(0).tab_stop(!disabled));
    }

    if disabled {
        button =
            button
                .opacity(0.5)
                .cursor_default()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                });
    } else {
        let is_primary = variant == "primary";
        let hover_bg = if is_primary {
            theme.interactive.accent_hover
        } else {
            theme.surface.highlight
        };
        let pressed_bg = if is_primary {
            theme.interactive.accent_pressed
        } else {
            theme.surface.highlight
        };
        let active_border = if variant == "tertiary" {
            theme.border.interactive
        } else {
            border
        };
        let context = ActionContext {
            form_name: scope.form_name(),
            component_type: Some("IconButton".into()),
        };
        let view = scope.weak_view();

        let feedback_click = feedback.clone();
        let action_click = action.clone();
        let name_click = name.clone();
        let context_click = context.clone();
        let view_click = view.clone();
        let focus_click = focus_handle.clone();

        let feedback_key = feedback;
        let action_key = action;
        let name_key = name;
        let context_key = context;
        let view_key = view;

        button = button
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg).border_color(active_border))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_click.focus(window);
                cx.stop_propagation();
            })
            .on_click(move |_event, _window, cx| {
                feedback_click.update(cx, |fb, cx| {
                    fb.presses = fb.presses.wrapping_add(1);
                    cx.notify();
                });
                let plan = resolve_icon_button_plan(action_click.clone(), &name_click);
                let ctx = context_click.clone();
                let _ = view_click.update(cx, |view, cx| view.dispatch_action(&plan, ctx, cx));
            })
            .on_key_down(move |event, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.alt
                {
                    cx.stop_propagation();
                    feedback_key.update(cx, |fb, cx| {
                        fb.presses = fb.presses.wrapping_add(1);
                        cx.notify();
                    });
                    let plan = resolve_icon_button_plan(action_key.clone(), &name_key);
                    let ctx = context_key.clone();
                    let _ = view_key.update(cx, |view, cx| view.dispatch_action(&plan, ctx, cx));
                }
            });
    }

    motion::enter_any(button.into_any_element(), scope)
}

fn render_inline_header(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme();
    let heading = text_value(&element.props, "heading").filter(|h| !h.is_empty());
    let description = text_value(&element.props, "description").filter(|d| !d.is_empty());

    if heading.is_none() && description.is_none() {
        return div().into_any_element();
    }

    let mut column = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(theme.spacing.three_xs)
        .min_w(px(0.0))
        .w_full();

    if let Some(heading) = heading {
        column = column.child(
            text_preset(div(), &theme.typography.body_default_heavy())
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(heading)),
        );
    }

    if let Some(description) = description {
        column = column.child(
            text_preset(div(), &theme.typography.body_default())
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(description)),
        );
    }

    motion::enter(column, scope)
}

fn bold_text_primary_style(
    theme: &OpenUiTheme,
    is_number: bool,
    size: &str,
    has_subtext: bool,
) -> gpui::TextStyle {
    let typo = &theme.typography;
    if has_subtext {
        match (is_number, size) {
            (true, "xs") => typo.numbers_xs_heavy(),
            (true, "sm" | "md") => typo.numbers_default_heavy(),
            (true, "lg") => typo.numbers_lg_heavy(),
            (true, _) => typo.numbers_default_heavy(),
            (false, "xs") => typo.body_xs_heavy(),
            (false, "sm" | "md") => typo.body_default_heavy(),
            (false, "lg") => typo.body_lg_heavy(),
            (false, _) => typo.body_default_heavy(),
        }
    } else if is_number {
        match size {
            "xs" => typo.numbers_xs_heavy(),
            "sm" | "md" => typo.numbers_default_heavy(),
            "lg" => typo.numbers_lg_heavy(),
            _ => typo.numbers_default_heavy(),
        }
    } else {
        match size {
            "xs" => typo.body_xs_heavy(),
            "sm" | "md" => typo.body_default_heavy(),
            "lg" => typo.body_lg_heavy(),
            _ => typo.body_default_heavy(),
        }
    }
}

fn bold_text_secondary_style(theme: &OpenUiTheme, is_number: bool, size: &str) -> gpui::TextStyle {
    let typo = &theme.typography;
    match (is_number, size) {
        (true, "xs" | "sm") => typo.numbers_sm(),
        (true, _) => typo.numbers_default(),
        (false, "xs" | "sm") => typo.body_sm(),
        (false, _) => typo.body_default(),
    }
}

fn metric_subtext_color(theme: &OpenUiTheme, subtext_variant: &str, subtext: &str) -> Hsla {
    if subtext_variant == "metric" {
        if subtext.starts_with('+') {
            return theme.text.success_primary;
        }
        if subtext.starts_with('-') {
            return theme.text.danger_primary;
        }
    }
    theme.text.neutral_secondary
}

fn render_bold_text(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme();
    let variant = text_value(&element.props, "variant").unwrap_or_else(|| "text".to_owned());
    let value = text_value(&element.props, "value").unwrap_or_default();
    let subtext = text_value(&element.props, "subtext").filter(|s| !s.is_empty());
    let subtext_variant =
        text_value(&element.props, "subtextVariant").unwrap_or_else(|| "text".to_owned());
    let size = text_value(&element.props, "size").unwrap_or_else(|| "sm".to_owned());

    let is_number = variant == "number";
    let primary_style = bold_text_primary_style(theme, is_number, &size, subtext.is_some());

    let mut column = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(0.0))
        .min_w(px(0.0))
        .w_full();
    column = column.child(
        text_preset(div(), &primary_style)
            .w_full()
            .min_w(px(0.0))
            .text_color(theme.text.neutral_primary)
            .child(SharedString::from(value)),
    );

    if let Some(subtext) = subtext {
        let secondary_style = bold_text_secondary_style(theme, is_number, &size);
        let secondary_color = metric_subtext_color(theme, &subtext_variant, &subtext);
        column = column.child(
            text_preset(div(), &secondary_style)
                .w_full()
                .min_w(px(0.0))
                .text_color(secondary_color)
                .child(SharedString::from(subtext)),
        );
    }

    motion::enter(column, scope)
}

fn icon_tag_colors(theme: &OpenUiTheme, variant: &str) -> (Hsla, Hsla) {
    match variant {
        "info" => (theme.surface.info_background, theme.text.info_primary),
        "success" => (theme.surface.success_background, theme.text.success_primary),
        "warning" => (theme.surface.alert_background, theme.text.alert_primary),
        "danger" => (theme.surface.danger_background, theme.text.danger_primary),
        "inverted" => (theme.surface.inverted_background, theme.surface.background),
        _ => (theme.surface.highlight, theme.text.neutral_primary),
    }
}

fn icon_tag_geometry(theme: &OpenUiTheme, size: &str) -> (Pixels, Pixels, Pixels) {
    match size {
        "xs" => (px(20.0), px(12.0), theme.radius.xs),
        "s" | "sm" => (px(24.0), px(14.0), theme.radius.s),
        "l" | "lg" => (px(36.0), px(16.0), theme.radius.m),
        "xl" => (px(40.0), px(16.0), theme.radius.m),
        _ => (px(32.0), px(14.0), theme.radius.s),
    }
}

fn render_icon_text(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme();
    let icon_variant =
        text_value(&element.props, "iconVariant").unwrap_or_else(|| "neutral".to_owned());
    let icon_size = text_value(&element.props, "iconSize").unwrap_or_else(|| "m".to_owned());
    let title = text_value(&element.props, "title").unwrap_or_default();
    let subtitle = text_value(&element.props, "subtitle").filter(|s| !s.is_empty());
    let bold = props::boolean(&element.props, "bold").unwrap_or(false);
    let layout = text_value(&element.props, "layout").unwrap_or_else(|| "horizontal".to_owned());
    let horizontal = layout != "vertical";

    let (badge_bg, badge_fg) = icon_tag_colors(theme, &icon_variant);
    let (badge_box, icon_px, badge_radius) = icon_tag_geometry(theme, &icon_size);

    let icon_el = element
        .props
        .get("icon")
        .and_then(|val| render_icon_value(val, icon_px, badge_fg));

    let mut badge = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(badge_box)
        .rounded(badge_radius)
        .bg(badge_bg);
    if horizontal {
        badge = badge.mt(theme.spacing.three_xs);
    }
    if let Some(icon_el) = icon_el {
        badge = badge.child(icon_el);
    }

    let title_style = if horizontal {
        theme.typography.body_sm_heavy()
    } else if bold {
        theme.typography.body_default_heavy()
    } else {
        theme.typography.body_default()
    };

    let mut content = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(0.0))
        .child(
            text_preset(div(), &title_style)
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(title)),
        );
    if let Some(subtitle) = subtitle {
        content = content.child(
            text_preset(div(), &theme.typography.body_sm())
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(subtitle)),
        );
    }

    let container = if horizontal {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(theme.spacing.m)
            .min_w(px(0.0))
            .w_full()
    } else {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme.spacing.m)
            .min_w(px(0.0))
            .w_full()
    };

    motion::enter(container.child(badge).child(content), scope)
}

fn render_thumbnail_box(
    src: String,
    alt_text: String,
    width: Option<Pixels>,
    height: Pixels,
    node_key: String,
    theme: &OpenUiTheme,
    reduced_motion: bool,
) -> AnyElement {
    let mut box_div = div()
        .relative()
        .flex_none()
        .h(height)
        .rounded(theme.radius.m)
        .overflow_hidden()
        .bg(theme.surface.sunk)
        .flex()
        .items_center()
        .justify_center();
    box_div = match width {
        Some(w) => box_div.w(w),
        None => box_div.w_full(),
    };

    let secondary = theme.text.neutral_secondary;
    let label = SharedString::from(alt_text);
    let loading_label = label.clone();
    let fallback_label = label.clone();

    if src.trim().is_empty() {
        return box_div
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .px(theme.spacing.xs)
                    .text_size(theme.typography.size_xs)
                    .text_color(secondary)
                    .child(fallback_label),
            )
            .into_any_element();
    }

    let elevated = theme.surface.elevated;
    let size_xs = theme.typography.size_xs;
    let pad_xs = theme.spacing.xs;
    let primary = theme.text.neutral_primary;
    let loading_id = SharedString::from(format!("{node_key}-loading"));
    box_div
        .child(
            img(crate::components::media::image_source_from_str(&src))
                .id(SharedString::from(node_key))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_loading(move || {
                    crate::components::media::image_loading_box(
                        loading_id.clone(),
                        loading_label.clone(),
                        elevated,
                        primary,
                        secondary,
                        size_xs,
                        reduced_motion,
                    )
                })
                .with_fallback(move || {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px(pad_xs)
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(size_xs)
                                .text_color(secondary)
                                .child(fallback_label.clone()),
                        )
                        .into_any_element()
                }),
        )
        .into_any_element()
}

fn render_image_text(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let src = text_value(&element.props, "src").unwrap_or_default();
    let title = text_value(&element.props, "title").unwrap_or_default();
    let alt = text_value(&element.props, "alt")
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| title.clone());
    let subtitle = text_value(&element.props, "subtitle").filter(|s| !s.is_empty());
    let bold = props::boolean(&element.props, "bold").unwrap_or(false);
    let layout = text_value(&element.props, "layout").unwrap_or_else(|| "horizontal".to_owned());
    let horizontal = layout != "vertical";

    let image_size = props::number(&element.props, "imageSize")
        .filter(|n| n.is_finite())
        .map(|n| (n as f32).clamp(4.0, 1024.0))
        .unwrap_or(40.0);

    let thumb = render_thumbnail_box(
        src,
        alt,
        Some(px(image_size)),
        px(image_size),
        format!("image-text-{}", scope.node_key()),
        &theme,
        scope.motion_reduced(),
    );

    let title_style = if horizontal {
        theme.typography.body_sm_heavy()
    } else if bold {
        theme.typography.body_default_heavy()
    } else {
        theme.typography.body_default()
    };

    let mut content = div().flex().flex_col().flex_1().min_w(px(0.0)).gap(px(0.0));
    if horizontal {
        content = content.pt(theme.spacing.three_xs);
    }
    content = content.child(
        text_preset(div(), &title_style)
            .w_full()
            .min_w(px(0.0))
            .text_color(theme.text.neutral_primary)
            .child(SharedString::from(title)),
    );
    if let Some(subtitle) = subtitle {
        content = content.child(
            text_preset(div(), &theme.typography.body_sm())
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(subtitle)),
        );
    }

    let container = if horizontal {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(theme.spacing.m)
            .min_w(px(0.0))
            .w_full()
    } else {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(theme.spacing.m)
            .min_w(px(0.0))
            .w_full()
    };

    motion::enter(container.child(thumb).child(content), scope)
}

fn render_image_text_large(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let src = text_value(&element.props, "src").unwrap_or_default();
    let title = text_value(&element.props, "title").unwrap_or_default();
    let alt = text_value(&element.props, "alt")
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| title.clone());
    let subtitle = text_value(&element.props, "subtitle").filter(|s| !s.is_empty());

    let banner = render_thumbnail_box(
        src,
        alt,
        None,
        px(180.0),
        format!("image-text-large-{}", scope.node_key()),
        &theme,
        scope.motion_reduced(),
    );

    let mut content = div()
        .flex()
        .flex_col()
        .items_start()
        .w_full()
        .min_w(px(0.0))
        .gap(px(0.0))
        .child(
            text_preset(div(), &theme.typography.body_default_heavy())
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(title)),
        );
    if let Some(subtitle) = subtitle {
        content = content.child(
            text_preset(div(), &theme.typography.body_sm())
                .w_full()
                .min_w(px(0.0))
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(subtitle)),
        );
    }

    let container = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w(px(0.0))
        .gap(theme.spacing.m)
        .child(banner)
        .child(content);

    motion::enter(container, scope)
}
