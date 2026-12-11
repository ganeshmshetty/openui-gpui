//! A small OpenAI-compatible SSE client.
//!
//! No Tokio: a `std` thread owns the blocking HTTP request and sends decoded
//! content deltas through a `std::sync::mpsc` channel. The GPUI side polls the
//! receiver on its background timer and pushes chunks into the message view.

use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use serde_json::Value;

use crate::settings::{Provider, Settings};

/// One chat message sent to the provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    /// `system`, `user`, or `assistant`.
    pub role: &'static str,
    /// Plain text content.
    pub content: String,
}

impl ChatMessage {
    /// A user message.
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user",
            content: content.into(),
        }
    }

    /// An assistant message.
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant",
            content: content.into(),
        }
    }
}

/// Events emitted by the streaming thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveEvent {
    /// A content delta.
    Chunk(String),
    /// The server sent `[DONE]` or closed cleanly.
    Done,
    /// The request or stream failed.
    Error(String),
}

/// Incremental server-sent-event line reader.
///
/// `push` accepts arbitrary UTF-8 chunks and returns the data payloads of every
/// complete event. `finish` flushes a final line without a newline.
#[derive(Default)]
pub struct SseDecoder {
    buffer: String,
    data: Vec<String>,
}

impl SseDecoder {
    /// Creates an empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one arbitrary chunk and returns complete `data:` payloads.
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.buffer.push_str(chunk);
        let mut output = Vec::new();
        while let Some(index) = self.buffer.find('\n') {
            let line = self.buffer[..index]
                .strip_suffix('\r')
                .unwrap_or(&self.buffer[..index])
                .to_owned();
            self.buffer.drain(..=index);
            self.line(&line, &mut output);
        }
        output
    }

    /// Flushes a final unterminated line.
    pub fn finish(&mut self) -> Vec<String> {
        let mut output = Vec::new();
        if !self.buffer.is_empty() {
            let line = self.buffer.trim_end_matches('\r').to_owned();
            self.buffer.clear();
            self.line(&line, &mut output);
        }
        if !self.data.is_empty() {
            output.push(self.data.join("\n"));
            self.data.clear();
        }
        output
    }

    fn line(&mut self, line: &str, output: &mut Vec<String>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                output.push(self.data.join("\n"));
                self.data.clear();
            }
            return;
        }
        let Some(payload) = line.strip_prefix("data:") else {
            return;
        };
        let payload = payload.strip_prefix(' ').unwrap_or(payload);
        if payload.is_empty() {
            return;
        }
        self.data.push(payload.to_owned());
    }
}

/// Removes a submitted secret from provider error text.
fn redact_secret(text: &str, secret: &str) -> String {
    let secret = secret.trim();
    if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, "[redacted]")
    }
}

/// Whether the selected model documents support for `effort: "none"` /
/// `reasoning_effort: "none"`.
///
/// Kept narrow on purpose: sending `none` to a model that only accepts
/// low/medium/high is a 400, so unsupported ids keep the provider default.
fn reasoning_none_supported(provider: crate::settings::Provider, model: &str) -> bool {
    let model = model.trim().to_ascii_lowercase();
    match provider {
        crate::settings::Provider::OpenUi => false,
        crate::settings::Provider::OpenRouter => {
            model.contains("gpt-5.6") || model.contains("gpt-6")
        }
        crate::settings::Provider::OpenAi
        | crate::settings::Provider::OpenCode
        | crate::settings::Provider::OpenCodeGo => {
            model.starts_with("gpt-5.6") || model == "gpt-6-luna" || model == "gpt-6-sol"
        }
    }
}

/// Extracts `choices[0].delta.content` from one SSE data payload.
pub fn extract_content(payload: &str) -> Result<Option<String>, String> {
    let value: Value =
        serde_json::from_str(payload).map_err(|error| format!("invalid SSE JSON: {error}"))?;
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("provider error");
        return Err(message.to_owned());
    }
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first());
    let Some(choice) = choice else {
        return Ok(None);
    };
    let text = choice
        .get("delta")
        .and_then(|delta| delta.get("content"))
        .and_then(Value::as_str)
        .or_else(|| {
            choice
                .get("message")
                .and_then(|message| message.get("content"))
                .and_then(Value::as_str)
        });
    Ok(text.map(str::to_owned))
}

/// Prints one stream failure to stderr with provider and HTTP status.
fn log_stream_error(provider: Provider, status: Option<u16>, message: &str) {
    match status {
        Some(status) => eprintln!(
            "openui-gpui-chat: stream error: provider={} status={status} message={message}",
            provider.label()
        ),
        None => eprintln!(
            "openui-gpui-chat: stream error: provider={} message={message}",
            provider.label()
        ),
    }
}

/// Starts the streaming request on a detached `std` thread.
pub fn spawn_stream(
    settings: Settings,
    prompt: String,
    messages: Vec<ChatMessage>,
    session: u64,
    cancel: Arc<AtomicBool>,
    sender: Sender<LiveEvent>,
) {
    let error_sender = sender.clone();
    let provider = settings.provider;
    match thread::Builder::new()
        .name("openui-chat-sse".to_owned())
        .spawn(move || stream(settings, prompt, messages, session, cancel, sender))
    {
        Ok(_) => {}
        Err(error) => {
            let message = format!("could not start streaming thread: {error}");
            log_stream_error(provider, None, &message);
            let _ = error_sender.send(LiveEvent::Error(message));
        }
    }
}

fn stream(
    settings: Settings,
    prompt: String,
    messages: Vec<ChatMessage>,
    session: u64,
    cancel: Arc<AtomicBool>,
    sender: Sender<LiveEvent>,
) {
    let provider = settings.provider;
    let mut payload = Vec::with_capacity(messages.len() + 1);
    payload.push(serde_json::json!({ "role": "system", "content": prompt }));
    for message in messages {
        payload.push(serde_json::json!({
            "role": message.role,
            "content": message.content,
        }));
    }
    let model = settings.effective_model();
    let mut body = serde_json::json!({
        "model": model,
        "messages": payload,
        "stream": true,
    });
    // Ask reasoning-capable models to answer without a thinking phase. This is
    // the biggest latency lever available to the app; actual time-to-first-token
    // is still the provider's. Model ids that do not accept "none" keep the
    // provider default.
    if reasoning_none_supported(settings.provider, &model) {
        match settings.provider {
            crate::settings::Provider::OpenRouter => {
                body["reasoning"] = serde_json::json!({ "effort": "none" });
            }
            crate::settings::Provider::OpenAi
            | crate::settings::Provider::OpenCode
            | crate::settings::Provider::OpenCodeGo => {
                body["reasoning_effort"] = serde_json::json!("none");
            }
            crate::settings::Provider::OpenUi => {}
        }
    }
    let body = match serde_json::to_vec(&body) {
        Ok(body) => body,
        Err(error) => {
            let message = format!("serialize request: {error}");
            log_stream_error(provider, None, &message);
            let _ = sender.send(LiveEvent::Error(message));
            return;
        }
    };

    // Keep 4xx/5xx responses readable so the UI can show the provider's
    // actual error (a stale key should say "Unauthorized", not "http status").
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent
        .post(&settings.chat_completions_url())
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream");
    let key = settings.effective_api_key();
    if !key.is_empty() {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    match settings.provider {
        crate::settings::Provider::OpenRouter => {
            request = request
                .header(
                    "HTTP-Referer",
                    "https://github.com/ganeshmshetty/openui-gpui",
                )
                .header("X-Title", "OpenUI GPUI Chat");
        }
        crate::settings::Provider::OpenCode | crate::settings::Provider::OpenCodeGo => {
            // Console and Go route a conversation by session; Go requires it.
            let session_id = format!("ses_openui_{:x}_{session:x}", std::process::id());
            request = request
                .header("x-opencode-session", session_id)
                .header("x-opencode-client", "openui-gpui");
        }
        crate::settings::Provider::OpenUi | crate::settings::Provider::OpenAi => {}
    }

    let response = match request.send(&body) {
        Ok(response) => response,
        Err(error) => {
            let message = format!("request failed: {error}");
            log_stream_error(provider, None, &message);
            let _ = sender.send(LiveEvent::Error(message));
            return;
        }
    };
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let mut raw = String::new();
        let _ = std::io::Read::read_to_string(&mut response.into_body().into_reader(), &mut raw);
        let detail = serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .and_then(|err| err.get("message"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .filter(|msg| !msg.trim().is_empty())
            // Providers sometimes echo part of the submitted key back in the
            // error. Never render it in the transcript.
            .map(|message| redact_secret(&message, &key));
        let hint = match status {
            401 => "Unauthorized — check the API key in Settings",
            403 => "Forbidden — this key or plan cannot use the selected model",
            404 => "Not found — check the base URL and model",
            429 => "Rate limited — wait a moment or pick another model",
            _ => "Request failed",
        };
        let message = match detail {
            Some(detail) => format!("{hint} (HTTP {status}): {detail}"),
            None => format!("{hint} (HTTP {status})"),
        };
        log_stream_error(provider, Some(status), &message);
        let _ = sender.send(LiveEvent::Error(message));
        return;
    }

    let reader = BufReader::new(response.into_body().into_reader());
    let mut decoder = SseDecoder::new();
    let mut finished = false;
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                let message = format!("stream read failed: {error}");
                log_stream_error(provider, None, &message);
                let _ = sender.send(LiveEvent::Error(message));
                return;
            }
        };
        for data in decoder.push(&format!("{line}\n")) {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            if data.trim() == "[DONE]" {
                finished = true;
                break;
            }
            match extract_content(&data) {
                Ok(Some(text)) if !text.is_empty() => {
                    if sender.send(LiveEvent::Chunk(text)).is_err() {
                        return;
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    log_stream_error(provider, None, &error);
                    let _ = sender.send(LiveEvent::Error(error));
                    return;
                }
            }
        }
        if finished {
            break;
        }
    }
    for data in decoder.finish() {
        if data.trim() == "[DONE]" {
            break;
        }
        match extract_content(&data) {
            Ok(Some(text)) if !text.is_empty() => {
                if sender.send(LiveEvent::Chunk(text)).is_err() {
                    return;
                }
            }
            Ok(_) => {}
            Err(error) => {
                log_stream_error(provider, None, &error);
                let _ = sender.send(LiveEvent::Error(error));
                return;
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let _ = sender.send(LiveEvent::Done);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_handles_split_chunks_and_comments() {
        let mut decoder = SseDecoder::new();
        let mut output = Vec::new();
        output.extend(decoder.push("event: message\n"));
        output.extend(decoder.push("data: {\"a\":"));
        output.extend(decoder.push("1}\n\n"));
        output.extend(decoder.push(": keepalive\n"));
        output.extend(decoder.push("data: [DONE]\n"));
        output.extend(decoder.finish());
        assert_eq!(output, vec!["{\"a\":1}", "[DONE]"]);
    }

    #[test]
    fn decoder_joins_multiline_data() {
        let mut decoder = SseDecoder::new();
        let output = decoder.push("data: one\ndata: two\n\n");
        assert_eq!(output, vec!["one\ntwo"]);
    }

    #[test]
    fn decoder_handles_crlf() {
        let mut decoder = SseDecoder::new();
        let output = decoder.push("data: {\"x\":2}\r\n\r\n");
        assert_eq!(output, vec!["{\"x\":2}"]);
    }

    #[test]
    fn extract_content_reads_delta() {
        let payload = r#"{"choices":[{"delta":{"content":"Hello"}}]}"#;
        assert_eq!(extract_content(payload), Ok(Some("Hello".to_owned())));
        let done = r#"{"choices":[{"delta":{}}]}"#;
        assert_eq!(extract_content(done), Ok(None));
    }

    #[test]
    fn provider_errors_never_repeat_the_api_key() {
        assert_eq!(
            redact_secret("Incorrect API key provided: sk-secret", "sk-secret"),
            "Incorrect API key provided: [redacted]"
        );
        assert_eq!(redact_secret("no secret here", ""), "no secret here");
    }

    #[test]
    fn reasoning_none_is_only_sent_to_models_that_accept_it() {
        use crate::settings::Provider;
        assert!(reasoning_none_supported(Provider::OpenAi, "gpt-5.6-luna"));
        assert!(reasoning_none_supported(Provider::OpenCodeGo, "gpt-6-luna"));
        assert!(reasoning_none_supported(
            Provider::OpenRouter,
            "openai/gpt-5.6-sol"
        ));
        assert!(!reasoning_none_supported(Provider::OpenAi, "gpt-6.2-astra"));
        assert!(!reasoning_none_supported(
            Provider::OpenCode,
            "deepseek-v4.1-flash"
        ));
        assert!(!reasoning_none_supported(
            Provider::OpenUi,
            "google/gemini-3.6-flash-free"
        ));
    }

    #[test]
    fn extract_content_reads_error() {
        let payload = r#"{"error":{"message":"bad key"}}"#;
        assert_eq!(extract_content(payload), Err("bad key".to_owned()));
    }
}
