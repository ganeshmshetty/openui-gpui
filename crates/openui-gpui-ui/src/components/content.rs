//! Content components: text, code, tags, metrics, citations, and follow-ups.
//!
//! Markdown is rendered block-by-block with a deliberately small parser:
//! headings, paragraphs, bullet/numbered lists, blockquotes, fenced code,
//! `**bold**`, `*italic*`, `` `inline code` ``, and `[links](url)`.
//! Unterminated syntax from a partial stream renders as plain text.

use std::ops::Range;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClipboardItem, Div, FocusHandle, FontStyle, HighlightStyle, Hsla, MouseButton,
    Rgba, SharedString, StyledText, Window, div, px,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion;
use openui_gpui::ordered::OrderedJson;
use openui_gpui::typed::{ComponentSpec, TypedProp, object_schema, typed_schema};
use openui_gpui::{
    ActionContext, ActionPlan, ActionStep, ElementNode, PropMap, RenderScope, Value,
};
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle as SyntectFontStyle, ThemeSet};
use syntect::parsing::{SyntaxReference, SyntaxSet};

use crate::components::layout::{
    any_schema, enum_schema, enum_signature, optional, optional_array_prop, optional_children_prop,
    prop, render_children, text_preset, text_value, value_text,
};
use crate::props;
use crate::theme::{ActiveTheme, OpenUiTheme, ThemeMode};

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

/// Marks a prop as required-with-default, matching an upstream `.default(…)`.
fn defaulted(mut prop: TypedProp, value: &str) -> TypedProp {
    prop.default = Some(OrderedJson::String(value.to_owned()));
    prop
}

/// Registers content components.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(
            ComponentSpec::new(
                "TextContent",
                Some("Markdown-lite rich text: headings, paragraphs, bold, italic, inline code, lists, blockquotes and links.".to_owned()),
                vec![
                    prop("text", typed_schema("string"), "string"),
                    optional(prop("size", typed_schema("string"), "string")),
                    optional(prop("variant", typed_schema("string"), "string")),
                    optional_array_prop("sources", any_schema(), "{title: string, url: string}[]"),
                ],
            ),
            render_text_content,
        )
        .component_spec(
            ComponentSpec::new(
                "MarkDownRenderer",
                Some("Markdown-lite rich text renderer.".to_owned()),
                vec![
                    prop("textMarkdown", typed_schema("string"), "string"),
                    optional(prop("text", typed_schema("string"), "string")),
                    optional(prop("variant", typed_schema("string"), "string")),
                ],
            ),
            render_markdown,
        )
        .component_spec(
            ComponentSpec::new(
                "Text",
                Some("A single line of styled text with an optional subtext.".to_owned()),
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
                    optional(prop("text", typed_schema("string"), "string")),
                ],
            ),
            render_text,
        )
        .component_spec(
            ComponentSpec::new(
                "CodeBlock",
                Some("Monospace code surface with a language header and a working Copy button.".to_owned()),
                vec![
                    prop("language", typed_schema("string"), "string"),
                    prop("codeString", typed_schema("string"), "string"),
                    optional(prop("code", typed_schema("string"), "string")),
                ],
            ),
            render_code_block,
        )
        .component_spec(
            ComponentSpec::new(
                "Callout",
                Some("Inline note with a semantic bar, tint and dot. variant: info, success, warning, error/danger or neutral.".to_owned()),
                vec![
                    optional(prop(
                        "variant",
                        enum_schema(&["info", "success", "warning", "error", "danger", "neutral"]),
                        &enum_signature(&["info", "success", "warning", "error", "danger", "neutral"]),
                    )),
                    optional(prop("title", typed_schema("string"), "string")),
                    optional(prop("description", typed_schema("string"), "string")),
                    optional(prop("visible", typed_schema("boolean"), "boolean")),
                    optional(prop("text", typed_schema("string"), "string")),
                    optional_children_prop(),
                ],
            ),
            render_callout,
        )
        .component_spec(
            ComponentSpec::new(
                "Tag",
                Some("Small semantic pill badge.".to_owned()),
                vec![
                    prop("text", typed_schema("string"), "string"),
                    optional(prop(
                        "icon",
                        OrderedJson::object([(
                            "anyOf",
                            OrderedJson::Array(vec![
                                openui_gpui::typed::ref_schema("Icon"),
                                typed_schema("string"),
                            ]),
                        )]),
                        "Icon | string",
                    )),
                    optional(prop(
                        "size",
                        enum_schema(&["sm", "md", "lg"]),
                        &enum_signature(&["sm", "md", "lg"]),
                    )),
                    optional(prop(
                        "variant",
                        enum_schema(&["neutral", "info", "success", "warning", "danger"]),
                        &enum_signature(&["neutral", "info", "success", "warning", "danger"]),
                    )),
                ],
            ),
            render_tag,
        )
        .component_spec(
            ComponentSpec::new(
                "TagBlock",
                Some("Wrapping row of tags. Accepts plain strings or Tag elements.".to_owned()),
                vec![
                    optional_children_prop(),
                    optional(prop(
                        "tags",
                        OrderedJson::object([(
                            "anyOf",
                            OrderedJson::Array(vec![
                                OrderedJson::object([
                                    ("type", OrderedJson::String("array".to_owned())),
                                    ("items", typed_schema("string")),
                                ]),
                                typed_schema("string"),
                            ]),
                        )]),
                        "string[] | \"sm\" | \"md\" | \"lg\"",
                    )),
                    optional(prop(
                        "size",
                        enum_schema(&["sm", "md", "lg"]),
                        &enum_signature(&["sm", "md", "lg"]),
                    )),
                ],
            ),
            render_tag_block,
        )
        .component_spec(
            ComponentSpec::new(
                "MetricIndicatorInline",
                Some("Headline metric value with an optional trend and subtext on one line.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    optional(prop("subtext", typed_schema("string"), "string")),
                    optional(trend_prop()),
                ],
            ),
            render_metric,
        )
        .component_spec(
            ComponentSpec::new(
                "MetricIndicatorWithStrikethrough",
                Some("Headline metric value with a previous value and optional trend.".to_owned()),
                vec![
                    prop("value", typed_schema("string"), "string"),
                    optional(prop("subtext", typed_schema("string"), "string")),
                    optional(prop("previousValue", typed_schema("string"), "string")),
                    optional(trend_prop()),
                ],
            ),
            render_metric,
        )
        .component_spec(
            ComponentSpec::new(
                "FollowUpBlock",
                Some("Column of clickable follow-up suggestions.".to_owned()),
                vec![
                    optional_children_prop(),
                    optional_array_prop("items", any_schema(), "FollowUpItem[]"),
                ],
            ),
            render_follow_up_block,
        )
        .component_spec(
            ComponentSpec::new(
                "FollowUpItem",
                Some("A clickable follow-up suggestion that sends its label as the next user message.".to_owned()),
                vec![
                    prop("label", typed_schema("string"), "string"),
                    optional(prop("action", any_schema(), "action")),
                    optional(prop("text", typed_schema("string"), "string")),
                ],
            ),
            render_follow_up_item,
        )
}

// ---------------------------------------------------------------------------
// Markdown parser
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Inline {
    Text(String),
    Bold(String),
    Italic(String),
    Code(String),
    Link { text: String, url: String },
}

#[derive(Clone, Debug, PartialEq)]
enum Block {
    Heading(usize, Vec<Inline>),
    Paragraph(Vec<Inline>),
    Bullets(Vec<Vec<Inline>>),
    Numbers(Vec<(usize, Vec<Inline>)>),
    Quote(Vec<Inline>),
    Code {
        language: Option<String>,
        code: String,
    },
    Rule,
}

/// Parses the markdown-lite subset used by [`TextContent`].
fn parse_markdown(input: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut lines = input.lines().peekable();

    while let Some(raw) = lines.next() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            let language = trimmed.trim_start_matches('`').trim().to_owned();
            let mut code = String::new();
            for next in lines.by_ref() {
                if next.trim_start().starts_with("```") {
                    break;
                }
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(next);
            }
            blocks.push(Block::Code {
                language: (!language.is_empty()).then_some(language),
                code,
            });
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("#### ") {
            blocks.push(Block::Heading(4, parse_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push(Block::Heading(3, parse_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push(Block::Heading(2, parse_inline(rest)));
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push(Block::Heading(1, parse_inline(rest)));
        } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push(Block::Rule);
        } else if let Some(rest) = trimmed.strip_prefix("> ") {
            let mut text = rest.to_owned();
            while let Some(next) = lines.peek() {
                let Some(more) = next.trim_start().strip_prefix("> ") else {
                    break;
                };
                text.push(' ');
                text.push_str(more);
                lines.next();
            }
            blocks.push(Block::Quote(parse_inline(&text)));
        } else if is_bullet(trimmed) {
            let mut items = Vec::new();
            let mut current = trimmed
                .trim_start_matches(['-', '*', '+'])
                .trim_start()
                .to_owned();
            while let Some(next) = lines.peek() {
                let next_trimmed = next.trim_start();
                if is_bullet(next_trimmed) {
                    items.push(parse_inline(&current));
                    current = next_trimmed
                        .trim_start_matches(['-', '*', '+'])
                        .trim_start()
                        .to_owned();
                    lines.next();
                } else if next_trimmed.is_empty() {
                    break;
                } else {
                    current.push(' ');
                    current.push_str(next_trimmed);
                    lines.next();
                }
            }
            items.push(parse_inline(&current));
            blocks.push(Block::Bullets(items));
        } else if let Some((number, rest)) = number_item(trimmed) {
            let mut items = Vec::new();
            let mut current = (number, rest.to_owned());
            while let Some(next) = lines.peek() {
                let next_trimmed = next.trim_start();
                if let Some((next_number, next_rest)) = number_item(next_trimmed) {
                    items.push((current.0, parse_inline(&current.1)));
                    current = (next_number, next_rest.to_owned());
                    lines.next();
                } else if next_trimmed.is_empty() {
                    break;
                } else {
                    current.1.push(' ');
                    current.1.push_str(next_trimmed);
                    lines.next();
                }
            }
            items.push((current.0, parse_inline(&current.1)));
            blocks.push(Block::Numbers(items));
        } else {
            let mut text = trimmed.to_owned();
            while let Some(next) = lines.peek() {
                let next_trimmed = next.trim();
                if next_trimmed.is_empty()
                    || next_trimmed.starts_with('#')
                    || next_trimmed.starts_with("```")
                    || next_trimmed.starts_with("> ")
                    || is_bullet(next_trimmed)
                    || number_item(next_trimmed).is_some()
                    || next_trimmed == "---"
                {
                    break;
                }
                text.push(' ');
                text.push_str(next_trimmed);
                lines.next();
            }
            blocks.push(Block::Paragraph(parse_inline(&text)));
        }
    }
    blocks
}

fn is_bullet(line: &str) -> bool {
    line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ ")
}

fn number_item(line: &str) -> Option<(usize, &str)> {
    let dot = line.find(". ")?;
    let number = line[..dot].parse::<usize>().ok()?;
    Some((number, &line[dot + 2..]))
}

fn parse_inline(input: &str) -> Vec<Inline> {
    let chars: Vec<char> = input.chars().collect();
    let mut output = Vec::new();
    let mut plain = String::new();
    let mut index = 0;

    fn push_text(output: &mut Vec<Inline>, plain: &mut String) {
        if !plain.is_empty() {
            output.push(Inline::Text(std::mem::take(plain)));
        }
    }

    while index < chars.len() {
        match chars[index] {
            '*' if chars.get(index + 1) == Some(&'*') => {
                if let Some(end) = find_sequence(&chars, index + 2, &['*', '*']) {
                    push_text(&mut output, &mut plain);
                    output.push(Inline::Bold(chars[index + 2..end].iter().collect()));
                    index = end + 2;
                } else {
                    plain.push('*');
                    index += 1;
                }
            }
            '*' => {
                if let Some(end) = find_sequence(&chars, index + 1, &['*']) {
                    push_text(&mut output, &mut plain);
                    output.push(Inline::Italic(chars[index + 1..end].iter().collect()));
                    index = end + 1;
                } else {
                    plain.push('*');
                    index += 1;
                }
            }
            '`' => {
                if let Some(end) = find_sequence(&chars, index + 1, &['`']) {
                    push_text(&mut output, &mut plain);
                    output.push(Inline::Code(chars[index + 1..end].iter().collect()));
                    index = end + 1;
                } else {
                    plain.push('`');
                    index += 1;
                }
            }
            '[' => {
                if let Some((text, url, next)) = parse_link(&chars, index) {
                    push_text(&mut output, &mut plain);
                    output.push(Inline::Link { text, url });
                    index = next;
                } else {
                    plain.push('[');
                    index += 1;
                }
            }
            character => {
                plain.push(character);
                index += 1;
            }
        }
    }
    push_text(&mut output, &mut plain);
    if output.is_empty() {
        output.push(Inline::Text(String::new()));
    }
    output
}

fn find_sequence(chars: &[char], from: usize, sequence: &[char]) -> Option<usize> {
    if sequence.is_empty() {
        return Some(from);
    }
    let mut index = from;
    while index + sequence.len() <= chars.len() {
        if chars[index..index + sequence.len()] == *sequence {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Finds the `)` that closes a link destination, honoring nested parentheses
/// such as `https://en.wikipedia.org/wiki/Foo_(bar)`.
fn find_balanced_paren(chars: &[char], from: usize) -> Option<usize> {
    let mut depth = 0;
    for (offset, character) in chars[from..].iter().enumerate() {
        match character {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(from + offset),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn parse_link(chars: &[char], start: usize) -> Option<(String, String, usize)> {
    let close = find_sequence(chars, start + 1, &[']'])?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = find_balanced_paren(chars, close + 2)?;
    let text: String = chars[start + 1..close].iter().collect();
    let url: String = chars[close + 2..end].iter().collect();
    if text.is_empty() || url.trim().is_empty() {
        return None;
    }
    Some((text, url.trim().to_owned(), end + 1))
}

// ---------------------------------------------------------------------------
// Markdown rendering
// ---------------------------------------------------------------------------

fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn open_url_plan(url: &str) -> Option<ActionPlan> {
    is_http_url(url).then(|| ActionPlan {
        steps: vec![ActionStep::OpenUrl {
            url: url.trim().to_owned(),
        }],
    })
}

fn dispatch_url(
    view: &gpui::WeakEntity<openui_gpui::OpenUiView>,
    url: String,
) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    let view = view.clone();
    let plan = open_url_plan(&url);
    move |_event, _window, cx| {
        let Some(plan) = plan.clone() else {
            return;
        };
        let context = ActionContext {
            form_name: None,
            component_type: Some("TextContent.Link".into()),
        };
        if view
            .update(cx, |view, cx| view.dispatch_action(&plan, context, cx))
            .is_err()
            && is_http_url(&url)
        {
            cx.open_url(url.trim());
        }
    }
}

fn body_style(theme: &OpenUiTheme, variant: Option<&str>) -> gpui::TextStyle {
    let typography = &theme.typography;
    match variant {
        Some("heading-xl") | Some("h1") => typography.heading_xl(),
        Some("heading-lg") | Some("h2") => typography.heading_lg(),
        Some("heading-md") | Some("h3") => typography.heading_md(),
        Some("heading-sm") | Some("h4") | Some("heading") => typography.heading_sm(),
        Some("heading-xs") => typography.heading_xs(),
        Some("large") | Some("lg") => typography.body_lg(),
        Some("large-heavy") | Some("lg-heavy") => typography.body_lg_heavy(),
        Some("small") | Some("sm") => typography.body_sm(),
        Some("small-heavy") | Some("sm-heavy") => typography.body_sm_heavy(),
        Some("caption") => typography.label_sm(),
        Some("code") => typography.code_default(),
        _ => typography.body_default(),
    }
}

/// Maps the upstream `Text` contract (`variant`, `size`) to a text style.
///
/// Legacy typographic tokens such as `heading` or `caption` still resolve
/// through [`body_style`] so older programs keep rendering.
fn text_style(theme: &OpenUiTheme, variant: Option<&str>, size: Option<&str>) -> gpui::TextStyle {
    if let Some(variant) = variant {
        if !matches!(variant, "text" | "number") {
            return body_style(theme, Some(variant));
        }
    }
    let typography = &theme.typography;
    let number = variant == Some("number");
    match (number, size.unwrap_or("sm")) {
        (true, "xs") => typography.numbers_xs(),
        (true, "md") => typography.numbers_default(),
        (true, "lg") => typography.numbers_lg(),
        (true, _) => typography.numbers_sm(),
        (false, "xs") => typography.body_xs(),
        (false, "md") => typography.body_default(),
        (false, "lg") => typography.body_lg(),
        (false, _) => typography.body_sm(),
    }
}

pub(crate) fn split_inline_words(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_whitespace() {
            current.push(ch);
        } else {
            // Keep each run of whitespace attached to the word it follows so a
            // wrapped line never starts with a stray space.
            if current.ends_with(char::is_whitespace) {
                chunks.push(std::mem::take(&mut current));
            }
            current.push(ch);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn heading_style_for_level(theme: &OpenUiTheme, level: usize) -> gpui::TextStyle {
    match level {
        1 => theme.typography.heading_lg(),
        2 => theme.typography.heading_md(),
        3 => theme.typography.heading_sm(),
        _ => theme.typography.heading_xs(),
    }
}

fn render_inline(
    runs: &[Inline],
    theme: &OpenUiTheme,
    style: &gpui::TextStyle,
    text_color: Hsla,
    italic: bool,
    weak_view: &gpui::WeakEntity<openui_gpui::OpenUiView>,
) -> Div {
    let apply_italic = |el: Div, force_italic: bool| -> Div {
        if italic || force_italic {
            el.italic()
        } else {
            el
        }
    };

    // The common case is one plain run. Keeping it as a single wrapping text
    // element lets GPUI break the paragraph at the available width.
    if let [run] = runs {
        match run {
            Inline::Text(text) => {
                return apply_italic(text_preset(div(), style), false)
                    .text_color(text_color)
                    .child(SharedString::from(text.clone()));
            }
            Inline::Bold(text) => {
                let bold = gpui::TextStyle {
                    font_weight: theme.typography.weight_bold,
                    ..style.clone()
                };
                return apply_italic(text_preset(div(), &bold), false)
                    .text_color(text_color)
                    .child(SharedString::from(text.clone()));
            }
            Inline::Italic(text) => {
                return apply_italic(text_preset(div(), style), true)
                    .text_color(text_color)
                    .child(SharedString::from(text.clone()));
            }
            _ => {}
        }
    }

    let mut row = div().flex().flex_row().flex_wrap().items_baseline();
    for run in runs {
        match run {
            Inline::Text(text) => {
                for chunk in split_inline_words(text) {
                    row = row.child(
                        apply_italic(text_preset(div(), style), false)
                            .text_color(text_color)
                            .child(SharedString::from(chunk)),
                    );
                }
            }
            Inline::Bold(text) => {
                let bold = gpui::TextStyle {
                    font_weight: theme.typography.weight_bold,
                    ..style.clone()
                };
                for chunk in split_inline_words(text) {
                    row = row.child(
                        apply_italic(text_preset(div(), &bold), false)
                            .text_color(text_color)
                            .child(SharedString::from(chunk)),
                    );
                }
            }
            Inline::Italic(text) => {
                for chunk in split_inline_words(text) {
                    row = row.child(
                        apply_italic(text_preset(div(), style), true)
                            .text_color(text_color)
                            .child(SharedString::from(chunk)),
                    );
                }
            }
            Inline::Code(text) => {
                row = row.child(
                    text_preset(div(), &theme.typography.code_default())
                        .text_color(theme.text.neutral_primary)
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(theme.radius.xs)
                        .bg(theme.surface.sunk)
                        .border_1()
                        .border_color(theme.border.default)
                        .child(SharedString::from(text.clone())),
                );
            }
            Inline::Link { text, url } => {
                let handler = dispatch_url(weak_view, url.clone());
                row = row.child(
                    apply_italic(text_preset(div(), style), false)
                        .text_color(theme.text.info_primary)
                        .underline()
                        .cursor_pointer()
                        .on_mouse_down(gpui::MouseButton::Left, handler)
                        .child(SharedString::from(text.clone())),
                );
            }
        }
    }
    row
}

/// The body style shared by paragraphs, list items, quotes and code lines.
fn block_body_style(theme: &OpenUiTheme, body: Option<&gpui::TextStyle>) -> gpui::TextStyle {
    body.cloned()
        .unwrap_or_else(|| theme.typography.body_default())
}

fn render_blocks(
    blocks: &[Block],
    theme: &OpenUiTheme,
    weak_view: &gpui::WeakEntity<openui_gpui::OpenUiView>,
    body_override: Option<&gpui::TextStyle>,
) -> Vec<AnyElement> {
    let body = block_body_style(theme, body_override);
    let body_color = theme.text.neutral_primary;
    let secondary = theme.text.neutral_secondary;

    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| match block {
            Block::Heading(level, runs) => render_inline(
                runs,
                theme,
                &heading_style_for_level(theme, *level),
                body_color,
                false,
                weak_view,
            )
            .into_any_element(),
            Block::Paragraph(runs) => {
                let mut paragraph = render_inline(runs, theme, &body, body_color, false, weak_view);
                if matches!(blocks.get(index + 1), Some(Block::Paragraph(_))) {
                    paragraph = paragraph.mb(theme.spacing.s_m);
                }
                paragraph.into_any_element()
            }
            Block::Bullets(items) => {
                let mut column = div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s)
                    .min_w(px(0.0))
                    .w_full();
                for item in items {
                    let marker = text_preset(div(), &body)
                        .text_color(secondary)
                        .child(SharedString::from("•"));
                    let content = render_inline(item, theme, &body, body_color, false, weak_view);
                    column = column.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(theme.spacing.s)
                            .child(marker)
                            .child(div().flex_1().min_w(px(0.0)).child(content)),
                    );
                }
                column.mb(theme.spacing.m_l).into_any_element()
            }
            Block::Numbers(items) => {
                let mut column = div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing.s)
                    .min_w(px(0.0))
                    .w_full();
                for (number, item) in items {
                    let marker = text_preset(div(), &body)
                        .text_color(secondary)
                        .child(SharedString::from(format!("{number}.")));
                    let content = render_inline(item, theme, &body, body_color, false, weak_view);
                    column = column.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .gap(theme.spacing.s)
                            .child(marker)
                            .child(div().flex_1().min_w(px(0.0)).child(content)),
                    );
                }
                column.mb(theme.spacing.m_l).into_any_element()
            }
            Block::Quote(runs) => {
                let mut quoted = Vec::new();
                let runs = if let [Inline::Text(text)] = runs.as_slice() {
                    quoted.push(Inline::Text(format!("“{text}”")));
                    quoted.as_slice()
                } else {
                    runs.as_slice()
                };
                div()
                    .pl(theme.spacing.m_l)
                    .py(theme.spacing.two_xs)
                    .mb(theme.spacing.m_l)
                    .border_l_2()
                    .border_color(theme.border.interactive_selected)
                    .child(render_inline(
                        runs, theme, &body, body_color, true, weak_view,
                    ))
                    .into_any_element()
            }
            Block::Code { language, code } => {
                let code_style = match body_override {
                    Some(style) => gpui::TextStyle {
                        font_size: style.font_size,
                        line_height: style.line_height,
                        ..theme.typography.code_default()
                    },
                    None => theme.typography.code_default(),
                };
                render_code_surface(
                    theme,
                    language.as_deref(),
                    code,
                    None,
                    &code_style,
                    SharedString::from(format!("md-code-{index}")),
                )
            }
            Block::Rule => div()
                .h(px(1.0))
                .w_full()
                .bg(theme.border.default)
                .into_any_element(),
        })
        .collect()
}

static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

const MAX_HIGHLIGHT_BYTES: usize = 64 * 1024;

fn find_syntax_for_language(language: Option<&str>) -> Option<&'static SyntaxReference> {
    let raw = language?.trim();
    if raw.is_empty() {
        return None;
    }
    let normalized = raw.to_ascii_lowercase();
    SYNTAX_SET
        .find_syntax_by_token(&normalized)
        .or_else(|| SYNTAX_SET.find_syntax_by_name(raw))
        .or_else(|| match normalized.as_str() {
            "ts" | "typescript" | "tsx" | "jsx" | "mjs" | "cjs" => {
                SYNTAX_SET.find_syntax_by_token("js")
            }
            "yml" => SYNTAX_SET.find_syntax_by_token("yaml"),
            "sh" | "zsh" | "shell" => SYNTAX_SET.find_syntax_by_token("bash"),
            "py" => SYNTAX_SET.find_syntax_by_token("python"),
            "rs" => SYNTAX_SET.find_syntax_by_token("rust"),
            "md" => SYNTAX_SET.find_syntax_by_token("markdown"),
            _ => None,
        })
}

type HighlightSpan = (Range<usize>, HighlightStyle);
type HighlightedLine = (String, Vec<HighlightSpan>);

fn highlight_code_lines(
    code: &str,
    language: Option<&str>,
    theme: &OpenUiTheme,
) -> Vec<HighlightedLine> {
    if code.len() > MAX_HIGHLIGHT_BYTES {
        return code
            .lines()
            .map(|line| (line.replace(' ', "\u{00A0}"), Vec::new()))
            .collect();
    }
    let Some(syntax) = find_syntax_for_language(language) else {
        return code
            .lines()
            .map(|line| (line.replace(' ', "\u{00A0}"), Vec::new()))
            .collect();
    };
    let theme_name = match theme.mode {
        ThemeMode::Light => "InspiredGitHub",
        ThemeMode::Dark => "base16-ocean.dark",
    };
    let Some(syntect_theme) = THEME_SET
        .themes
        .get(theme_name)
        .or_else(|| THEME_SET.themes.values().next())
    else {
        return code
            .lines()
            .map(|line| (line.replace(' ', "\u{00A0}"), Vec::new()))
            .collect();
    };

    let mut highlighter = HighlightLines::new(syntax, syntect_theme);
    let mut output = Vec::new();
    for line in code.lines() {
        let mut display = String::with_capacity(line.len());
        let mut highlights = Vec::new();
        // `syntect`'s newline-aware grammars expect trailing `\n` to reset EOL state.
        let mut with_nl = String::with_capacity(line.len() + 1);
        with_nl.push_str(line);
        with_nl.push('\n');
        match highlighter.highlight_line(&with_nl, &SYNTAX_SET) {
            Ok(ranges) => {
                for (style, slice) in ranges {
                    let clean = slice.trim_end_matches(['\r', '\n']);
                    if clean.is_empty() {
                        continue;
                    }
                    let start = display.len();
                    display.push_str(&clean.replace(' ', "\u{00A0}"));
                    let end = display.len();
                    if start < end && !clean.trim().is_empty() {
                        let fg = style.foreground;
                        let color: Hsla = Rgba {
                            r: fg.r as f32 / 255.0,
                            g: fg.g as f32 / 255.0,
                            b: fg.b as f32 / 255.0,
                            a: fg.a as f32 / 255.0,
                        }
                        .into();
                        highlights.push((
                            start..end,
                            HighlightStyle {
                                color: Some(color),
                                font_weight: style
                                    .font_style
                                    .contains(SyntectFontStyle::BOLD)
                                    .then_some(theme.typography.weight_bold),
                                font_style: style
                                    .font_style
                                    .contains(SyntectFontStyle::ITALIC)
                                    .then_some(FontStyle::Italic),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            Err(_) => {
                display = line.replace(' ', "\u{00A0}");
                highlights.clear();
            }
        }
        output.push((display, highlights));
    }
    output
}

fn render_code_surface(
    theme: &OpenUiTheme,
    language: Option<&str>,
    code: &str,
    copy: Option<AnyElement>,
    code_style: &gpui::TextStyle,
    scroll_id: SharedString,
) -> AnyElement {
    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(theme.spacing.m)
        .py(theme.spacing.s)
        .w_full()
        .child(
            text_preset(div(), &theme.typography.label_xs())
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(language.unwrap_or("code").to_owned())),
        );
    if let Some(copy) = copy {
        header = header.child(copy);
    }

    let mut body = div()
        .id(scroll_id)
        .flex()
        .flex_col()
        .p(theme.spacing.m)
        .rounded(theme.radius.m)
        .bg(theme.surface.sunk)
        .w_full()
        .overflow_x_scroll();
    body.style().restrict_scroll_to_axis = Some(true);
    if code.is_empty() {
        body = body.child(
            text_preset(div(), code_style)
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(" ")),
        );
    } else {
        for (line_text, highlights) in highlight_code_lines(code, language, theme) {
            let line_el = text_preset(div(), code_style)
                .whitespace_nowrap()
                .text_color(theme.text.neutral_primary);
            body = body.child(if highlights.is_empty() {
                line_el.child(SharedString::from(line_text))
            } else {
                line_el.child(
                    StyledText::new(SharedString::from(line_text)).with_highlights(highlights),
                )
            });
        }
    }

    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(theme.radius.m)
        .border_1()
        .border_color(theme.border.default)
        .overflow_hidden()
        .child(header)
        .child(body)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Component renderers
// ---------------------------------------------------------------------------

fn render_text_content(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let text = text_value(&element.props, "text").unwrap_or_default();
    let variant =
        text_value(&element.props, "variant").or_else(|| text_value(&element.props, "size"));
    let weak_view = scope.weak_view();
    let blocks = parse_markdown(&text);
    let style = body_style(&theme, variant.as_deref());
    // Only override block defaults when the caller picked a size/variant, so
    // the unset case keeps the renderer's standard block styling.
    let body_override = variant.as_ref().map(|_| &style);
    let color = if variant.as_deref() == Some("caption") {
        theme.text.neutral_secondary
    } else {
        theme.text.neutral_primary
    };

    let mut column = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s)
        .min_w(px(0.0))
        .w_full();
    let mut elements = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        match block {
            Block::Paragraph(runs) => {
                let mut paragraph = render_inline(runs, &theme, &style, color, false, &weak_view);
                if matches!(blocks.get(index + 1), Some(Block::Paragraph(_))) {
                    paragraph = paragraph.mb(theme.spacing.s_m);
                }
                elements.push(paragraph.into_any_element());
            }
            other => elements.extend(render_blocks(
                std::slice::from_ref(other),
                &theme,
                &weak_view,
                body_override,
            )),
        }
    }
    column = column.children(elements);

    if let Some(sources) = props::array(&element.props, "sources") {
        let key = scope.node_key();
        column = column.child(render_sources(sources, &theme, &weak_view, &key));
    }
    motion::enter(column, scope)
}

fn render_markdown(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let text = text_value(&element.props, "textMarkdown")
        .or_else(|| text_value(&element.props, "text"))
        .unwrap_or_default();
    let weak_view = scope.weak_view();
    let blocks = parse_markdown(&text);

    let mut column = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.s)
        .min_w(px(0.0))
        .w_full();
    match text_value(&element.props, "variant").as_deref() {
        Some("card") => {
            column = column
                .p(theme.spacing.l)
                .rounded(theme.radius.three_xl)
                .bg(theme.surface.foreground)
                .border_1()
                .border_color(theme.border.default)
                .shadow(theme.shadow.s.clone());
        }
        Some("sunk") => {
            column = column
                .p(theme.spacing.l)
                .rounded(theme.radius.three_xl)
                .bg(theme.surface.sunk);
        }
        _ => {}
    }
    motion::enter(
        column.children(render_blocks(&blocks, &theme, &weak_view, None)),
        scope,
    )
}

fn render_sources(
    sources: &[Value],
    theme: &OpenUiTheme,
    weak_view: &gpui::WeakEntity<openui_gpui::OpenUiView>,
    node_key: &str,
) -> AnyElement {
    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(theme.spacing.s)
        .w_full();
    for (index, source) in sources.iter().enumerate() {
        let Some(object) = source.as_object() else {
            continue;
        };
        let title = object
            .get("title")
            .and_then(value_text)
            .or_else(|| object.get("sourceName").and_then(value_text))
            .unwrap_or_else(|| format!("Source {}", index + 1));
        let url = object.get("url").and_then(value_text);
        let chip = text_preset(div(), &theme.typography.label_sm())
            .id(SharedString::from(format!(
                "source-chip-{node_key}-{index}"
            )))
            .max_w_full()
            .min_w(px(0.0))
            .truncate()
            .px(theme.spacing.s)
            .py(theme.spacing.two_xs)
            .rounded(theme.radius.s)
            .border_1()
            .border_color(theme.border.default)
            .bg(theme.surface.sunk)
            .text_color(theme.text.neutral_secondary)
            .child(SharedString::from(format!("[{}] {title}", index + 1)));
        let chip = if let Some(url) = url {
            chip.cursor_pointer()
                .hover(|style| style.bg(theme.surface.highlight))
                .active(|style| style.bg(theme.surface.highlight_strong))
                .on_mouse_down(MouseButton::Left, dispatch_url(weak_view, url))
                .into_any_element()
        } else {
            chip.into_any_element()
        };
        row = row.child(chip);
    }
    row.into_any_element()
}

fn render_text(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let text = text_value(&element.props, "value")
        .or_else(|| text_value(&element.props, "text"))
        .unwrap_or_default();
    let variant = text_value(&element.props, "variant");
    let size = text_value(&element.props, "size");
    let style = text_style(&theme, variant.as_deref(), size.as_deref());

    let mut column = div().flex().flex_col().gap(theme.spacing.three_xs).w_full();
    column = column.child(
        text_preset(div(), &style)
            .text_color(theme.text.neutral_primary)
            .child(SharedString::from(text)),
    );
    if let Some(subtext) = text_value(&element.props, "subtext") {
        column = column.child(
            text_preset(div(), &theme.typography.body_sm())
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(subtext)),
        );
    }
    motion::enter(column, scope)
}

struct CopyState {
    copied: bool,
    seq: u64,
    focus_handle: FocusHandle,
}

fn trigger_code_copy(
    code: &str,
    state: &gpui::Entity<CopyState>,
    weak_view: &gpui::WeakEntity<openui_gpui::OpenUiView>,
    cx: &mut App,
) {
    cx.write_to_clipboard(ClipboardItem::new_string(code.to_owned()));
    let seq = state.update(cx, |state, cx| {
        state.copied = true;
        state.seq = state.seq.wrapping_add(1);
        cx.notify();
        state.seq
    });
    let _ = weak_view.update(cx, |_view, cx| cx.notify());
    let state_for_reset = state.clone();
    let weak_for_reset = weak_view.clone();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(1_600))
            .await;
        let _ = state_for_reset.update(cx, |state, cx| {
            if state.seq == seq {
                state.copied = false;
                cx.notify();
            }
        });
        let _ = weak_for_reset.update(cx, |_view, cx| cx.notify());
    })
    .detach();
}

fn render_code_block(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let code = text_value(&element.props, "codeString")
        .or_else(|| text_value(&element.props, "code"))
        .unwrap_or_default();
    let language = text_value(&element.props, "language");

    let state = scope.widget::<CopyState>(cx, |cx| CopyState {
        copied: false,
        seq: 0,
        focus_handle: cx.focus_handle(),
    });
    let (copied, focus_handle) = {
        let s = state.read(cx);
        (s.copied, s.focus_handle.clone())
    };
    let is_focused = focus_handle.is_focused(window);
    let weak_view = scope.weak_view();
    let code_for_click = code.clone();
    let state_for_click = state.clone();
    let weak_for_click = weak_view.clone();
    let code_for_key = code.clone();
    let state_for_key = state;
    let weak_for_key = weak_view;
    let focus_for_down = focus_handle.clone();
    let key = scope.node_key();

    let (button_bg, button_border, button_fg) = if copied {
        (
            theme.surface.success_background,
            if is_focused {
                theme.border.info_emphasis
            } else {
                theme.border.success_emphasis.opacity(0.4)
            },
            theme.text.success_primary,
        )
    } else {
        (
            theme.surface.foreground.opacity(0.0),
            if is_focused {
                theme.border.info_emphasis
            } else {
                theme.border.interactive
            },
            theme.text.neutral_secondary,
        )
    };

    let button = div()
        .id(SharedString::from(format!("copy-{key}")))
        .track_focus(&focus_handle.tab_index(0).tab_stop(true))
        .flex()
        .items_center()
        .cursor_pointer()
        .px(theme.spacing.s)
        .py(theme.spacing.three_xs)
        .rounded(theme.radius.s)
        .border_1()
        .border_color(button_border)
        .bg(button_bg)
        .text_size(theme.typography.size_xs)
        .font_weight(theme.typography.weight_medium)
        .text_color(button_fg)
        .hover(|style| style.bg(theme.surface.highlight))
        .active(|style| style.bg(theme.surface.highlight_strong))
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            focus_for_down.focus(window);
            cx.stop_propagation();
        })
        .on_click(move |_event, _window, cx| {
            trigger_code_copy(&code_for_click, &state_for_click, &weak_for_click, cx);
        })
        .on_key_down(move |event, _window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space")
                && !event.keystroke.modifiers.control
                && !event.keystroke.modifiers.platform
                && !event.keystroke.modifiers.alt
            {
                cx.stop_propagation();
                trigger_code_copy(&code_for_key, &state_for_key, &weak_for_key, cx);
            }
        })
        .child(SharedString::from(if copied { "Copied" } else { "Copy" }));

    motion::enter_any(
        render_code_surface(
            &theme,
            language.as_deref(),
            &code,
            Some(button.into_any_element()),
            &theme.typography.code_default(),
            SharedString::from(format!("code-scroll-{key}")),
        ),
        scope,
    )
}

fn callout_colors(theme: &OpenUiTheme, variant: &str) -> (Hsla, Hsla, Hsla) {
    match variant {
        "info" => (
            theme.border.info_emphasis,
            theme.text.info_primary,
            theme.surface.info_background,
        ),
        "success" => (
            theme.border.success_emphasis,
            theme.text.success_primary,
            theme.surface.success_background,
        ),
        "warning" => (
            theme.border.alert_emphasis,
            theme.text.alert_primary,
            theme.surface.alert_background,
        ),
        "danger" | "error" => (
            theme.border.danger_emphasis,
            theme.text.danger_primary,
            theme.surface.danger_background,
        ),
        _ => (
            theme.border.interactive_selected,
            theme.text.neutral_primary,
            theme.surface.highlight_subtle,
        ),
    }
}

pub(crate) fn render_callout_content(
    theme: &OpenUiTheme,
    variant: &str,
    title: Option<String>,
    description: Option<String>,
    children: Vec<AnyElement>,
    weak_view: &gpui::WeakEntity<openui_gpui::OpenUiView>,
) -> AnyElement {
    let (bar, title_color, _fill) = callout_colors(theme, variant);

    let mut column = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.two_xs)
        .min_w(px(0.0))
        .w_full()
        .py(theme.spacing.two_xs)
        .pr(theme.spacing.m)
        .pl(theme.spacing.m_l)
        .border_l_2()
        .border_color(bar);

    if let Some(title) = title.filter(|title| !title.is_empty()) {
        let runs = parse_inline(&title);
        let title_style = theme.typography.body_default_heavy();
        column = column.child(render_inline(
            &runs,
            theme,
            &title_style,
            title_color,
            false,
            weak_view,
        ));
    }
    if let Some(description) = description.filter(|description| !description.is_empty()) {
        let blocks = parse_markdown(&description);
        let body_style = theme.typography.body_default();
        column = column.children(render_blocks(&blocks, theme, weak_view, Some(&body_style)));
    }
    column.children(children).into_any_element()
}

fn render_callout(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let visible = props::boolean(&element.props, "visible").or_else(|| {
        element
            .props
            .get("visible")
            .and_then(Value::as_binding)
            .and_then(|binding| scope.state(&binding.target))
            .and_then(|value| value.as_bool())
    });
    if visible == Some(false) {
        return div().into_any_element();
    }
    let mut variant = text_value(&element.props, "variant").unwrap_or_else(|| "info".to_owned());
    let mut title = text_value(&element.props, "title");
    let mut description =
        text_value(&element.props, "description").or_else(|| text_value(&element.props, "text"));
    // Tolerate `Callout(title, description)` by treating an unknown leading
    // variant as the title.
    if !matches!(
        variant.as_str(),
        "info" | "success" | "warning" | "error" | "danger" | "neutral"
    ) {
        let leading = std::mem::replace(&mut variant, "neutral".to_owned());
        if description.is_none() {
            description = title.take();
        }
        title = Some(leading);
    }
    let children = render_children(element, scope, window, cx);
    let weak_view = scope.weak_view();
    motion::enter_any(
        render_callout_content(&theme, &variant, title, description, children, &weak_view),
        scope,
    )
}

fn tag_palette(theme: &OpenUiTheme, name: &str) -> (Hsla, Hsla) {
    match name {
        "info" | "blue" => (theme.surface.info_background, theme.text.info_primary),
        "success" | "green" => (theme.surface.success_background, theme.text.success_primary),
        "warning" | "alert" | "yellow" => {
            (theme.surface.alert_background, theme.text.alert_primary)
        }
        "danger" | "error" | "red" => (theme.surface.danger_background, theme.text.danger_primary),
        "purple" => (theme.surface.purple_background, theme.text.purple_primary),
        "pink" => (theme.surface.pink_background, theme.text.pink_primary),
        _ => (theme.surface.sunk, theme.text.neutral_primary),
    }
}

fn tag_border(theme: &OpenUiTheme, name: &str) -> Hsla {
    match name {
        "info" | "blue" => theme.border.info,
        "success" | "green" => theme.border.success,
        "warning" | "alert" | "yellow" => theme.border.alert,
        "danger" | "error" | "red" => theme.border.danger,
        _ => theme.border.default,
    }
}

fn render_tag_pill(
    theme: &OpenUiTheme,
    text: &str,
    icon_value: Option<&Value>,
    variant: &str,
    size: &str,
) -> AnyElement {
    let (fill, text_color) = tag_palette(theme, variant);
    let border_color = tag_border(theme, variant);
    let (pad_x, pad_y, radius, icon_size) = match size {
        "sm" => (theme.spacing.xs, px(4.0), theme.radius.s, px(12.0)),
        "lg" => (theme.spacing.m, theme.spacing.s, theme.radius.m, px(14.0)),
        _ => (theme.spacing.s, px(6.0), theme.radius.s, px(13.0)),
    };
    let icon = icon_value.and_then(|value| {
        if matches!(value, Value::Element(_) | Value::Object(_)) {
            crate::components::icons::render_icon_value(value, icon_size, text_color)
        } else {
            None
        }
    });
    text_preset(div(), &theme.typography.label_sm())
        .flex()
        .items_center()
        .gap(theme.spacing.two_xs)
        .min_w(px(0.0))
        .max_w_full()
        .px(pad_x)
        .py(pad_y)
        .rounded(radius)
        .border_1()
        .border_color(border_color)
        .bg(fill)
        .text_color(text_color)
        .when_some(icon, |pill, icon| pill.child(icon))
        .child(
            div()
                .min_w(px(0.0))
                .truncate()
                .child(SharedString::from(text.to_owned())),
        )
        .into_any_element()
}

fn tag_variant_from_props(props: &PropMap) -> String {
    text_value(props, "color")
        .filter(|value| !value.is_empty())
        .or_else(|| text_value(props, "icon").filter(|value| !value.is_empty()))
        .or_else(|| text_value(props, "variant"))
        .unwrap_or_else(|| "neutral".to_owned())
}

fn render_tag(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let text = text_value(&element.props, "text").unwrap_or_default();
    let variant = tag_variant_from_props(&element.props);
    let size = text_value(&element.props, "size").unwrap_or_else(|| "md".to_owned());
    motion::enter_any(
        render_tag_pill(&theme, &text, element.props.get("icon"), &variant, &size),
        scope,
    )
}

fn render_tag_block(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let tags_str = text_value(&element.props, "tags");
    let size = text_value(&element.props, "size")
        .or_else(|| {
            tags_str
                .as_deref()
                .filter(|s| matches!(*s, "sm" | "md" | "lg"))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "md".to_owned());
    let mut children = Vec::new();

    for value in props::children(element) {
        match value {
            Value::String(text) => {
                children.push(render_tag_pill(&theme, text, None, "neutral", &size))
            }
            Value::Element(child) if child.type_name.as_ref() == "Tag" => {
                let text = text_value(&child.props, "text").unwrap_or_default();
                let variant = tag_variant_from_props(&child.props);
                let child_size = text_value(&child.props, "size").unwrap_or_else(|| size.clone());
                children.push(render_tag_pill(
                    &theme,
                    &text,
                    child.props.get("icon"),
                    &variant,
                    &child_size,
                ));
            }
            other => {
                let index = children.len();
                children.push(scope.render_child("children", index, other, window, cx));
            }
        }
    }

    if let Some(tags) = props::array(&element.props, "tags") {
        for tag in tags {
            match tag {
                Value::Element(child) if child.type_name.as_ref() == "Tag" => {
                    let text = text_value(&child.props, "text").unwrap_or_default();
                    let variant = tag_variant_from_props(&child.props);
                    let child_size =
                        text_value(&child.props, "size").unwrap_or_else(|| size.clone());
                    children.push(render_tag_pill(
                        &theme,
                        &text,
                        child.props.get("icon"),
                        &variant,
                        &child_size,
                    ));
                }
                other => {
                    if let Some(text) = value_text(other) {
                        children.push(render_tag_pill(&theme, &text, None, "neutral", &size));
                    }
                }
            }
        }
    } else if let Some(extra_tag) = tags_str
        .as_deref()
        .filter(|s| !s.trim().is_empty() && !matches!(*s, "sm" | "md" | "lg"))
    {
        children.push(render_tag_pill(&theme, extra_tag, None, "neutral", &size));
    }

    motion::enter(
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(theme.spacing.s)
            .max_w_full()
            .children(children),
        scope,
    )
}

fn trend_of(element: &ElementNode) -> Option<(String, Option<String>)> {
    let trend = props::value(&element.props, "trend")?;
    match trend {
        Value::String(direction) => Some((direction.to_string(), None)),
        Value::Object(object) => {
            let direction = object
                .get("direction")
                .and_then(value_text)
                .unwrap_or_else(|| "up".to_owned());
            let value = object.get("value").and_then(value_text);
            Some((direction, value))
        }
        _ => None,
    }
}

fn trend_prop() -> TypedProp {
    let direction = TypedProp::new(
        "direction",
        enum_schema(&["up", "down"]),
        "\"up\" | \"down\"",
    );
    let value = TypedProp::new("value", typed_schema("number"), "number");
    TypedProp::new(
        "trend",
        object_schema(&[direction, value], false, false),
        "{ direction: \"up\" | \"down\", value: number }",
    )
}

/// Reads metric text once so `subtext` is never reused as the label and
/// rendered a second time.
fn metric_text_parts(element: &ElementNode) -> (Option<String>, String, Option<String>) {
    let mut label = text_value(&element.props, "label");
    let mut value = text_value(&element.props, "value")
        .or_else(|| text_value(&element.props, "text"))
        .unwrap_or_default();
    let subtext = text_value(&element.props, "subtext");
    // Tolerate `MetricIndicatorInline(value)` by promoting the only scalar.
    if value.is_empty() {
        if let Some(promoted) = label.take() {
            value = promoted;
        }
    }
    (label, value, subtext)
}

fn render_metric(
    element: &ElementNode,
    scope: &mut openui_gpui::RenderScope<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let inline = element.type_name.as_ref() == "MetricIndicatorInline";
    let (label, value, subtext) = metric_text_parts(element);
    let delta = text_value(&element.props, "delta");
    let mut trend = trend_of(element);
    if trend.is_none() {
        if let Some(direction) = text_value(&element.props, "trend") {
            trend = Some((direction, None));
        }
    }

    let mut column = div().flex().flex_col().gap(theme.spacing.three_xs).w_full();
    if let Some(label) = label.filter(|label| !label.is_empty()) {
        column = column.child(
            text_preset(div(), &theme.typography.label_sm())
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(label)),
        );
    }

    let mut row = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_end()
        .gap(theme.spacing.xs)
        .child(
            text_preset(div(), &theme.typography.numbers_heading_md())
                .text_color(theme.text.neutral_primary)
                .child(SharedString::from(value)),
        );

    if let Some(previous) = text_value(&element.props, "previousValue") {
        row = row.child(
            text_preset(div(), &theme.typography.numbers_sm())
                .text_color(theme.text.neutral_secondary)
                .line_through()
                .mb(px(1.0))
                .child(SharedString::from(previous)),
        );
    }

    if let Some((direction, trend_value)) = trend {
        let down = direction == "down";
        let color = if down {
            theme.text.danger_primary
        } else {
            theme.text.success_primary
        };
        let amount = delta.or(trend_value).unwrap_or_default();
        let amount = if amount.is_empty() || amount.starts_with(['+', '-']) {
            amount
        } else {
            format!("{}{amount}%", if down { "-" } else { "+" })
        };
        if !amount.is_empty() {
            row = row.child(
                text_preset(div(), &theme.typography.numbers_sm())
                    .mb(px(1.0))
                    .text_color(color)
                    .child(SharedString::from(amount)),
            );
        }
    } else if let Some(delta) = delta {
        row = row.child(
            text_preset(div(), &theme.typography.numbers_sm())
                .text_color(theme.text.neutral_secondary)
                .child(SharedString::from(delta)),
        );
    }

    if let Some(subtext) = subtext.as_ref().filter(|text| !text.is_empty()) {
        if inline {
            // Inline metrics keep subtext on the value row, exactly once.
            row = row.child(
                text_preset(div(), &theme.typography.body_sm())
                    .text_color(theme.text.neutral_secondary)
                    .child(SharedString::from(subtext.clone())),
            );
        }
    }
    column = column.child(row);
    if !inline {
        if let Some(subtext) = subtext.filter(|text| !text.is_empty()) {
            column = column.child(
                text_preset(div(), &theme.typography.body_sm())
                    .text_color(theme.text.neutral_secondary)
                    .child(SharedString::from(subtext)),
            );
        }
    }
    motion::enter(column, scope)
}

fn follow_up_entries(element: &ElementNode) -> Vec<(Option<String>, Option<Arc<ActionPlan>>)> {
    let values = props::array(&element.props, "items")
        .or_else(|| element.props.get("children").and_then(Value::as_array))
        .unwrap_or(&[]);
    values
        .iter()
        .filter_map(|value| match value {
            Value::String(text) => Some((Some(text.to_string()), None)),
            Value::Element(item) => {
                let label =
                    text_value(&item.props, "label").or_else(|| text_value(&item.props, "text"));
                Some((label, find_plan(&item.props)))
            }
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct FollowUpListState {
    focus_handles: Vec<FocusHandle>,
}

fn render_follow_up_block(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let weak = scope.weak_view();
    let interactive = !scope.streaming();
    let key = scope.node_key();
    let entries: Vec<(String, Arc<ActionPlan>)> = follow_up_entries(element)
        .into_iter()
        .filter_map(|(label, action)| {
            let label = label?;
            let plan = plan_or_continue(action, &label);
            Some((label, plan))
        })
        .collect();

    let state = scope.widget::<FollowUpListState>(cx, |_| FollowUpListState::default());
    let handles = state.update(cx, |state, cx| {
        while state.focus_handles.len() < entries.len() {
            state.focus_handles.push(cx.focus_handle());
        }
        state.focus_handles[..entries.len()].to_vec()
    });

    let mut column = div().flex().flex_col().gap(theme.spacing.two_xs).w_full();
    for (index, ((label, plan), focus_handle)) in entries.into_iter().zip(handles).enumerate() {
        column = column.child(render_follow_up_row(
            &theme,
            label,
            plan,
            interactive,
            weak.clone(),
            format!("{key}-{index}"),
            focus_handle,
            window,
        ));
    }
    motion::enter(column, scope)
}

fn continue_plan(label: &str) -> ActionPlan {
    ActionPlan {
        steps: vec![ActionStep::ContinueConversation {
            message: Value::string(label),
            context: None,
        }],
    }
}

fn find_plan(props: &PropMap) -> Option<Arc<ActionPlan>> {
    if let Some(plan) = props
        .get("action")
        .and_then(Value::as_plan)
        .filter(|plan| !plan.steps.is_empty())
    {
        return Some(Arc::clone(plan));
    }
    props.values().find_map(|value| {
        value
            .as_plan()
            .filter(|plan| !plan.steps.is_empty())
            .map(Arc::clone)
    })
}

fn plan_or_continue(plan: Option<Arc<ActionPlan>>, label: &str) -> Arc<ActionPlan> {
    match plan {
        Some(plan) if !plan.steps.is_empty() => {
            let needs_label = plan.steps.iter().any(|step| {
                matches!(
                    step,
                    ActionStep::ContinueConversation { message, context: None }
                        if message.as_str().is_none_or(|text| text.trim().is_empty())
                )
            });
            if needs_label && !label.trim().is_empty() {
                let steps = plan
                    .steps
                    .iter()
                    .map(|step| match step {
                        ActionStep::ContinueConversation {
                            message,
                            context: None,
                        } if message.as_str().is_none_or(|text| text.trim().is_empty()) => {
                            ActionStep::ContinueConversation {
                                message: Value::string(label.to_owned()),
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
        _ => Arc::new(continue_plan(label)),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_follow_up_row(
    theme: &OpenUiTheme,
    label: String,
    plan: Arc<ActionPlan>,
    interactive: bool,
    weak: gpui::WeakEntity<openui_gpui::OpenUiView>,
    key: String,
    focus_handle: FocusHandle,
    window: &Window,
) -> AnyElement {
    let context = ActionContext {
        form_name: None,
        component_type: Some("FollowUpItem".into()),
    };
    let is_focused = focus_handle.is_focused(window);
    let border_color = if is_focused && interactive {
        theme.border.info_emphasis
    } else {
        theme.border.default
    };

    let mut row = div()
        .id(SharedString::from(format!("follow-up-{key}-{label}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(theme.spacing.s)
        .w_full()
        .min_w(px(0.0))
        .px(theme.spacing.s)
        .py(theme.spacing.xs)
        .rounded(theme.radius.s)
        .border_1()
        .border_color(border_color)
        .text_size(theme.typography.size_sm)
        .text_color(theme.text.neutral_primary)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(SharedString::from(label)),
        );

    if interactive || is_focused {
        row = row.track_focus(&focus_handle.clone().tab_index(0).tab_stop(interactive));
    }

    if interactive {
        let plan_click = Arc::clone(&plan);
        let ctx_click = context.clone();
        let weak_click = weak.clone();
        let focus_down = focus_handle;
        row = row
            .cursor_pointer()
            .hover(|style| style.bg(theme.surface.highlight_strong))
            .active(|style| style.bg(theme.surface.highlight))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_down.focus(window);
                cx.stop_propagation();
            })
            .on_click(move |_event, _window, cx| {
                let _ = weak_click.update(cx, |view, cx| {
                    view.dispatch_action(plan_click.as_ref(), ctx_click.clone(), cx);
                });
            })
            .on_key_down(move |event, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space")
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.alt
                {
                    cx.stop_propagation();
                    let _ = weak.update(cx, |view, cx| {
                        view.dispatch_action(plan.as_ref(), context.clone(), cx);
                    });
                }
            });
    } else {
        row = row
            .opacity(0.6)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });
    }
    row.into_any_element()
}

struct FollowUpItemFocus {
    handle: FocusHandle,
}

fn render_follow_up_item(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let label = text_value(&element.props, "label")
        .or_else(|| text_value(&element.props, "text"))
        .unwrap_or_default();
    let plan = plan_or_continue(find_plan(&element.props), &label);
    let focus_handle = scope
        .widget::<FollowUpItemFocus>(cx, |cx| FollowUpItemFocus {
            handle: cx.focus_handle(),
        })
        .read(cx)
        .handle
        .clone();
    motion::enter_any(
        render_follow_up_row(
            &theme,
            label,
            plan,
            !scope.streaming(),
            scope.weak_view(),
            scope.node_key(),
            focus_handle,
            window,
        ),
        scope,
    )
}

#[cfg(test)]
mod tests {
    use super::{Block, Inline, parse_inline, parse_markdown};
    use openui_gpui::{ElementNode, Value};

    #[test]
    fn parses_inline_emphasis() {
        let runs = parse_inline("A **bold** and *italic* `code` [site](https://openui.com)");
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Bold(text) if text == "bold"))
        );
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Italic(text) if text == "italic"))
        );
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Code(text) if text == "code"))
        );
        assert!(
            runs.iter()
                .any(|run| matches!(run, Inline::Link { url, .. } if url == "https://openui.com"))
        );
    }

    #[test]
    fn partial_stream_is_plain_text() {
        let runs = parse_inline("half **bold and `code");
        let text: String = runs
            .iter()
            .map(|run| match run {
                Inline::Text(text)
                | Inline::Bold(text)
                | Inline::Italic(text)
                | Inline::Code(text) => text.clone(),
                Inline::Link { text, .. } => text.clone(),
            })
            .collect();
        assert!(text.contains("half"));
        assert!(text.contains("bold and"));
    }

    #[test]
    fn parses_blocks() {
        let blocks = parse_markdown(
            "# Title\n\n- one\n- two\n\n1. first\n2. second\n\n> quote\n\n```rust\nfn main() {}\n```\n\n---",
        );
        assert!(
            blocks
                .iter()
                .any(|block| matches!(block, Block::Heading(1, _)))
        );
        assert!(matches!(&blocks[1], Block::Bullets(items) if items.len() == 2));
        assert!(matches!(&blocks[2], Block::Numbers(items) if items.len() == 2));
        assert!(matches!(&blocks[3], Block::Quote(_)));
        assert!(
            matches!(&blocks[4], Block::Code { language, .. } if language.as_deref() == Some("rust"))
        );
        assert!(matches!(&blocks[5], Block::Rule));
    }

    #[test]
    fn unterminated_fence_consumes_rest() {
        let blocks = parse_markdown("```\nlet x = 1;");
        assert!(matches!(&blocks[0], Block::Code { code, .. } if code.contains("let x")));
    }

    #[test]
    fn split_inline_words_preserves_spaces_for_wrapping() {
        let chunks = super::split_inline_words("hello world  again");
        assert_eq!(chunks, vec!["hello ", "world  ", "again"]);
        assert!(super::split_inline_words("").is_empty());
    }

    #[test]
    fn markdown_link_keeps_balanced_parentheses_in_the_destination() {
        let runs = parse_inline("[Foo](https://en.wikipedia.org/wiki/Foo_(bar))");
        assert!(matches!(
            runs.as_slice(),
            [Inline::Link { text, url }]
                if text == "Foo" && url == "https://en.wikipedia.org/wiki/Foo_(bar)"
        ));
    }

    #[test]
    fn metric_subtext_is_not_reused_as_the_label() {
        let element = ElementNode::new(
            "MetricIndicatorInline",
            [
                ("value".to_owned(), Value::string("$4.82M")),
                ("subtext".to_owned(), Value::string("Quarterly revenue")),
            ]
            .into_iter()
            .collect(),
        );
        let (label, value, subtext) = super::metric_text_parts(&element);
        assert_eq!(label, None);
        assert_eq!(value, "$4.82M");
        assert_eq!(subtext.as_deref(), Some("Quarterly revenue"));
    }

    #[test]
    fn text_content_size_style_reaches_block_bodies() {
        let theme = crate::theme::OpenUiTheme::light();
        let small = super::body_style(&theme, Some("small"));
        let resolved = super::block_body_style(&theme, Some(&small));
        assert_eq!(
            resolved.font_size,
            gpui::AbsoluteLength::Pixels(theme.typography.size_sm)
        );
        assert_eq!(
            super::block_body_style(&theme, None).font_size,
            gpui::AbsoluteLength::Pixels(theme.typography.size_md)
        );
    }

    #[test]
    fn callout_error_uses_danger_palette() {
        let theme = crate::theme::OpenUiTheme::light();
        let error_colors = super::callout_colors(&theme, "error");
        let danger_colors = super::callout_colors(&theme, "danger");
        let warning_colors = super::callout_colors(&theme, "warning");
        assert_eq!(error_colors, danger_colors);
        assert_ne!(error_colors, warning_colors);
    }

    #[test]
    fn syntect_highlights_known_languages_with_valid_utf8_boundaries() {
        for theme in [
            crate::theme::OpenUiTheme::light(),
            crate::theme::OpenUiTheme::dark(),
        ] {
            for (lang, code) in [
                ("rust", "fn main() {\n    let x = \"αβγ\"; // comment\n}"),
                ("ts", "const count: number = 42;\nexport default count;"),
                ("json", "{\"ok\": true, \"items\": [1, 2, 3]}"),
            ] {
                let lines = super::highlight_code_lines(code, Some(lang), &theme);
                assert!(!lines.is_empty(), "{lang} should produce lines");
                assert!(
                    lines.iter().any(|(_, spans)| !spans.is_empty()),
                    "{lang} should produce syntax highlight spans"
                );
                for (text, spans) in lines {
                    let mut prev_end = 0;
                    for (range, _) in spans {
                        assert!(range.start >= prev_end);
                        assert!(range.start <= range.end);
                        assert!(text.is_char_boundary(range.start));
                        assert!(text.is_char_boundary(range.end));
                        prev_end = range.end;
                    }
                }
            }
        }
    }
}
