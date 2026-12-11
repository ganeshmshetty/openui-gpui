//! Native desktop chat reference application for `openui-gpui`.
//!
//! Runs offline with zero configuration: pick an example and the scripted
//! transcript streams into a real `OpenUiView`. Add an API key in Settings (or
//! `THESYS_API_KEY` / `OPENAI_API_KEY` / `OPENCODE_API_KEY`) to switch the
//! same surface to live OpenAI-compatible SSE streaming.

#![forbid(unsafe_code)]

pub mod composer;
pub mod demo;
pub mod fallback;
pub mod http;
pub mod settings;
pub mod sse;
pub mod tools;

mod app;
mod library;

use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Focusable, Menu, MenuItem, WindowBounds, WindowOptions, px, size,
};
use openui_gpui::motion::MotionPreference;
use openui_gpui_ui::{OpenUiTheme, ThemeMode};

/// Runs the native chat window.
pub fn run() {
    Application::new()
        .with_http_client(Arc::new(http::UreqHttpClient::new()))
        .run(|cx: &mut App| {
        let settings = settings::Settings::load();
        let dark = settings.dark || std::env::var("OPENUI_CHAT_DARK").is_ok();
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        OpenUiTheme::init(cx, mode);

        // macOS Reduce Motion is not exposed by gpui 0.2.2 and reading
        // NSWorkspace would need a new native dependency. The host honors the
        // standard escape hatch instead; every view created after this reads
        // the installed preference.
        let reduce_motion = std::env::var("OPENUI_REDUCE_MOTION").ok();
        let preference = MotionPreference::from_env_value(reduce_motion.as_deref());
        openui_gpui::motion::init_motion(cx, preference);

        cx.bind_keys(app::key_bindings());
        cx.bind_keys([gpui::KeyBinding::new("cmd-q", app::Quit, None)]);
        cx.on_action(|_: &app::Quit, cx: &mut App| cx.quit());
        cx.set_menus(vec![Menu {
            name: "OpenUI GPUI".into(),
            items: vec![
                MenuItem::action("New Chat", app::NewChat),
                MenuItem::separator(),
                MenuItem::action("Quit", app::Quit),
            ],
        }]);

        let bounds = Bounds::centered(None, size(px(1220.), px(840.)), cx);
        // macOS: hide the system title bar; the app's top bar doubles as the
        // window header (the traffic lights stay native, inset at 9,20).
        // Other platforms keep the native decorations.
        let titlebar = if cfg!(target_os = "macos") {
            gpui::TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: Some(gpui::point(px(9.), px(14.))),
            }
        } else {
            gpui::TitlebarOptions {
                title: Some("OpenUI GPUI".into()),
                ..Default::default()
            }
        };
        let window = match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.), px(620.))),
                titlebar: Some(titlebar),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| app::ChatApp::new(window, cx)),
        ) {
            Ok(window) => window,
            Err(error) => {
                eprintln!("openui-gpui-chat: could not open the window: {error}");
                return;
            }
        };

        window
            .update(cx, |view, window, cx| {
                let focus = view.focus_handle(cx);
                window.focus(&focus);
            })
            .ok();

        cx.activate(true);
        cx.on_window_closed(|cx| cx.quit()).detach();
    });
}
