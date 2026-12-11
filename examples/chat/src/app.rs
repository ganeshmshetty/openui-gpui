//! The chat application: timeline, web-inspired pill composer, demo replay,
//! live SSE with multi-turn context and settings.

use std::cell::Cell;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Context, Entity, Focusable, Hsla, MouseButton,
    MouseDownEvent, PathBuilder, Render, ScrollHandle, SharedString, Task, Window, actions, canvas,
    div, linear_color_stop, linear_gradient, point, px,
};
use openui_gpui::core::message::{ParseMessageOptions, parse_message};
use openui_gpui::library::OpenUiLibrary;
use openui_gpui::motion::{ease_in_out_cubic, motion_preference};
use openui_gpui::{OpenUiEvent, OpenUiView, Value};
use openui_gpui_ui::{ActiveTheme, OpenUiTheme, ThemeMode, shimmer_text};

use crate::composer::ComposerInput;
use crate::demo::{self, Scenario, Speed};
use crate::settings::{Provider, Settings};
use crate::sse::{self, ChatMessage, LiveEvent};

actions!(openui_chat, [NewChat, CloseSettings, Quit]);

const COLUMN: f32 = 760.0;
const EDIT_CONFIRMATION: &str = r#"root = Card([note])
note = Callout("success", "Updated in place", "The previous response was patched with the edit. Toggle Edit off to keep the conversation going.")"#;
const EDITING: &str = r#"root = Card([note])
note = Callout("info", "Editing in place", "Streaming a patch for the previous response…")"#;
const EDIT_UNAVAILABLE: &str = r#"root = Card([note])
note = Callout("info", "Nothing to edit yet", "Edit mode patches the last rendered response. Start one of the examples first, then try again.")"#;

/// One message in the active conversation.
struct Message {
    id: u64,
    role: Role,
    text: String,
    view: Option<Entity<OpenUiView>>,
    state_json: String,
    streaming: bool,
    error: Option<String>,
    notice: bool,
    /// Render diagnostics have already been printed to stderr.
    logged_diagnostics: Cell<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    User,
    Assistant,
}

struct Thread {
    id: u64,
    title: String,
    messages: Vec<Message>,
    scenario: Option<&'static Scenario>,
}

enum ActiveStream {
    Demo {
        thread_id: u64,
        message_id: u64,
        chunks: VecDeque<String>,
    },
    Live {
        thread_id: u64,
        message_id: u64,
    },
    LiveEdit {
        thread_id: u64,
        target_id: u64,
        confirmation_id: u64,
        buffer: String,
    },
}

/// The root view.
pub struct ChatApp {
    library: Arc<OpenUiLibrary>,
    composer: Entity<ComposerInput>,
    base_input: Entity<ComposerInput>,
    model_input: Entity<ComposerInput>,
    key_input: Entity<ComposerInput>,
    settings: Settings,
    draft_provider: Provider,
    settings_open: bool,
    settings_error: Option<String>,
    thread: Thread,
    next_thread_id: u64,
    next_message_id: u64,
    timeline: ScrollHandle,
    edit_mode: bool,
    theme_mode: ThemeMode,
    was_composer_empty: bool,
    send_ready_gen: u64,
    stream: Option<ActiveStream>,
    stream_task: Option<Task<()>>,
    stream_cancel: Option<Arc<AtomicBool>>,
    live_rx: Option<Receiver<LiveEvent>>,
}

impl ChatApp {
    /// Creates the app with a fresh empty conversation.
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let library = crate::library::build();
        let settings = Settings::load();
        let theme_mode = cx
            .try_global::<OpenUiTheme>()
            .map(|theme| theme.mode)
            .unwrap_or(ThemeMode::Light);

        let weak = cx.weak_entity();
        let composer = cx.new(|cx| {
            let mut input = ComposerInput::new(cx, "Ask anything…");
            input.set_id("composer-main");
            let weak = weak.clone();
            input.set_on_submit(move |text, window, cx| {
                weak.update(cx, |app, cx| app.submit_composer(text, window, cx))
                    .ok();
            });
            input
        });

        let provider = settings.provider;
        let weak_base = cx.weak_entity();
        let base_input = cx.new(|cx| {
            let mut input = ComposerInput::new(cx, provider.default_base_url());
            input.set_id("settings-base");
            input.set_single_line(true);
            input.set_on_submit(move |_, window, cx| {
                weak_base
                    .update(cx, |app, cx| app.save_settings(window, cx))
                    .ok();
            });
            input
        });
        let weak_model = cx.weak_entity();
        let model_input = cx.new(|cx| {
            let mut input = ComposerInput::new(cx, provider.default_model());
            input.set_id("settings-model");
            input.set_single_line(true);
            input.set_on_submit(move |_, window, cx| {
                weak_model
                    .update(cx, |app, cx| app.save_settings(window, cx))
                    .ok();
            });
            input
        });
        let weak_key = cx.weak_entity();
        let key_input = cx.new(|cx| {
            let mut input = ComposerInput::new(cx, provider.key_placeholder());
            input.set_id("settings-key");
            input.set_single_line(true);
            input.set_secure(true);
            input.set_on_submit(move |_, window, cx| {
                weak_key
                    .update(cx, |app, cx| app.save_settings(window, cx))
                    .ok();
            });
            input
        });

        cx.observe_global::<OpenUiTheme>(|_app, cx| cx.notify())
            .detach();

        let mut app = Self {
            library,
            composer,
            base_input,
            model_input,
            key_input,
            settings,
            draft_provider: provider,
            settings_open: false,
            settings_error: None,
            thread: Thread {
                id: 1,
                title: "New chat".to_owned(),
                messages: Vec::new(),
                scenario: None,
            },
            next_thread_id: 2,
            next_message_id: 1,
            timeline: ScrollHandle::new(),
            edit_mode: false,
            theme_mode,
            was_composer_empty: true,
            send_ready_gen: 0,
            stream: None,
            stream_task: None,
            stream_cancel: None,
            live_rx: None,
        };
        if let Ok(name) = std::env::var("OPENUI_CHAT_EXAMPLE") {
            if let Some(scenario) = Scenario::by_name(&name) {
                app.start_scenario(scenario, cx);
            }
        }
        if std::env::var("OPENUI_CHAT_SETTINGS").is_ok() {
            app.open_settings(window, cx);
        }
        app
    }

    // ── Active thread helpers ───────────────────────────────────────────────

    fn message_index(&self, thread_id: u64, message_id: u64) -> Option<usize> {
        if self.thread.id != thread_id {
            return None;
        }
        self.thread
            .messages
            .iter()
            .position(|message| message.id == message_id)
    }

    fn is_streaming(&self) -> bool {
        self.stream.is_some()
    }

    fn is_live(&self) -> bool {
        self.settings.is_live()
    }

    fn has_rendered_assistant(&self) -> bool {
        self.thread.messages.iter().rev().any(|message| {
            message.role == Role::Assistant && message.view.is_some() && !message.notice
        })
    }

    fn last_assistant(&self) -> Option<&Message> {
        self.thread.messages.iter().rev().find(|message| {
            message.role == Role::Assistant && message.view.is_some() && !message.notice
        })
    }

    fn ensure_title(&mut self, text: &str) {
        if self.thread.title == "New chat" {
            let first = text.lines().next().unwrap_or(text);
            let mut title = first.trim().chars().take(44).collect::<String>();
            if first.trim().chars().count() > 44 {
                title.push('…');
            }
            if !title.is_empty() {
                self.thread.title = title;
            }
        }
    }

    fn append_user(&mut self, text: &str, cx: &mut Context<'_, Self>) -> u64 {
        self.ensure_title(text);
        let id = self.next_message_id;
        self.next_message_id += 1;
        self.thread.messages.push(Message {
            id,
            role: Role::User,
            text: text.to_owned(),
            view: None,
            state_json: String::new(),
            streaming: false,
            error: None,
            notice: false,
            logged_diagnostics: Cell::new(false),
        });
        self.timeline.scroll_to_bottom();
        cx.notify();
        id
    }

    fn append_assistant(
        &mut self,
        source: &str,
        streaming: bool,
        cx: &mut Context<'_, Self>,
    ) -> u64 {
        let thread_id = self.thread.id;
        let id = self.next_message_id;
        self.next_message_id += 1;
        let library = Arc::clone(&self.library);
        let view = cx.new(|cx| OpenUiView::new(library, cx));
        let weak = cx.weak_entity();
        view.update(cx, |view, cx| {
            view.set_tool_provider_arc(crate::tools::chat_tool_provider());
            view.set_on_event(move |event, app| {
                // Events are emitted while the view is still being updated.
                // Defer the host handling to avoid re-entering the view (for
                // example when building live history reads its state).
                let event = event.clone();
                let weak = weak.clone();
                app.defer(move |app| {
                    let Some(chat) = weak.upgrade() else {
                        return;
                    };
                    chat.update(app, |chat, cx| {
                        chat.on_view_event(thread_id, id, &event, cx);
                    });
                });
            });
            // The chat shows its own "Thinking…" shimmer; the framework caret
            // reads as a stray "I" under streamed content.
            view.set_streaming_caret(false, cx);
        });
        if streaming {
            view.update(cx, |view, cx| view.set_source("", true, cx));
        } else {
            view.update(cx, |view, cx| view.set_source(source, false, cx));
        }
        let state_json = view.read(cx).state_json();
        self.thread.messages.push(Message {
            id,
            role: Role::Assistant,
            text: if streaming {
                String::new()
            } else {
                source.to_owned()
            },
            view: Some(view),
            state_json,
            streaming,
            error: None,
            notice: false,
            logged_diagnostics: Cell::new(false),
        });
        self.timeline.scroll_to_bottom();
        cx.notify();
        id
    }

    fn append_static_assistant(&mut self, source: &str, cx: &mut Context<'_, Self>) -> u64 {
        let id = self.append_assistant(source, false, cx);
        if let Some(message) = self
            .thread
            .messages
            .iter_mut()
            .find(|message| message.id == id)
        {
            message.notice = true;
        }
        id
    }

    // ── Streaming ───────────────────────────────────────────────────────────

    fn spawn_pump(&mut self, interval: Duration, cx: &mut Context<'_, Self>) {
        let tick = interval.max(Duration::from_millis(4));
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(tick).await;
                let keep = this.update(cx, |app, cx| app.pump(cx)).unwrap_or(false);
                if !keep {
                    break;
                }
            }
        });
        self.stream_task = Some(task);
    }

    fn pump(&mut self, cx: &mut Context<'_, Self>) -> bool {
        enum Kind {
            Demo,
            Live,
            Edit,
        }
        let kind = match self.stream.as_ref() {
            Some(ActiveStream::Demo { .. }) => Kind::Demo,
            Some(ActiveStream::Live { .. }) => Kind::Live,
            Some(ActiveStream::LiveEdit { .. }) => Kind::Edit,
            None => return false,
        };
        match kind {
            Kind::Demo => {
                let (thread_id, message_id) = match self.stream.as_ref() {
                    Some(ActiveStream::Demo {
                        thread_id,
                        message_id,
                        ..
                    }) => (*thread_id, *message_id),
                    _ => return false,
                };
                let next = match self.stream.as_mut() {
                    Some(ActiveStream::Demo { chunks, .. }) => chunks.pop_front(),
                    _ => None,
                };
                let Some(chunk) = next else {
                    self.finish_message(thread_id, message_id, cx);
                    self.stream = None;
                    cx.notify();
                    return false;
                };
                self.push_chunk(thread_id, message_id, &chunk, cx);
                true
            }
            Kind::Live => {
                let (thread_id, message_id) = match self.stream.as_ref() {
                    Some(ActiveStream::Live {
                        thread_id,
                        message_id,
                    }) => (*thread_id, *message_id),
                    _ => return false,
                };
                self.pump_live(thread_id, message_id, cx)
            }
            Kind::Edit => {
                let (thread_id, target_id, confirmation_id) = match self.stream.as_ref() {
                    Some(ActiveStream::LiveEdit {
                        thread_id,
                        target_id,
                        confirmation_id,
                        ..
                    }) => (*thread_id, *target_id, *confirmation_id),
                    _ => return false,
                };
                self.pump_live_edit(thread_id, target_id, confirmation_id, cx)
            }
        }
    }

    fn push_chunk(
        &mut self,
        thread_id: u64,
        message_id: u64,
        chunk: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let at_bottom = self.at_bottom();
        let Some(message) = self.message_index(thread_id, message_id) else {
            return;
        };
        let view = self.thread.messages[message].view.clone();
        self.thread.messages[message].text.push_str(chunk);
        if let Some(view) = view {
            view.update(cx, |view, cx| view.push_chunk(chunk, cx));
        }
        if at_bottom {
            self.timeline.scroll_to_bottom();
        }
        cx.notify();
    }

    fn finish_message(&mut self, thread_id: u64, message_id: u64, cx: &mut Context<'_, Self>) {
        let Some(message) = self.message_index(thread_id, message_id) else {
            return;
        };
        let view = self.thread.messages[message].view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.finish_stream(cx));
            let json = view.read(cx).state_json();
            self.thread.messages[message].state_json = json;
        }
        self.thread.messages[message].streaming = false;
        cx.notify();
    }

    fn start_demo_stream(
        &mut self,
        thread_id: u64,
        message_id: u64,
        source: &str,
        cx: &mut Context<'_, Self>,
    ) {
        let chunks = demo::split_chunks(source);
        self.stream = Some(ActiveStream::Demo {
            thread_id,
            message_id,
            chunks: chunks.into(),
        });
        self.spawn_pump(Speed::Normal.chunk_delay(), cx);
        cx.notify();
    }

    fn last_rendered_assistant(&self) -> Option<(u64, String)> {
        self.last_assistant()
            .map(|message| (message.id, message.text.clone()))
    }

    fn demo_edit_target(&self, patch: &str) -> Option<(u64, String)> {
        let statement = patch
            .lines()
            .find_map(|line| line.split_once('=').map(|(name, _)| name.trim()))
            .unwrap_or_default();
        let starts = |text: &str, name: &str| {
            text.lines().any(|line| {
                line.strip_prefix(name)
                    .is_some_and(|rest| rest.trim_start().starts_with('='))
            })
        };
        self.thread
            .messages
            .iter()
            .filter(|message| {
                message.role == Role::Assistant && message.view.is_some() && !message.notice
            })
            .find(|message| starts(&strip_markers(&message.text), statement))
            .or_else(|| self.last_assistant())
            .map(|message| (message.id, message.text.clone()))
    }

    fn at_bottom(&self) -> bool {
        let offset = self.timeline.offset().y;
        let max = self.timeline.max_offset().height;
        max <= px(1.) || (max + offset).abs() < px(24.)
    }

    // ── Sending ─────────────────────────────────────────────────────────────

    fn submit_composer(&mut self, text: String, _window: &mut Window, cx: &mut Context<'_, Self>) {
        let text = text.trim().to_owned();
        if text.is_empty() || self.is_streaming() {
            return;
        }
        self.send_text(text, cx);
    }

    fn send_text(&mut self, text: String, cx: &mut Context<'_, Self>) {
        if self.is_live() {
            self.send_live(text, cx);
            return;
        }
        if self.edit_mode && self.has_rendered_assistant() {
            self.apply_demo_edit(text, cx);
            return;
        }
        let scenario = self.thread.scenario;
        if let Some(follow_up) = scenario.and_then(|scenario| scenario.follow_up_for(&text)) {
            let trigger = follow_up.trigger;
            self.start_follow_up(trigger, None, cx);
            return;
        }
        if let Some(scenario) = Scenario::by_name(&text) {
            self.thread.scenario = Some(scenario);
            if self.thread.title == "New chat" {
                self.thread.title = scenario.title.to_owned();
            }
            self.append_user(&text, cx);
            let message = self.append_assistant("", true, cx);
            let thread_id = self.thread.id;
            self.start_demo_stream(thread_id, message, scenario.source, cx);
            return;
        }
        self.append_user(&text, cx);
        let message = self.append_assistant("", true, cx);
        let thread_id = self.thread.id;
        self.start_demo_stream(thread_id, message, demo::FALLBACK, cx);
    }

    fn start_scenario(&mut self, scenario: &'static Scenario, cx: &mut Context<'_, Self>) {
        self.stop_streaming(cx);
        if !self.thread.messages.is_empty() {
            let id = self.next_thread_id;
            self.next_thread_id += 1;
            self.thread = Thread {
                id,
                title: scenario.title.to_owned(),
                messages: Vec::new(),
                scenario: Some(scenario),
            };
        } else {
            self.thread.scenario = Some(scenario);
            self.thread.title = scenario.title.to_owned();
        }
        self.edit_mode = false;
        if self.is_live() {
            self.send_live(scenario.prompt.to_owned(), cx);
            return;
        }
        self.append_user(scenario.prompt, cx);
        let message = self.append_assistant("", true, cx);
        let thread_id = self.thread.id;
        self.start_demo_stream(thread_id, message, scenario.source, cx);
    }

    fn start_follow_up(
        &mut self,
        trigger: &str,
        form_state: Option<Value>,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(scenario) = self.thread.scenario else {
            return;
        };
        let Some(follow_up) = scenario
            .followups
            .iter()
            .find(|follow| follow.trigger == trigger)
        else {
            return;
        };
        self.append_user(follow_up.user_text, cx);
        let source = if trigger == "plan the team offsite" {
            form_state
                .as_ref()
                .map(demo::offsite_summary)
                .unwrap_or_else(|| follow_up.source.to_owned())
        } else {
            follow_up.source.to_owned()
        };
        let message = self.append_assistant("", true, cx);
        let thread_id = self.thread.id;
        self.start_demo_stream(thread_id, message, &source, cx);
    }

    fn apply_demo_edit(&mut self, text: String, cx: &mut Context<'_, Self>) {
        let scenario = self.thread.scenario;
        let Some(patch) = scenario.map(|scenario| scenario.edit_patch) else {
            self.append_user(&text, cx);
            self.append_static_assistant(EDIT_UNAVAILABLE, cx);
            return;
        };
        let Some((target_id, current)) = self.demo_edit_target(patch) else {
            return;
        };
        self.append_user(&text, cx);
        let merged =
            openui_gpui::core::merge::merge_statements(&strip_markers(&current), patch).text;
        let Some(message) = self.message_index(self.thread.id, target_id) else {
            return;
        };
        let view = self.thread.messages[message].view.clone();
        if let Some(view) = view {
            view.update(cx, |view, cx| view.apply_edit(patch, cx));
            let json = view.read(cx).state_json();
            self.thread.messages[message].state_json = json;
        }
        self.thread.messages[message].text = merged;
        self.append_static_assistant(EDIT_CONFIRMATION, cx);
        cx.notify();
    }

    // ── Live streaming & multi-turn context ─────────────────────────────────

    fn history(&self, cx: &App) -> Vec<ChatMessage> {
        let entries = self
            .thread
            .messages
            .iter()
            .map(|message| {
                let live_state = message
                    .view
                    .as_ref()
                    .map(|view| view.read(cx).state_json())
                    .unwrap_or_else(|| message.state_json.clone());
                HistoryEntry {
                    role: message.role,
                    text: &message.text,
                    state_json: live_state,
                    notice: message.notice,
                    streaming: message.streaming,
                    has_error: message.error.is_some(),
                }
            })
            .collect::<Vec<_>>();
        build_history(&entries)
    }

    fn send_live(&mut self, text: String, cx: &mut Context<'_, Self>) {
        let edit = self.edit_mode && self.has_rendered_assistant();
        let target = if edit {
            self.last_rendered_assistant().map(|(id, _)| id)
        } else {
            None
        };
        self.append_user(&text, cx);
        let mut history = self.history(cx);
        if edit {
            if let Some(target) = target {
                if let Some(message) = self
                    .thread
                    .messages
                    .iter()
                    .find(|message| message.id == target)
                {
                    if let Some(last) = history.last_mut() {
                        if last.role == "user" {
                            last.content = format!(
                                "Current program (edit mode):\n```openui\n{}\n```\n\nRequested change:\n{}",
                                strip_markers(&message.text),
                                text
                            );
                        }
                    }
                }
            }
        }
        let confirmation = if edit {
            Some(self.append_assistant(EDITING, false, cx))
        } else {
            None
        };
        let assistant = if edit {
            None
        } else {
            Some(self.append_assistant("", true, cx))
        };
        self.start_live_request(history, edit, target, confirmation, assistant, cx);
    }

    fn continue_live(
        &mut self,
        text: String,
        form_state: Option<Value>,
        cx: &mut Context<'_, Self>,
    ) {
        self.stop_streaming(cx);
        let text = if let Some(state) = form_state {
            format!(
                "{text}\n\nForm submission (JSON):\n{}",
                state.to_json().to_json_string()
            )
        } else {
            text
        };
        self.send_live(text, cx);
    }

    fn start_live_request(
        &mut self,
        history: Vec<ChatMessage>,
        edit: bool,
        target: Option<u64>,
        confirmation: Option<u64>,
        assistant: Option<u64>,
        cx: &mut Context<'_, Self>,
    ) {
        let mut options = openui_gpui_ui::chat_prompt_options(edit);
        options.tools = Some(crate::tools::prompt_tools());
        options.tool_examples.push(
            r#"Example — Dynamic online images with Query("search_images"):
root = Card([header, hero, gallery])
header = CardHeader("Kyoto Landmarks", "Fetched live with search_images")
q = Query("search_images", { query: "kyoto temple pavilion", limit: 3 }, { src: "", alt: "Kyoto pavilion", items: [] })
hero = ImageBlock(q.src, q.alt)
gallery = ImageGallery(q.items)"#
                .to_owned(),
        );
        options.additional_rules.push(
            "When illustrating real places or topics with images, prefer Query(\"search_images\", { query: \"<keywords>\", limit: 3 }, { src: \"\", alt: \"\", items: [] }) or https://picsum.photos/seed/<keyword>/800/480 — never guess unverified image URLs."
                .to_owned(),
        );
        let prompt = self.library.prompt(&options);
        let (sender, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        sse::spawn_stream(
            self.settings.clone(),
            prompt,
            history,
            self.thread.id,
            Arc::clone(&cancel),
            sender,
        );
        self.live_rx = Some(receiver);
        self.stream_cancel = Some(cancel);
        let thread_id = self.thread.id;
        self.stream = if edit {
            Some(ActiveStream::LiveEdit {
                thread_id,
                target_id: target.unwrap_or_default(),
                confirmation_id: confirmation.unwrap_or_default(),
                buffer: String::new(),
            })
        } else {
            Some(ActiveStream::Live {
                thread_id,
                message_id: assistant.unwrap_or_default(),
            })
        };
        self.spawn_pump(Duration::from_millis(16), cx);
        cx.notify();
    }

    fn pump_live(&mut self, thread_id: u64, message_id: u64, cx: &mut Context<'_, Self>) -> bool {
        for _ in 0..128 {
            let event = match self.live_rx.as_ref() {
                Some(receiver) => receiver.try_recv(),
                None => {
                    self.finish_message(thread_id, message_id, cx);
                    self.stream = None;
                    return false;
                }
            };
            match event {
                Ok(LiveEvent::Chunk(chunk)) => {
                    self.push_chunk(thread_id, message_id, &chunk, cx);
                }
                Ok(LiveEvent::Done) => {
                    self.finish_message(thread_id, message_id, cx);
                    self.stream = None;
                    self.live_rx = None;
                    self.stream_cancel = None;
                    cx.notify();
                    return false;
                }
                Ok(LiveEvent::Error(error)) => {
                    eprintln!("openui-gpui-chat: stream error: {error}");
                    if let Some(message) = self.message_index(thread_id, message_id) {
                        self.thread.messages[message].error = Some(error);
                    }
                    self.finish_message(thread_id, message_id, cx);
                    self.stream = None;
                    self.live_rx = None;
                    self.stream_cancel = None;
                    cx.notify();
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.finish_message(thread_id, message_id, cx);
                    self.stream = None;
                    self.live_rx = None;
                    self.stream_cancel = None;
                    cx.notify();
                    return false;
                }
            }
        }
        true
    }

    fn pump_live_edit(
        &mut self,
        thread_id: u64,
        target_id: u64,
        confirmation_id: u64,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        for _ in 0..128 {
            let event = match self.live_rx.as_ref() {
                Some(receiver) => receiver.try_recv(),
                None => {
                    self.stream = None;
                    return false;
                }
            };
            match event {
                Ok(LiveEvent::Chunk(chunk)) => {
                    let (thread_id_for_text, confirmation_for_text, text) =
                        match self.stream.as_mut() {
                            Some(ActiveStream::LiveEdit {
                                thread_id,
                                confirmation_id,
                                buffer,
                                ..
                            }) => {
                                buffer.push_str(&chunk);
                                (*thread_id, *confirmation_id, buffer.clone())
                            }
                            _ => (thread_id, confirmation_id, String::new()),
                        };
                    if let Some(message) =
                        self.message_index(thread_id_for_text, confirmation_for_text)
                    {
                        self.thread.messages[message].text = text;
                    }
                    cx.notify();
                }
                Ok(LiveEvent::Done) => {
                    let patch = match self.stream.as_ref() {
                        Some(ActiveStream::LiveEdit { buffer, .. }) => buffer.clone(),
                        _ => String::new(),
                    };
                    self.apply_live_patch(thread_id, target_id, confirmation_id, &patch, None, cx);
                    self.stream = None;
                    self.live_rx = None;
                    self.stream_cancel = None;
                    cx.notify();
                    return false;
                }
                Ok(LiveEvent::Error(error)) => {
                    self.apply_live_patch(
                        thread_id,
                        target_id,
                        confirmation_id,
                        "",
                        Some(error),
                        cx,
                    );
                    self.stream = None;
                    self.live_rx = None;
                    self.stream_cancel = None;
                    cx.notify();
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.apply_live_patch(
                        thread_id,
                        target_id,
                        confirmation_id,
                        "",
                        Some("the stream closed unexpectedly".to_owned()),
                        cx,
                    );
                    self.stream = None;
                    self.live_rx = None;
                    self.stream_cancel = None;
                    cx.notify();
                    return false;
                }
            }
        }
        true
    }

    fn apply_live_patch(
        &mut self,
        thread_id: u64,
        target_id: u64,
        confirmation_id: u64,
        patch: &str,
        error: Option<String>,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(message) = self.message_index(thread_id, target_id) {
            if !patch.trim().is_empty() {
                let current = self.thread.messages[message].text.clone();
                let merged =
                    openui_gpui::core::merge::merge_statements(&strip_markers(&current), patch)
                        .text;
                let view = self.thread.messages[message].view.clone();
                if let Some(view) = view {
                    view.update(cx, |view, cx| view.apply_edit(patch, cx));
                    let json = view.read(cx).state_json();
                    self.thread.messages[message].state_json = json;
                }
                self.thread.messages[message].text = merged;
            }
        }
        if let Some(message) = self.message_index(thread_id, confirmation_id) {
            if let Some(error) = error {
                eprintln!("openui-gpui-chat: stream error: {error}");
                self.thread.messages[message].error = Some(error);
            }
            let view = self.thread.messages[message].view.clone();
            if let Some(view) = view {
                view.update(cx, |view, cx| view.set_source(EDIT_CONFIRMATION, false, cx));
                let json = view.read(cx).state_json();
                self.thread.messages[message].state_json = json;
            }
            self.thread.messages[message].streaming = false;
            self.thread.messages[message].text = EDIT_CONFIRMATION.to_owned();
            self.thread.messages[message].notice = true;
        }
    }

    fn stop_streaming(&mut self, cx: &mut Context<'_, Self>) {
        let stream = self.stream.take();
        if let Some(cancel) = self.stream_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.stream_task = None;
        self.live_rx = None;
        match stream {
            Some(ActiveStream::Demo {
                thread_id,
                message_id,
                ..
            })
            | Some(ActiveStream::Live {
                thread_id,
                message_id,
            }) => {
                self.finish_message(thread_id, message_id, cx);
            }
            Some(ActiveStream::LiveEdit {
                thread_id,
                confirmation_id,
                ..
            }) => {
                if let Some(message) = self.message_index(thread_id, confirmation_id) {
                    let view = self.thread.messages[message].view.clone();
                    if let Some(view) = view.as_ref() {
                        view.update(cx, |view, cx| view.set_source(EDIT_CONFIRMATION, false, cx));
                    }
                    let json = view
                        .map(|view| view.read(cx).state_json())
                        .unwrap_or_default();
                    self.thread.messages[message].state_json = json;
                    self.thread.messages[message].streaming = false;
                    self.thread.messages[message].text = EDIT_CONFIRMATION.to_owned();
                    self.thread.messages[message].notice = true;
                }
            }
            None => {}
        }
        cx.notify();
    }

    // ── Events ──────────────────────────────────────────────────────────────

    fn on_view_event(
        &mut self,
        thread_id: u64,
        _message_id: u64,
        event: &OpenUiEvent,
        cx: &mut Context<'_, Self>,
    ) {
        if self.thread.id != thread_id {
            return;
        }
        match event.event_type.as_ref() {
            "open_url" => {
                if let Some(url) = event.params.get("url").and_then(Value::as_str) {
                    cx.open_url(url);
                }
            }
            "continue_conversation" => {
                let text = if event.human_friendly_message.trim().is_empty() {
                    event
                        .params
                        .get("context")
                        .map(|value| value.to_json().to_json_string())
                        .unwrap_or_default()
                } else {
                    event.human_friendly_message.clone()
                };
                if text.trim().is_empty() {
                    return;
                }
                if self.is_live() {
                    self.continue_live(text, event.form_state.clone(), cx);
                } else {
                    self.continue_demo(text, event.form_state.clone(), cx);
                }
            }
            other => {
                let text = if !event.human_friendly_message.trim().is_empty() {
                    event.human_friendly_message.clone()
                } else if !event.params.is_empty() {
                    let params = Value::object(event.params.clone())
                        .to_json()
                        .to_json_string();
                    format!("{other} ({params})")
                } else {
                    other.to_owned()
                };
                if text.trim().is_empty() {
                    return;
                }
                if self.is_live() {
                    self.continue_live(text, event.form_state.clone(), cx);
                } else {
                    self.continue_demo(text, event.form_state.clone(), cx);
                }
            }
        }
    }

    fn continue_demo(
        &mut self,
        text: String,
        form_state: Option<Value>,
        cx: &mut Context<'_, Self>,
    ) {
        self.stop_streaming(cx);
        let scenario = self.thread.scenario;
        if let Some(follow_up) = scenario.and_then(|scenario| scenario.follow_up_for(&text)) {
            let trigger = follow_up.trigger;
            self.start_follow_up(trigger, form_state, cx);
            return;
        }
        if let Some(scenario) = Scenario::by_name(&text) {
            self.thread.scenario = Some(scenario);
            self.append_user(&text, cx);
            let message = self.append_assistant("", true, cx);
            let thread_id = self.thread.id;
            self.start_demo_stream(thread_id, message, scenario.source, cx);
            return;
        }
        self.append_user(&text, cx);
        let message = self.append_assistant("", true, cx);
        let thread_id = self.thread.id;
        self.start_demo_stream(thread_id, message, demo::FALLBACK, cx);
    }

    // ── Chat reset, settings, theme ─────────────────────────────────────────

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.stop_streaming(cx);
        let id = self.next_thread_id;
        self.next_thread_id += 1;
        self.thread = Thread {
            id,
            title: "New chat".to_owned(),
            messages: Vec::new(),
            scenario: None,
        };
        self.edit_mode = false;
        let focus = self.composer.read(cx).focus_handle(cx);
        window.defer(cx, move |window, _| window.focus(&focus));
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<'_, Self>) {
        self.theme_mode = self.theme_mode.toggle();
        OpenUiTheme::set_mode(cx, self.theme_mode);
        self.settings.dark = self.theme_mode.is_dark();
        let _ = self.settings.save();
        cx.refresh_windows();
        cx.notify();
    }

    fn sync_settings_placeholders(&self, provider: Provider, cx: &mut Context<'_, Self>) {
        self.base_input.update(cx, |input, cx| {
            input.set_placeholder(provider.default_base_url(), cx)
        });
        self.model_input.update(cx, |input, cx| {
            input.set_placeholder(provider.default_model(), cx)
        });
        self.key_input.update(cx, |input, cx| {
            input.set_placeholder(provider.key_placeholder(), cx)
        });
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.draft_provider = self.settings.provider;
        self.settings_error = None;
        self.settings_open = true;
        self.sync_settings_placeholders(self.draft_provider, cx);
        let base = self.settings.base_url.clone();
        let model = self.settings.model.clone();
        let key = self.settings.api_key.clone();
        self.base_input
            .update(cx, |input, cx| input.set_text(&base, cx));
        self.model_input
            .update(cx, |input, cx| input.set_text(&model, cx));
        self.key_input
            .update(cx, |input, cx| input.set_text(&key, cx));
        let focus = self.key_input.read(cx).focus_handle(cx);
        window.defer(cx, move |window, _| window.focus(&focus));
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.settings_open {
            return;
        }
        self.settings_open = false;
        self.settings_error = None;
        let focus = self.composer.read(cx).focus_handle(cx);
        window.defer(cx, move |window, _| window.focus(&focus));
        cx.notify();
    }

    fn set_provider(&mut self, provider: Provider, cx: &mut Context<'_, Self>) {
        let changed = provider != self.draft_provider;
        self.draft_provider = provider;
        self.sync_settings_placeholders(provider, cx);
        let base = provider.default_base_url().to_owned();
        let model = provider.default_model().to_owned();
        self.base_input
            .update(cx, |input, cx| input.set_text(&base, cx));
        self.model_input
            .update(cx, |input, cx| input.set_text(&model, cx));
        if changed {
            // One key field serves every provider. Clearing it on a provider
            // change prevents saving an OpenRouter key for an OpenCode model
            // (the usual cause of a 401 after switching).
            self.key_input
                .update(cx, |input, cx| input.set_text("", cx));
        }
        self.settings_error = None;
        cx.notify();
    }

    fn save_settings(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let base = self.base_input.read(cx).text().trim().to_owned();
        let model = self.model_input.read(cx).text().trim().to_owned();
        let key = self.key_input.read(cx).text().trim().to_owned();
        self.settings.provider = self.draft_provider;
        self.settings.base_url = base;
        self.settings.model = model;
        self.settings.api_key = key;
        self.settings.dark = self.theme_mode.is_dark();
        match self.settings.save() {
            Ok(()) => {
                self.close_settings(window, cx);
            }
            Err(error) => {
                self.settings_error = Some(error);
                cx.notify();
            }
        }
    }

    // ── Actions ─────────────────────────────────────────────────────────────

    fn new_chat_action(&mut self, _: &NewChat, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.new_chat(window, cx);
    }

    fn close_settings_action(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.close_settings(window, cx);
    }

    fn on_send_click(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.is_streaming() {
            self.stop_streaming(cx);
        } else {
            let text = self.composer.read(cx).text().trim().to_owned();
            if !text.is_empty() {
                self.composer.update(cx, |input, cx| input.clear(cx));
                self.send_text(text, cx);
            }
        }
    }

    // ── Rendering helpers ───────────────────────────────────────────────────

    fn render_top_bar(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let theme = cx.openui_theme().clone();
        let has_messages = !self.thread.messages.is_empty();
        let is_dark = theme.is_dark();
        let icon_color = theme.text.neutral_secondary;
        let left_padding = if cfg!(target_os = "macos") { 80. } else { 20. };

        div()
            .flex()
            .items_center()
            .h(px(46.))
            .flex_none()
            .border_b_1()
            .border_color(theme.border.default)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .pl(px(left_padding))
                    .pr(px(8.))
                    .when(has_messages, |this| {
                        this.child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text.neutral_tertiary)
                                .child("·"),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(theme.typography.weight_medium)
                                .text_color(theme.text.neutral_secondary)
                                .truncate()
                                .child(self.thread.title.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(15.))
                    .font_weight(theme.typography.weight_bold)
                    .text_color(theme.text.neutral_primary)
                    .child("OpenUI GPUI"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .flex_1()
                    .min_w_0()
                    .pl(px(8.))
                    .pr(px(20.))
                    .child(
                        div()
                            .id("theme-toggle")
                            .size(px(32.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|style| style.bg(theme.surface.highlight))
                            .cursor_pointer()
                            .child(if is_dark {
                                icon_sun(icon_color)
                            } else {
                                icon_moon(icon_color)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|app, _: &MouseDownEvent, _, cx| app.toggle_theme(cx)),
                            ),
                    )
                    .child(
                        div()
                            .id("open-settings")
                            .size(px(32.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(self.settings_open, |this| {
                                this.bg(theme.surface.highlight_strong)
                            })
                            .hover(|style| style.bg(theme.surface.highlight))
                            .cursor_pointer()
                            .child(icon_settings(icon_color))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|app, _: &MouseDownEvent, window, cx| {
                                    app.open_settings(window, cx)
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("new-chat")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .ml(px(4.))
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(theme.border.interactive)
                            .bg(theme.surface.foreground)
                            .text_size(px(12.))
                            .font_weight(theme.typography.weight_medium)
                            .text_color(theme.text.neutral_primary)
                            .hover(|style| style.bg(theme.surface.highlight))
                            .cursor_pointer()
                            .child(icon_plus(theme.text.neutral_secondary))
                            .child("New chat")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|app, _: &MouseDownEvent, window, cx| {
                                    app.new_chat(window, cx)
                                }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_example_cards(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let theme = cx.openui_theme().clone();
        let mut cards = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_center()
            .gap(px(8.))
            .w_full();
        for (index, scenario) in demo::SCENARIOS.iter().enumerate() {
            cards = cards.child(
                div()
                    .id(SharedString::from(format!("card-{index}")))
                    .flex()
                    .flex_col()
                    .w(px(355.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(theme.border.default)
                    .bg(theme.surface.foreground)
                    .hover(|style| {
                        style
                            .bg(theme.surface.composer)
                            .border_color(theme.border.interactive)
                    })
                    .cursor_pointer()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(theme.typography.weight_medium)
                            .text_color(theme.text.neutral_primary)
                            .child(scenario.title),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme.text.neutral_secondary)
                            .truncate()
                            .child(scenario.subtitle),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _: &MouseDownEvent, _, cx| {
                            app.start_scenario(&demo::SCENARIOS[index], cx)
                        }),
                    ),
            );
        }
        cards.into_any_element()
    }

    fn render_empty(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let theme = cx.openui_theme().clone();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(20.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .w(px(COLUMN))
                    .max_w_full()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .items_center()
                            .child(
                                div()
                                    .text_size(px(30.))
                                    .font_weight(theme.typography.weight_bold)
                                    .text_color(theme.text.neutral_primary)
                                    .child("What are we building?"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .text_color(theme.text.neutral_secondary)
                                    .child("Ask anything, or start with a working example."),
                            ),
                    )
                    .child(self.render_composer(window, cx))
                    .child(self.render_example_cards(cx)),
            )
            .into_any_element()
    }

    fn render_messages(&self, cx: &mut Context<'_, Self>) -> AnyElement {
        let theme = cx.openui_theme().clone();
        let reduced = motion_preference(cx).is_reduced();
        let show_jump = !self.at_bottom();
        let mut column = div().flex().flex_col().gap(px(22.)).w_full().py(px(28.));
        for message in &self.thread.messages {
            match message.role {
                Role::User => {
                    column = column.child(
                        div().flex().w_full().justify_end().child(
                            div()
                                .max_w(px(540.))
                                .rounded(px(18.))
                                .bg(theme.chat.user_response_bg)
                                .px(px(16.))
                                .py(px(9.))
                                .text_size(px(14.))
                                .line_height(px(21.))
                                .text_color(theme.chat.user_response_text)
                                .child(message.text.clone()),
                        ),
                    );
                }
                Role::Assistant => {
                    let mut body = div().flex().flex_col().gap(px(8.)).w_full();
                    let waiting = message.streaming && message.text.is_empty();
                    // A failed request leaves the view empty; don't add the
                    // framework's "Unable to render" line on top of the error.
                    let failed_empty = message.error.is_some() && message.text.is_empty();
                    if let Some(view) = &message.view {
                        // While the first tree is still empty, the app owns the
                        // loading state: a single shimmer instead of the
                        // framework's "Generating…" placeholder and caret.
                        if !waiting && !failed_empty {
                            body = body.child(div().w_full().child(view.clone()));
                            if !message.streaming && !message.logged_diagnostics.get() {
                                let rendered_errors = view.read(cx).render_errors();
                                let diagnostics = view
                                    .read(cx)
                                    .errors()
                                    .iter()
                                    .filter(|error| error.code.as_str() != "no-root")
                                    .map(|error| {
                                        format!("{}: {}", error.code.as_str(), error.message)
                                    })
                                    .chain(
                                        rendered_errors
                                            .into_iter()
                                            .map(|error| format!("render: {error}")),
                                    )
                                    .collect::<Vec<_>>();
                                for line in diagnostics {
                                    eprintln!(
                                        "openui-gpui-chat: render error: message {}: {line}",
                                        message.id
                                    );
                                }
                                message.logged_diagnostics.set(true);
                            }
                        }
                    }
                    if waiting {
                        body = body.child(div().py(px(4.)).child(shimmer_text(
                            SharedString::from(format!("thinking-shimmer-{}", message.id)),
                            "Thinking…",
                            px(14.0),
                            reduced,
                            cx,
                        )));
                    }
                    if let Some(error) = &message.error {
                        body = body.child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.text.danger_primary)
                                .child(error.clone()),
                        );
                    }
                    column = column.child(body);
                }
            }
        }
        let scroll = div()
            .id("timeline")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.timeline)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .px(px(20.))
                    .child(div().w(px(COLUMN)).max_w_full().child(column)),
            );
        let mut container = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(scroll);
        if show_jump {
            let bg = theme.surface.background;
            container = container
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(44.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(bg.opacity(0.0), 0.0),
                            linear_color_stop(bg, 1.0),
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(12.))
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .id("jump-to-latest")
                                .size(px(34.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(theme.surface.foreground)
                                .border_1()
                                .border_color(theme.border.interactive)
                                .shadow(theme.shadow.m.clone())
                                .cursor_pointer()
                                .hover(|style| style.bg(theme.surface.highlight))
                                .child(icon_arrow_down(theme.text.neutral_primary))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|app, _: &MouseDownEvent, _, cx| {
                                        app.timeline.scroll_to_bottom();
                                        cx.notify();
                                    }),
                                ),
                        ),
                );
        }
        container.into_any_element()
    }

    fn render_composer(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let theme = cx.openui_theme().clone();
        let reduced = motion_preference(cx).is_reduced();
        let focused = self.composer.read(cx).is_focused(window);
        let streaming = self.is_streaming();
        let text_empty = self.composer.read(cx).text().trim().is_empty();
        let enabled = streaming || !text_empty;

        let send_button_inner = div()
            .id("send-button")
            .size(px(34.))
            .flex_none()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if enabled {
                theme.surface.inverted_background
            } else {
                theme.surface.sunk_deep
            })
            .when(enabled, |this| {
                this.cursor_pointer().hover(|style| style.opacity(0.86))
            })
            .child(if streaming {
                div()
                    .size(px(10.))
                    .rounded(px(2.5))
                    .bg(theme.surface.foreground)
                    .into_any_element()
            } else {
                icon_arrow_up(if enabled {
                    theme.surface.foreground
                } else {
                    theme.text.neutral_tertiary
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _: &MouseDownEvent, window, cx| app.on_send_click(window, cx)),
            );

        let send_button: AnyElement = if streaming && !reduced {
            send_button_inner
                .with_animation(
                    SharedString::from("composer-stop-pulse"),
                    Animation::new(Duration::from_millis(1_400))
                        .repeat()
                        .with_easing(|t| {
                            let wave = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
                            ease_in_out_cubic(wave)
                        }),
                    |el, v| el.opacity(0.74 + 0.26 * v),
                )
                .into_any_element()
        } else if enabled && !reduced && self.send_ready_gen > 0 {
            send_button_inner
                .with_animation(
                    SharedString::from(format!("composer-send-ready-{}", self.send_ready_gen)),
                    Animation::new(Duration::from_millis(180))
                        .with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                    |el, v| el.opacity(0.55 + 0.45 * v),
                )
                .into_any_element()
        } else {
            send_button_inner.into_any_element()
        };

        let controls = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(send_button);

        let base_border = if focused {
            theme.border.interactive_emphasis
        } else {
            theme.border.interactive
        };
        let accent = theme.interactive.accent_default;

        let pill = div()
            .w_full()
            .min_h(px(56.))
            .rounded(px(16.))
            .border_1()
            .border_color(base_border)
            .bg(theme.surface.composer)
            .shadow(theme.shadow.l.clone())
            .pl(px(20.))
            .pr(px(11.))
            .py(px(11.))
            .flex()
            .flex_row()
            .items_end()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pb(px(5.))
                    .child(self.composer.clone()),
            )
            .child(controls);

        if streaming && !reduced {
            pill.with_animation(
                SharedString::from("composer-streaming-ring"),
                Animation::new(Duration::from_millis(1_600))
                    .repeat()
                    .with_easing(|t| {
                        let wave = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
                        ease_in_out_cubic(wave)
                    }),
                move |el, v| el.border_color(accent.opacity(0.28 + 0.52 * v)),
            )
            .into_any_element()
        } else {
            pill.into_any_element()
        }
    }

    fn render_settings(&self, window: &Window, cx: &mut Context<'_, Self>) -> AnyElement {
        let theme = cx.openui_theme().clone();
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.));
        for provider in Provider::ALL {
            let selected = provider == self.draft_provider;
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("provider-{}", provider.label())))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded_full()
                    .border_1()
                    .border_color(if selected {
                        theme.border.interactive_emphasis
                    } else {
                        theme.border.default
                    })
                    .bg(if selected {
                        theme.surface.highlight_strong
                    } else {
                        theme.surface.foreground
                    })
                    .text_size(px(11.5))
                    .font_weight(if selected {
                        theme.typography.weight_medium
                    } else {
                        theme.typography.regular_weight()
                    })
                    .text_color(if selected {
                        theme.text.neutral_primary
                    } else {
                        theme.text.neutral_secondary
                    })
                    .hover(|style| style.bg(theme.surface.highlight))
                    .cursor_pointer()
                    .child(provider.label())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _: &MouseDownEvent, _, cx| {
                            app.set_provider(provider, cx)
                        }),
                    ),
            );
        }

        let field = |label: &str, input: Entity<ComposerInput>, theme: &OpenUiTheme| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.text.neutral_secondary)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(theme.border.interactive)
                        .bg(theme.surface.background)
                        .child(input),
                )
        };

        let max_h = (window.viewport_size().height - px(48.)).max(px(280.));
        div()
            .id("settings-modal-backdrop")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.surface.overlay)
            .child(
                div()
                    .id("settings-modal-card")
                    .w(px(560.))
                    .max_w_full()
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .rounded(px(16.))
                    .border_1()
                    .border_color(theme.border.default)
                    .bg(theme.surface.foreground)
                    .shadow(theme.shadow.two_xl.clone())
                    .p(px(22.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down_out(cx.listener(|app, _: &MouseDownEvent, window, cx| {
                        app.close_settings(window, cx)
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(19.))
                                    .font_weight(theme.typography.weight_bold)
                                    .text_color(theme.text.neutral_primary)
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.text.neutral_secondary)
                                    .child(
                                        "Demo mode works offline. Add a key for live streaming.",
                                    ),
                            ),
                    )
                    .child(chips)
                    .child(field("Base URL", self.base_input.clone(), &theme))
                    .child(field("Model", self.model_input.clone(), &theme))
                    .child(field(
                        &format!("API key · {}", self.draft_provider.label()),
                        self.key_input.clone(),
                        &theme,
                    ))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(theme.text.neutral_tertiary)
                            .child("Keys are saved for the selected provider; changing it clears this field."),
                    )
                    .when_some(self.settings_error.as_ref(), |this, error| {
                        this.child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme.text.danger_primary)
                                .child(error.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pt(px(4.))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme.text.neutral_tertiary)
                                    .child("Saved to ~/.config/openui-gpui/settings.json"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .id("settings-cancel")
                                            .px(px(12.))
                                            .py(px(6.))
                                            .rounded(px(8.))
                                            .text_size(px(12.))
                                            .text_color(theme.text.neutral_secondary)
                                            .hover(|style| style.bg(theme.surface.highlight))
                                            .cursor_pointer()
                                            .child("Cancel")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |app, _: &MouseDownEvent, window, cx| {
                                                        app.close_settings(window, cx)
                                                    },
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("settings-save")
                                            .px(px(12.))
                                            .py(px(6.))
                                            .rounded(px(8.))
                                            .bg(theme.interactive.accent_default)
                                            .text_size(px(12.))
                                            .text_color(theme.text.white)
                                            .hover(|style| style.opacity(0.9))
                                            .cursor_pointer()
                                            .child("Save")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    |app, _: &MouseDownEvent, window, cx| {
                                                        app.save_settings(window, cx)
                                                    },
                                                ),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ChatApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let composer_empty = self.composer.read(cx).text().trim().is_empty();
        if self.was_composer_empty && !composer_empty {
            self.send_ready_gen = self.send_ready_gen.wrapping_add(1);
        }
        self.was_composer_empty = composer_empty;

        let theme = cx.openui_theme().clone();
        let empty = self.thread.messages.is_empty();
        let main = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_top_bar(cx))
            .child(
                div().flex().flex_row().flex_1().min_h_0().child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(if empty {
                            self.render_empty(window, cx)
                        } else {
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .items_center()
                                .child(self.render_messages(cx))
                                .child(
                                    div()
                                        .w(px(COLUMN))
                                        .max_w_full()
                                        .px(px(20.))
                                        .pt(px(8.))
                                        .pb(px(18.))
                                        .flex_none()
                                        .child(self.render_composer(window, cx)),
                                )
                                .into_any_element()
                        }),
                ),
            );

        let mut root = div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .image_cache(gpui::retain_all("openui-chat-images"))
            .bg(theme.surface.background)
            .text_color(theme.text.neutral_primary)
            .font_family(theme.typography.font_body.clone())
            .on_action(cx.listener(Self::new_chat_action))
            .on_action(cx.listener(Self::close_settings_action))
            .child(main);
        if self.settings_open {
            root = root.child(self.render_settings(window, cx));
        }
        root
    }
}

impl Focusable for ChatApp {
    fn focus_handle(&self, cx: &App) -> gpui::FocusHandle {
        self.composer.read(cx).focus_handle(cx)
    }
}

// ── Multi-turn history builder ──────────────────────────────────────────────

struct HistoryEntry<'a> {
    role: Role,
    text: &'a str,
    state_json: String,
    notice: bool,
    streaming: bool,
    has_error: bool,
}

fn build_history(entries: &[HistoryEntry<'_>]) -> Vec<ChatMessage> {
    let mut messages = Vec::new();
    for entry in entries {
        match entry.role {
            Role::User => {
                let text = entry.text.trim();
                if !text.is_empty() {
                    messages.push(ChatMessage::user(text.to_owned()));
                }
            }
            Role::Assistant => {
                if entry.notice || entry.streaming || entry.has_error {
                    continue;
                }
                let mut content = strip_markers(entry.text).trim().to_owned();
                if content.is_empty() {
                    continue;
                }
                let state = entry.state_json.trim();
                if !state.is_empty() && state != "{}" {
                    content.push_str("\n\n[Current UI state: ");
                    content.push_str(state);
                    content.push(']');
                }
                messages.push(ChatMessage::assistant(content));
            }
        }
    }
    messages
}

fn strip_markers(text: &str) -> String {
    parse_message(text, ParseMessageOptions::default()).content
}

// ── Vector icons (GPUI canvas + PathBuilder) ────────────────────────────────

fn icon_box(
    size_px: f32,
    paint: impl Fn(gpui::Bounds<gpui::Pixels>, &mut Window) + 'static,
) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size_px))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _cx| paint(bounds, window),
            )
            .size_full(),
        )
        .into_any_element()
}

fn icon_plus(color: Hsla) -> AnyElement {
    icon_box(12.0, move |bounds, window| {
        let cx = bounds.origin.x + bounds.size.width / 2.0;
        let cy = bounds.origin.y + bounds.size.height / 2.0;
        let arm = bounds.size.width * 0.34;
        let mut h = PathBuilder::stroke(px(1.5));
        h.move_to(point(cx - arm, cy));
        h.line_to(point(cx + arm, cy));
        if let Ok(path) = h.build() {
            window.paint_path(path, color);
        }
        let mut v = PathBuilder::stroke(px(1.5));
        v.move_to(point(cx, cy - arm));
        v.line_to(point(cx, cy + arm));
        if let Ok(path) = v.build() {
            window.paint_path(path, color);
        }
    })
}

fn icon_arrow_up(color: Hsla) -> AnyElement {
    icon_box(16.0, move |bounds, window| {
        let cx = bounds.origin.x + bounds.size.width / 2.0;
        let cy = bounds.origin.y + bounds.size.height / 2.0;
        let half = bounds.size.width * 0.28;
        let mut shaft = PathBuilder::stroke(px(1.8));
        shaft.move_to(point(cx, cy + half));
        shaft.line_to(point(cx, cy - half));
        if let Ok(path) = shaft.build() {
            window.paint_path(path, color);
        }
        let mut head = PathBuilder::stroke(px(1.8));
        head.move_to(point(cx - half * 0.9, cy - half * 0.1));
        head.line_to(point(cx, cy - half));
        head.line_to(point(cx + half * 0.9, cy - half * 0.1));
        if let Ok(path) = head.build() {
            window.paint_path(path, color);
        }
    })
}

fn icon_arrow_down(color: Hsla) -> AnyElement {
    icon_box(16.0, move |bounds, window| {
        let cx = bounds.origin.x + bounds.size.width / 2.0;
        let cy = bounds.origin.y + bounds.size.height / 2.0;
        let half = bounds.size.width * 0.28;
        let mut shaft = PathBuilder::stroke(px(1.8));
        shaft.move_to(point(cx, cy - half));
        shaft.line_to(point(cx, cy + half));
        if let Ok(path) = shaft.build() {
            window.paint_path(path, color);
        }
        let mut head = PathBuilder::stroke(px(1.8));
        head.move_to(point(cx - half * 0.9, cy + half * 0.1));
        head.line_to(point(cx, cy + half));
        head.line_to(point(cx + half * 0.9, cy + half * 0.1));
        if let Ok(path) = head.build() {
            window.paint_path(path, color);
        }
    })
}

fn icon_sun(color: Hsla) -> AnyElement {
    icon_box(16.0, move |bounds, window| {
        let cx = f32::from(bounds.origin.x + bounds.size.width / 2.0);
        let cy = f32::from(bounds.origin.y + bounds.size.height / 2.0);
        let r = f32::from(bounds.size.width) * 0.2;
        let mut circle = PathBuilder::stroke(px(1.4));
        let segments = 16;
        for step in 0..=segments {
            let angle = (step as f32 / segments as f32) * TAU;
            let pt = point(px(cx + r * angle.cos()), px(cy + r * angle.sin()));
            if step == 0 {
                circle.move_to(pt);
            } else {
                circle.line_to(pt);
            }
        }
        if let Ok(path) = circle.build() {
            window.paint_path(path, color);
        }
        let inner = f32::from(bounds.size.width) * 0.33;
        let outer = f32::from(bounds.size.width) * 0.44;
        for ray in 0..8 {
            let angle = (ray as f32 / 8.0) * TAU;
            let mut path = PathBuilder::stroke(px(1.4));
            path.move_to(point(
                px(cx + inner * angle.cos()),
                px(cy + inner * angle.sin()),
            ));
            path.line_to(point(
                px(cx + outer * angle.cos()),
                px(cy + outer * angle.sin()),
            ));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }
    })
}

fn icon_moon(color: Hsla) -> AnyElement {
    icon_box(16.0, move |bounds, window| {
        let cx = f32::from(bounds.origin.x + bounds.size.width / 2.0);
        let cy = f32::from(bounds.origin.y + bounds.size.height / 2.0);
        let r = f32::from(bounds.size.width) * 0.36;
        let mut path = PathBuilder::stroke(px(1.5));
        // Outer crescent arc from ~15 deg to ~255 deg.
        let steps = 16;
        let start = 0.25_f32;
        let end = 4.45_f32;
        for i in 0..=steps {
            let t = start + (end - start) * (i as f32 / steps as f32);
            let pt = point(px(cx + r * t.cos()), px(cy + r * t.sin()));
            if i == 0 {
                path.move_to(pt);
            } else {
                path.line_to(pt);
            }
        }
        // Inner cutout arc connecting back to the start point.
        let ix = cx + r * 0.42;
        let iy = cy - r * 0.34;
        let ir = r * 0.78;
        let inner_start = 3.65_f32;
        let inner_end = 1.25_f32;
        for i in 1..=steps {
            let t = inner_start + (inner_end - inner_start) * (i as f32 / steps as f32);
            path.line_to(point(px(ix + ir * t.cos()), px(iy + ir * t.sin())));
        }
        path.line_to(point(px(cx + r * start.cos()), px(cy + r * start.sin())));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    })
}

fn icon_settings(color: Hsla) -> AnyElement {
    icon_box(16.0, move |bounds, window| {
        let cx = f32::from(bounds.origin.x + bounds.size.width / 2.0);
        let cy = f32::from(bounds.origin.y + bounds.size.height / 2.0);
        let size = f32::from(bounds.size.width);
        let r = size * 0.26;
        let inner = r * 0.94;
        let outer = r * 1.46;

        // Outer ring.
        let segments = 24;
        let mut ring = PathBuilder::stroke(px(1.5));
        for step in 0..=segments {
            let angle = (step as f32 / segments as f32) * TAU;
            let pt = point(px(cx + r * angle.cos()), px(cy + r * angle.sin()));
            if step == 0 {
                ring.move_to(pt);
            } else {
                ring.line_to(pt);
            }
        }
        if let Ok(path) = ring.build() {
            window.paint_path(path, color);
        }

        // Eight cog teeth.
        for tooth in 0..8 {
            let angle = (tooth as f32 / 8.0) * TAU;
            let mut path = PathBuilder::stroke(px(2.2));
            path.move_to(point(
                px(cx + inner * angle.cos()),
                px(cy + inner * angle.sin()),
            ));
            path.line_to(point(
                px(cx + outer * angle.cos()),
                px(cy + outer * angle.sin()),
            ));
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        }

        // Center hole.
        let dot_r = r * 0.30;
        let mut dot = PathBuilder::fill();
        for step in 0..12 {
            let angle = (step as f32 / 12.0) * TAU;
            let pt = point(px(cx + dot_r * angle.cos()), px(cy + dot_r * angle.sin()));
            if step == 0 {
                dot.move_to(pt);
            } else {
                dot.line_to(pt);
            }
        }
        dot.close();
        if let Ok(path) = dot.build() {
            window.paint_path(path, color);
        }
    })
}

/// Convenience for the bootstrap: the app's global key bindings.
pub fn key_bindings() -> Vec<gpui::KeyBinding> {
    use crate::composer::{
        Backspace, Copy, Cut, Delete, End, Home, InsertNewline, Left, MoveDown, MoveUp, Paste,
        Right, SelectAll, SelectLeft, SelectRight, Submit,
    };
    vec![
        gpui::KeyBinding::new("cmd-n", NewChat, None),
        gpui::KeyBinding::new("escape", CloseSettings, None),
        gpui::KeyBinding::new("backspace", Backspace, Some("ComposerInput")),
        gpui::KeyBinding::new("delete", Delete, Some("ComposerInput")),
        gpui::KeyBinding::new("left", Left, Some("ComposerInput")),
        gpui::KeyBinding::new("right", Right, Some("ComposerInput")),
        gpui::KeyBinding::new("shift-left", SelectLeft, Some("ComposerInput")),
        gpui::KeyBinding::new("shift-right", SelectRight, Some("ComposerInput")),
        gpui::KeyBinding::new("cmd-a", SelectAll, Some("ComposerInput")),
        gpui::KeyBinding::new("cmd-c", Copy, Some("ComposerInput")),
        gpui::KeyBinding::new("cmd-v", Paste, Some("ComposerInput")),
        gpui::KeyBinding::new("cmd-x", Cut, Some("ComposerInput")),
        gpui::KeyBinding::new("home", Home, Some("ComposerInput")),
        gpui::KeyBinding::new("end", End, Some("ComposerInput")),
        gpui::KeyBinding::new("up", MoveUp, Some("ComposerInput")),
        gpui::KeyBinding::new("down", MoveDown, Some("ComposerInput")),
        gpui::KeyBinding::new("enter", Submit, Some("ComposerInput")),
        gpui::KeyBinding::new("shift-enter", InsertNewline, Some("ComposerInput")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn switching_provider_clears_a_previous_key(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| OpenUiTheme::init(cx, ThemeMode::Light));
        let (view, cx) = cx.add_window_view(ChatApp::new);
        view.update(cx, |app, cx| {
            app.key_input
                .update(cx, |input, cx| input.set_text("sk-previous", cx));
            app.draft_provider = Provider::OpenUi;
            app.set_provider(Provider::OpenAi, cx);
            assert_eq!(app.key_input.read(cx).text(), "");
            // Re-selecting the same provider keeps what the user has typed.
            app.key_input
                .update(cx, |input, cx| input.set_text("sk-openai", cx));
            app.set_provider(Provider::OpenAi, cx);
            assert_eq!(app.key_input.read(cx).text(), "sk-openai");
        });
    }

    #[gpui::test]
    fn form_event_does_not_read_the_view_while_it_updates(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| OpenUiTheme::init(cx, ThemeMode::Light));
        let (view, cx) = cx.add_window_view(ChatApp::new);
        cx.run_until_parked();

        let source = r#"root = Card([b])
b = Button("Go", @ToAssistant("hello"), "primary")"#;
        view.update(cx, |app, cx| {
            app.settings.api_key.clear();
            app.append_static_assistant(source, cx);
        });
        cx.run_until_parked();

        let button = cx
            .debug_bounds("openui-button-b")
            .expect("button is rendered");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();

        assert!(
            view.read_with(cx, |app, _| {
                app.thread
                    .messages
                    .iter()
                    .any(|message| message.role == Role::User && message.text == "hello")
            }),
            "clicking the button appends the follow-up user message"
        );
    }

    #[gpui::test]
    fn empty_action_plan_falls_back_to_button_label(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| OpenUiTheme::init(cx, ThemeMode::Light));
        let (view, cx) = cx.add_window_view(ChatApp::new);
        cx.run_until_parked();

        // `@Run(refresh)` without a declared `Query` evaluates to an empty
        // `ActionPlan`; clicking the button must fall back to its label.
        let source = r#"root = Card([b])
b = Button("Refresh", @Run(refresh), "secondary")"#;
        view.update(cx, |app, cx| {
            app.settings.api_key.clear();
            app.append_static_assistant(source, cx);
        });
        cx.run_until_parked();

        let button = cx
            .debug_bounds("openui-button-b")
            .expect("button is rendered");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();

        assert!(
            view.read_with(cx, |app, _| {
                app.thread
                    .messages
                    .iter()
                    .any(|message| message.role == Role::User && message.text == "Refresh")
            }),
            "empty action plan falls back to sending the button label"
        );
    }

    #[gpui::test]
    fn escape_and_backdrop_close_settings(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            OpenUiTheme::init(cx, ThemeMode::Light);
            cx.bind_keys(key_bindings());
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = ChatApp::new(window, cx);
            app.open_settings(window, cx);
            app
        });
        cx.run_until_parked();
        assert!(
            view.read_with(cx, |app, _| app.settings_open),
            "settings opens before the key press"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            !view.read_with(cx, |app, _| app.settings_open),
            "escape closes the settings modal"
        );

        cx.update(|window, cx| {
            view.update(cx, |app, cx| app.open_settings(window, cx));
        });
        cx.run_until_parked();
        assert!(view.read_with(cx, |app, _| app.settings_open));
        cx.simulate_click(point(px(10.), px(10.)), gpui::Modifiers::none());
        cx.run_until_parked();
        assert!(
            !view.read_with(cx, |app, _| app.settings_open),
            "clicking the backdrop closes the settings modal"
        );
    }

    #[test]
    fn history_preserves_previous_prompts_and_live_ui_state() {
        let entries = vec![
            HistoryEntry {
                role: Role::User,
                text: "Plan a weekend in Tokyo",
                state_json: String::new(),
                notice: false,
                streaming: false,
                has_error: false,
            },
            HistoryEntry {
                role: Role::Assistant,
                text: "root = Card([note])\nnote = TextContent(\"Tokyo\")",
                state_json: r#"{"budget":"lean"}"#.to_owned(),
                notice: false,
                streaming: false,
                has_error: false,
            },
            HistoryEntry {
                role: Role::Assistant,
                text: EDIT_CONFIRMATION,
                state_json: "{}".to_owned(),
                notice: true,
                streaming: false,
                has_error: false,
            },
            HistoryEntry {
                role: Role::User,
                text: "Add a Sunday morning coffee stop",
                state_json: String::new(),
                notice: false,
                streaming: false,
                has_error: false,
            },
        ];
        let history = build_history(&entries);
        assert_eq!(history.len(), 3);
        assert_eq!(history[0].role, "user");
        assert_eq!(history[0].content, "Plan a weekend in Tokyo");
        assert_eq!(history[1].role, "assistant");
        assert!(history[1].content.contains("root = Card([note])"));
        assert!(
            history[1]
                .content
                .contains(r#"[Current UI state: {"budget":"lean"}]"#)
        );
        assert_eq!(history[2].role, "user");
        assert_eq!(history[2].content, "Add a Sunday morning coffee stop");
    }

    #[test]
    fn history_skips_streaming_and_empty_error_turns() {
        let entries = vec![
            HistoryEntry {
                role: Role::User,
                text: "Hello",
                state_json: String::new(),
                notice: false,
                streaming: false,
                has_error: false,
            },
            HistoryEntry {
                role: Role::Assistant,
                text: "",
                state_json: "{}".to_owned(),
                notice: false,
                streaming: false,
                has_error: true,
            },
            HistoryEntry {
                role: Role::Assistant,
                text: "partial",
                state_json: "{}".to_owned(),
                notice: false,
                streaming: true,
                has_error: false,
            },
        ];
        let history = build_history(&entries);
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].content, "Hello");
    }
}
