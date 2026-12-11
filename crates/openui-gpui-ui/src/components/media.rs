//! Media and auxiliary components: `ImageBlock` / `Image`, `Steps` / `StepsItem`, and `Separator`.

use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, InteractiveElement, ObjectFit, SharedString,
    Window, div, img, pulsating_between, px,
};
use openui_gpui::library::OpenUiLibraryBuilder;
use openui_gpui::motion::{self, motion_preference};
use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};
use openui_gpui::{ElementNode, OrderedJson, OrderedObject, RenderScope, Value};

use crate::props;
use crate::theme::ActiveTheme;

/// Registers the media and auxiliary components.
pub fn register(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    builder
        .component_spec(image_spec("ImageBlock"), |element, scope, _window, cx| {
            render_image(element, scope, cx)
        })
        .component_spec(image_spec("Image"), |element, scope, _window, cx| {
            render_image(element, scope, cx)
        })
        .component_spec(steps_spec(), |element, scope, window, cx| {
            render_steps(element, scope, window, cx)
        })
        .component_spec(
            step_item_spec("StepsItem"),
            |_element, _scope, _window, _cx| div().into_any_element(),
        )
}

// ---------------------------------------------------------------------------
// Image
// ---------------------------------------------------------------------------

/// Resolves an image `src` string into a GPUI [`gpui::ImageSource`].
///
/// Supports `http://` and `https://` URLs (over the host `HttpClient`),
/// inline `data:image/...` URIs (base64 or UTF-8/percent-encoded SVG),
/// `file://` URIs, existing local filesystem paths, and relative asset keys
/// loaded through the host's `AssetSource`.
pub(crate) fn image_source_from_str(src: &str) -> gpui::ImageSource {
    let trimmed = src.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        gpui::ImageSource::Resource(gpui::Resource::Uri(
            SharedString::from(trimmed.to_owned()).into(),
        ))
    } else if let Some((format, bytes)) = parse_data_image_uri(trimmed) {
        gpui::ImageSource::Image(Arc::new(gpui::Image::from_bytes(format, bytes)))
    } else if let Some(path) = parse_file_uri(trimmed).filter(|path| path.exists()) {
        gpui::ImageSource::Resource(gpui::Resource::Path(Arc::from(path.as_path())))
    } else if std::path::Path::new(trimmed).exists() {
        gpui::ImageSource::Resource(gpui::Resource::Path(Arc::from(std::path::Path::new(
            trimmed,
        ))))
    } else {
        gpui::ImageSource::Resource(gpui::Resource::Embedded(SharedString::from(
            trimmed.to_owned(),
        )))
    }
}

/// Shared shimmer loading placeholder used by image components while remote
/// or large assets are fetching/decoding.
pub(crate) fn image_loading_box(
    id: SharedString,
    label: SharedString,
    bg: gpui::Hsla,
    shimmer_tint: gpui::Hsla,
    text_color: gpui::Hsla,
    text_size: gpui::Pixels,
    reduced_motion: bool,
) -> AnyElement {
    let mut box_div = div()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(bg);

    if !reduced_motion {
        let pulse = div()
            .id(id)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .with_animation(
                "openui-image-loading-pulse",
                Animation::new(Duration::from_millis(1400))
                    .repeat()
                    .with_easing(pulsating_between(0.02, 0.10)),
                move |this, opacity| {
                    let mut color = shimmer_tint;
                    color.a = opacity;
                    this.bg(color)
                },
            );
        box_div = box_div.child(pulse);
    }

    box_div
        .child(
            div()
                .max_w_full()
                .truncate()
                .px(px(8.0))
                .text_size(text_size)
                .text_color(text_color)
                .child(label),
        )
        .into_any_element()
}

fn parse_file_uri(src: &str) -> Option<std::path::PathBuf> {
    let rest = src.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let decoded = percent_decode_bytes(path_part.as_bytes());
    let path_str = String::from_utf8(decoded).ok()?;
    Some(std::path::PathBuf::from(path_str))
}

fn parse_data_image_uri(src: &str) -> Option<(gpui::ImageFormat, Vec<u8>)> {
    let rest = src.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let mut parts = meta.split(';');
    let mime = parts.next()?.trim().to_ascii_lowercase();
    let format = match mime.as_str() {
        "image/png" => gpui::ImageFormat::Png,
        "image/jpeg" | "image/jpg" => gpui::ImageFormat::Jpeg,
        "image/webp" => gpui::ImageFormat::Webp,
        "image/gif" => gpui::ImageFormat::Gif,
        "image/svg+xml" => gpui::ImageFormat::Svg,
        "image/bmp" => gpui::ImageFormat::Bmp,
        "image/tiff" => gpui::ImageFormat::Tiff,
        _ => return None,
    };
    let is_base64 = parts.any(|part| part.trim().eq_ignore_ascii_case("base64"));
    let bytes = if is_base64 {
        decode_base64(payload)?
    } else if format == gpui::ImageFormat::Svg {
        percent_decode_bytes(payload.as_bytes())
    } else {
        return None;
    };
    if bytes.is_empty() {
        return None;
    }
    Some((format, bytes))
}

fn percent_decode_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%' && i + 2 < input.len() {
            if let (Some(hi), Some(lo)) = (hex_val(input[i + 1]), hex_val(input[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(input[i]);
        i += 1;
    }
    out
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::with_capacity(input.len());
    let mut padding = 0_usize;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            padding += 1;
            continue;
        }
        if padding > 0 {
            return None;
        }
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        vals.push(val);
    }

    let rem = vals.len() % 4;
    if rem == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    let mut chunks = vals.chunks_exact(4);
    for chunk in &mut chunks {
        let n = (u32::from(chunk[0]) << 18)
            | (u32::from(chunk[1]) << 12)
            | (u32::from(chunk[2]) << 6)
            | u32::from(chunk[3]);
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
    }
    let tail = chunks.remainder();
    match tail.len() {
        2 => {
            let n = (u32::from(tail[0]) << 18) | (u32::from(tail[1]) << 12);
            out.push((n >> 16) as u8);
        }
        3 => {
            let n =
                (u32::from(tail[0]) << 18) | (u32::from(tail[1]) << 12) | (u32::from(tail[2]) << 6);
            out.push((n >> 16) as u8);
            out.push((n >> 8) as u8);
        }
        0 => {}
        _ => return None,
    }
    Some(out)
}

fn render_image(element: &ElementNode, scope: &RenderScope<'_>, cx: &mut App) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let src = props::text(&element.props, "src").unwrap_or_default();
    let alt = props::text(&element.props, "alt").unwrap_or_default();
    let width = props::number(&element.props, "width")
        .filter(|width| width.is_finite())
        .map(|width| (width as f32).clamp(4.0, 4096.0));
    let height = props::number(&element.props, "height")
        .filter(|height| height.is_finite())
        .map(|height| (height as f32).clamp(4.0, 4096.0))
        .unwrap_or(180.0);

    let mut container = div()
        .h(px(height))
        .rounded(theme.radius.m)
        .overflow_hidden()
        .border_1()
        .border_color(theme.border.default)
        .bg(theme.surface.sunk);
    container = match width {
        Some(width) => container.w(px(width)),
        None => container.w_full(),
    };

    let secondary = theme.text.neutral_secondary;
    let primary = theme.text.neutral_primary;
    let alt_text = if alt.trim().is_empty() {
        SharedString::from("Image")
    } else {
        SharedString::from(alt.clone())
    };
    let placeholder_text = alt_text.clone();
    let fallback_text = alt_text.clone();
    let placeholder = move || {
        image_placeholder(
            placeholder_text.clone(),
            format!("Could not load {fallback_text}"),
            primary,
            secondary,
        )
    };

    let image = if src.trim().is_empty() {
        container.child(placeholder()).into_any_element()
    } else {
        let node_key = format!("openui-image-{}", scope.node_key());
        let loading_id = SharedString::from(format!("{node_key}-loading"));
        let loading_alt = alt_text.clone();
        let loading_bg = theme.surface.elevated;
        let loading_tint = primary;
        let loading_size = theme.typography.size_xs;
        let reduced_motion = motion_preference(cx).is_reduced();
        let loading = move || {
            image_loading_box(
                loading_id.clone(),
                loading_alt.clone(),
                loading_bg,
                loading_tint,
                secondary,
                loading_size,
                reduced_motion,
            )
        };
        container
            .child(
                img(image_source_from_str(&src))
                    .id(SharedString::from(node_key))
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .with_loading(loading)
                    .with_fallback(placeholder),
            )
            .into_any_element()
    };
    motion::enter_any(image, scope)
}

fn image_placeholder(
    label: SharedString,
    detail: String,
    primary: gpui::Hsla,
    secondary: gpui::Hsla,
) -> AnyElement {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .px(px(12.0))
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight(560.0))
                .text_color(secondary)
                .child("IMAGE"),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(px(13.0))
                .text_color(primary)
                .child(label),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(px(11.0))
                .text_color(secondary)
                .child(detail),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Steps
// ---------------------------------------------------------------------------

struct StepItemData {
    title: SharedString,
    description: Option<String>,
    description_element: Option<Arc<ElementNode>>,
}

fn step_items(element: &ElementNode) -> Vec<StepItemData> {
    let values = props::array(&element.props, "items")
        .or_else(|| props::array(&element.props, "steps"))
        .unwrap_or(&[]);
    let mut items = Vec::new();
    for value in values {
        match value {
            Value::Element(child) if child.type_name.as_ref() == "StepsItem" => {
                let description = props::text(&child.props, "description")
                    .or_else(|| props::text(&child.props, "details"));
                let description_element = props::element(&child.props, "description")
                    .or_else(|| props::element(&child.props, "details"))
                    .cloned();
                items.push(StepItemData {
                    title: SharedString::from(props::text_or_empty(&child.props, "title")),
                    description,
                    description_element,
                });
            }
            Value::Object(object) => {
                let description_element = object
                    .get("description")
                    .or_else(|| object.get("details"))
                    .and_then(Value::as_element)
                    .cloned();
                items.push(StepItemData {
                    title: SharedString::from(
                        object
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    ),
                    description: object
                        .get("description")
                        .or_else(|| object.get("details"))
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    description_element,
                });
            }
            _ => {}
        }
    }
    items
}

fn render_steps(
    element: &ElementNode,
    scope: &mut RenderScope<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let theme = cx.openui_theme().clone();
    let items = step_items(element);
    if items.is_empty() {
        return div().into_any_element();
    }

    let border = theme.border.default;
    let connector = theme.surface.sunk;
    let circle_bg = theme.surface.elevated;
    let primary = theme.text.neutral_primary;
    let secondary = theme.text.neutral_secondary;
    let font = theme.typography.font_body.clone();
    let title_size = theme.typography.size_sm;
    let body_size = theme.typography.size_sm;
    let row_gap = theme.spacing.m;
    let last = items.len().saturating_sub(1);

    let mut rows = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let details = match (&item.description, &item.description_element) {
            (Some(text), _) if !text.is_empty() => div()
                .text_size(body_size)
                .font_family(font.clone())
                .line_height(gpui::relative(theme.typography.line_height_body))
                .text_color(secondary)
                .child(SharedString::from(text.clone()))
                .into_any_element(),
            (_, Some(nested)) => scope.render_element(
                &format!("items.{index}.description"),
                None,
                nested,
                window,
                cx,
            ),
            _ => div().into_any_element(),
        };

        let connector_line = div().w(px(1.0)).flex_1().bg(connector).into_any_element();
        let number = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.0))
            .rounded(theme.radius.full)
            .border_1()
            .border_color(border)
            .bg(circle_bg)
            .text_size(px(12.0))
            .font_family(font.clone())
            .text_color(secondary)
            .child(SharedString::from((index + 1).to_string()));

        let left = div()
            .flex()
            .flex_none()
            .flex_col()
            .items_center()
            .w(px(24.0))
            .child(number)
            .children(if index == last {
                Vec::new()
            } else {
                vec![connector_line]
            });

        let mut content = div()
            .flex()
            .flex_1()
            .min_w(px(0.0))
            .flex_col()
            .gap(px(2.0))
            .pt(px(2.0))
            .text_size(title_size)
            .font_family(font.clone())
            .text_color(secondary)
            .child(
                div()
                    .font_weight(gpui::FontWeight(560.0))
                    .text_color(primary)
                    .line_height(gpui::relative(theme.typography.line_height_label))
                    .child(item.title.clone()),
            )
            .child(details);
        if index != last {
            content = content.pb(theme.spacing.l);
        }

        rows.push(
            div()
                .flex()
                .gap(row_gap)
                .w_full()
                .child(left)
                .child(content)
                .into_any_element(),
        );
    }

    motion::enter(div().flex().flex_col().w_full().children(rows), scope)
}

// ---------------------------------------------------------------------------
// Specs
// ---------------------------------------------------------------------------

fn image_spec(name: &str) -> ComponentSpec {
    let mut width = optional(TypedProp::new("width", typed_schema("number"), "number"));
    width.description = Some("Rendered width in logical pixels".to_owned());
    let mut height = optional(TypedProp::new("height", typed_schema("number"), "number"));
    height.description = Some("Rendered height in logical pixels".to_owned());
    let mut src = TypedProp::new("src", typed_schema("string"), "string");
    src.description = Some("Image URL or local resource path".to_owned());
    let mut alt = TypedProp::new("alt", typed_schema("string"), "string");
    alt.description = Some("Alt text used while loading and on failure".to_owned());

    // Upstream `Image` is `alt` required with an optional `src`; `ImageBlock`
    // is the reverse (`src` required, `alt` optional).
    let props = if name == "Image" {
        vec![alt, optional(src), width, height]
    } else {
        vec![src, optional(alt), width, height]
    };
    ComponentSpec::new(
        name,
        Some(format!(
            "{name} with alt text, optional size, and a graceful fallback"
        )),
        props,
    )
}

fn steps_spec() -> ComponentSpec {
    let mut items = TypedProp::new("items", array_of(ref_schema("StepsItem")), "StepsItem[]");
    items.description = Some("Vertical steps in order".to_owned());
    ComponentSpec::new(
        "Steps",
        Some("Numbered step-by-step guide".to_owned()),
        vec![items],
    )
}

fn step_item_spec(name: &str) -> ComponentSpec {
    let mut title = TypedProp::new("title", typed_schema("string"), "string");
    title.description = Some("Step title".to_owned());
    let mut details = TypedProp::new("details", typed_schema("string"), "string");
    details.description = Some("Supporting step text".to_owned());
    ComponentSpec::new(
        name,
        Some("Title and details for one step".to_owned()),
        vec![title, details],
    )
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ImageFormat, ImageSource, Resource};

    #[test]
    fn resolves_http_and_embedded_sources() {
        match image_source_from_str("  https://example.com/photo.jpg ") {
            ImageSource::Resource(Resource::Uri(uri)) => {
                assert_eq!(uri.as_ref(), "https://example.com/photo.jpg");
            }
            _ => panic!("expected Resource::Uri for https URL"),
        }
        match image_source_from_str("alpine.png") {
            ImageSource::Resource(Resource::Embedded(key)) => {
                assert_eq!(key.as_ref(), "alpine.png");
            }
            _ => panic!("expected Resource::Embedded for non-existent relative asset"),
        }
    }

    #[test]
    fn resolves_base64_and_svg_data_uris() {
        let png_b64 = "data:image/png;base64,iVBORw0KGgo=";
        match image_source_from_str(png_b64) {
            ImageSource::Image(img) => {
                assert_eq!(img.format(), ImageFormat::Png);
                assert_eq!(img.bytes(), b"\x89PNG\r\n\x1a\n");
            }
            _ => panic!("expected ImageSource::Image for png data URI"),
        }

        let svg_uri = "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%3C%2Fsvg%3E";
        match image_source_from_str(svg_uri) {
            ImageSource::Image(img) => {
                assert_eq!(img.format(), ImageFormat::Svg);
                assert_eq!(
                    std::str::from_utf8(img.bytes()).expect("utf8 svg"),
                    "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"
                );
            }
            _ => panic!("expected ImageSource::Image for svg data URI"),
        }
    }

    #[test]
    fn resolves_file_uri_for_existing_path() {
        let cargo_toml = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let uri = format!(
            "file://{}",
            cargo_toml.to_str().expect("utf8 path")
        );
        match image_source_from_str(&uri) {
            ImageSource::Resource(Resource::Path(path)) => {
                assert_eq!(path.as_ref(), cargo_toml.as_path());
            }
            _ => panic!("expected Resource::Path for file:// URI"),
        }
    }
}
