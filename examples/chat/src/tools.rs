//! Host `ToolProvider` implementations for `openui-gpui-chat`.
//!
//! Resolves runtime `Query(...)` calls such as `search_images` so OpenUI
//! programs can discover online image URLs on demand, matching upstream
//! tool-backed image sourcing.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use openui_gpui::core::prompt::{ToolDescriptor, ToolSpec};
use openui_gpui::{OrderedJson, OrderedObject, ToolError, ToolProvider, Value};

const USER_AGENT: &str = "openui-gpui-chat/0.1 (ImageSearchTool)";

/// Shared host tool provider attached to every chat `OpenUiView`.
pub fn chat_tool_provider() -> Arc<dyn ToolProvider> {
    Arc::new(ChatToolProvider)
}

/// Prompt descriptor for the host's runtime `search_images` tool.
pub fn prompt_tools() -> Vec<ToolDescriptor> {
    let input_schema = OrderedJson::parse(
        r#"{
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Descriptive image search keywords" },
                "limit": { "type": "number", "description": "Number of images to return (1-12)" },
                "width": { "type": "number", "description": "Target image width in px" },
                "height": { "type": "number", "description": "Target image height in px" }
            },
            "required": ["query"]
        }"#,
    )
    .unwrap_or(OrderedJson::Null);
    let output_schema = OrderedJson::parse(
        r#"{
            "type": "object",
            "properties": {
                "src": { "type": "string" },
                "alt": { "type": "string" },
                "count": { "type": "number" },
                "items": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "src": { "type": "string" },
                            "alt": { "type": "string" }
                        }
                    }
                }
            }
        }"#,
    )
    .unwrap_or(OrderedJson::Null);

    vec![ToolDescriptor::Spec(Box::new(ToolSpec {
        name: "search_images".to_owned(),
        description: Some(
            "Find real online image URLs for a topic (returns { src, alt, items, count })"
                .to_owned(),
        ),
        input_schema,
        output_schema,
        annotations: None,
    }))]
}

struct ChatToolProvider;

impl ToolProvider for ChatToolProvider {
    fn call(
        &self,
        tool: &str,
        args: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, ToolError>> + Send + 'static>> {
        let tool_name = tool.to_owned();
        let slot = Arc::new(Mutex::new(ToolSlot {
            result: None,
            waker: None,
        }));
        let worker_slot = Arc::clone(&slot);

        thread::spawn(move || {
            let outcome = match tool_name.as_str() {
                "search_images" | "image_search" | "find_image" => search_images(&args),
                other => Err(ToolError::not_found(other)),
            };
            let waker = {
                let mut guard = worker_slot
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.result = Some(outcome);
                guard.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
        });

        Box::pin(ToolFuture { slot })
    }
}

struct ToolSlot {
    result: Option<Result<Value, ToolError>>,
    waker: Option<Waker>,
}

struct ToolFuture {
    slot: Arc<Mutex<ToolSlot>>,
}

impl Future for ToolFuture {
    type Output = Result<Value, ToolError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(result) = guard.result.take() {
            Poll::Ready(result)
        } else {
            guard.waker = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ImageSearchQuery {
    query: String,
    limit: usize,
    width: u32,
    height: u32,
}

fn parse_image_search_args(args: &Value) -> Result<ImageSearchQuery, ToolError> {
    let mut query = None;
    let mut limit = 4_usize;
    let mut width = 800_u32;
    let mut height = 480_u32;

    match args {
        Value::String(s) => {
            query = Some(Arc::clone(s));
        }
        Value::Array(items) => {
            if let Some(first) = items.first().and_then(Value::as_str) {
                query = Some(Arc::from(first));
            }
            if let Some(n) = items.get(1).and_then(|v| match v {
                Value::Number(n) => Some(*n),
                _ => None,
            }) {
                limit = (n.round() as usize).clamp(1, 12);
            }
        }
        Value::Object(map) => {
            for key in ["query", "q", "prompt", "alt", "topic"] {
                if let Some(s) = map.get(key).and_then(Value::as_str) {
                    query = Some(Arc::from(s));
                    break;
                }
            }
            for key in ["limit", "count"] {
                if let Some(Value::Number(n)) = map.get(key) {
                    limit = (n.round() as usize).clamp(1, 12);
                    break;
                }
            }
            if let Some(Value::Number(w)) = map.get("width") {
                width = (w.round() as u32).clamp(64, 2048);
            }
            if let Some(Value::Number(h)) = map.get("height") {
                height = (h.round() as u32).clamp(64, 2048);
            }
        }
        _ => {}
    }

    let query = query
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ToolError::failed("search_images requires a non-empty query"))?;

    Ok(ImageSearchQuery {
        query,
        limit,
        width,
        height,
    })
}

fn search_images(args: &Value) -> Result<Value, ToolError> {
    let req = parse_image_search_args(args)?;
    let mut items = fetch_wikimedia_images(&req.query, req.limit, req.width).unwrap_or_default();
    if items.len() < req.limit {
        let mut fallback = seeded_fallback_images(&req.query, req.limit, req.width, req.height);
        for item in fallback.drain(..) {
            if items.len() >= req.limit {
                break;
            }
            items.push(item);
        }
    }
    Ok(wrap_search_result(items, &req.query))
}

fn wrap_search_result(items: Vec<Value>, query: &str) -> Value {
    let first_src = items
        .first()
        .and_then(Value::as_object)
        .and_then(|o| o.get("src"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let first_alt = items
        .first()
        .and_then(Value::as_object)
        .and_then(|o| o.get("alt"))
        .and_then(Value::as_str)
        .unwrap_or(query)
        .to_owned();
    let count = items.len();

    let mut obj = OrderedObject::with_capacity(4);
    obj.insert("src", OrderedJson::String(first_src));
    obj.insert("alt", OrderedJson::String(first_alt));
    obj.insert("count", OrderedJson::Number(count as f64));
    obj.insert(
        "items",
        OrderedJson::Array(items.iter().map(Value::to_json).collect()),
    );
    Value::from_json(&OrderedJson::Object(obj))
}

fn fetch_wikimedia_images(query: &str, limit: usize, width: u32) -> Option<Vec<Value>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(Duration::from_secs(6)))
        .user_agent(USER_AGENT)
        .build()
        .into();

    let limit_str = limit.to_string();
    let width_str = width.to_string();
    let response = agent
        .get("https://commons.wikimedia.org/w/api.php")
        .query("action", "query")
        .query("generator", "search")
        .query("gsrnamespace", "6")
        .query("gsrsearch", query)
        .query("gsrlimit", &limit_str)
        .query("prop", "imageinfo")
        .query("iiprop", "url|mime|size")
        .query("iiurlwidth", &width_str)
        .query("format", "json")
        .call()
        .ok()?;

    if !response.status().is_success() {
        return None;
    }

    let body = response
        .into_body()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&body).ok()?;
    Some(parse_wikimedia_response(&parsed, query))
}

fn parse_wikimedia_response(json: &serde_json::Value, query: &str) -> Vec<Value> {
    let Some(pages) = json
        .get("query")
        .and_then(|q| q.get("pages"))
        .and_then(|p| p.as_object())
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for page in pages.values() {
        let Some(info) = page
            .get("imageinfo")
            .and_then(|arr| arr.as_array())
            .and_then(|arr| arr.first())
        else {
            continue;
        };
        let mime = info.get("mime").and_then(|m| m.as_str()).unwrap_or("");
        if !matches!(
            mime,
            "image/jpeg" | "image/png" | "image/webp" | "image/gif"
        ) {
            continue;
        }
        let Some(src) = info
            .get("thumburl")
            .or_else(|| info.get("url"))
            .and_then(|u| u.as_str())
        else {
            continue;
        };
        let title = page
            .get("title")
            .and_then(|t| t.as_str())
            .map(|t| t.strip_prefix("File:").unwrap_or(t).replace('_', " "))
            .unwrap_or_else(|| query.to_owned());

        let mut obj = OrderedObject::with_capacity(3);
        obj.insert("src", OrderedJson::String(src.to_owned()));
        obj.insert("alt", OrderedJson::String(title));
        obj.insert("source", OrderedJson::String("wikimedia".to_owned()));
        out.push(Value::from_json(&OrderedJson::Object(obj)));
    }
    out
}

fn seeded_fallback_images(query: &str, limit: usize, width: u32, height: u32) -> Vec<Value> {
    let slug: String = query
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base_seed = if slug.is_empty() { "image" } else { &slug };

    (0..limit)
        .map(|idx| {
            let src = format!("https://picsum.photos/seed/{base_seed}-{idx}/{width}/{height}");
            let mut obj = OrderedObject::with_capacity(3);
            obj.insert("src", OrderedJson::String(src));
            obj.insert("alt", OrderedJson::String(query.to_owned()));
            obj.insert("source", OrderedJson::String("picsum".to_owned()));
            Value::from_json(&OrderedJson::Object(obj))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_args_variants() {
        let obj = parse_image_search_args(&Value::from_json(
            &OrderedJson::parse(r#"{"query":"kyoto temple","limit":3}"#).expect("valid json"),
        ))
        .expect("object args");
        assert_eq!(obj.query, "kyoto temple");
        assert_eq!(obj.limit, 3);

        let arr = parse_image_search_args(&Value::Array(
            vec![
                Value::String("alpine peaks".into()),
                Value::Number(2.0),
            ]
            .into(),
        ))
        .expect("array args");
        assert_eq!(arr.query, "alpine peaks");
        assert_eq!(arr.limit, 2);

        let err = parse_image_search_args(&Value::String("   ".into()))
            .expect_err("empty query must fail");
        assert!(err.message.contains("non-empty"));
    }

    #[test]
    fn extracts_raster_images_from_wikimedia_payload() {
        let payload = serde_json::json!({
            "query": {
                "pages": {
                    "1": {
                        "title": "File:Kyoto_Pavilion.jpg",
                        "imageinfo": [{
                            "mime": "image/jpeg",
                            "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/a/a1/Kyoto.jpg/800px-Kyoto.jpg"
                        }]
                    },
                    "2": {
                        "title": "File:Document.pdf",
                        "imageinfo": [{
                            "mime": "application/pdf",
                            "url": "https://upload.wikimedia.org/example.pdf"
                        }]
                    }
                }
            }
        });
        let items = parse_wikimedia_response(&payload, "kyoto");
        assert_eq!(items.len(), 1);
        let obj = items[0].as_object().expect("item object");
        assert_eq!(
            obj.get("src").and_then(Value::as_str),
            Some("https://upload.wikimedia.org/wikipedia/commons/thumb/a/a1/Kyoto.jpg/800px-Kyoto.jpg")
        );
        assert_eq!(
            obj.get("alt").and_then(Value::as_str),
            Some("Kyoto Pavilion.jpg")
        );
    }

    #[test]
    fn seeded_fallback_builds_deterministic_urls() {
        let items = seeded_fallback_images("Alpine Cabin!", 2, 640, 360);
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0]
                .as_object()
                .and_then(|o| o.get("src"))
                .and_then(Value::as_str),
            Some("https://picsum.photos/seed/alpine-cabin-0/640/360")
        );
        assert_eq!(
            items[1]
                .as_object()
                .and_then(|o| o.get("src"))
                .and_then(Value::as_str),
            Some("https://picsum.photos/seed/alpine-cabin-1/640/360")
        );
    }
}
