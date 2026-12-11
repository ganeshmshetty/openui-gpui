//! The library used by the chat app.
//!
//! Prefers the shared `openui-gpui-ui` component kit.
//! When the kit does not yet expose the standard component surface, the
//! schema-complete fallback keeps every scripted program valid and clickable.

use std::sync::Arc;

use openui_gpui::library::OpenUiLibrary;

use crate::fallback;

/// Builds the chat library.
pub fn build() -> Arc<OpenUiLibrary> {
    shared().unwrap_or_else(fallback::library)
}

fn shared() -> Option<Arc<OpenUiLibrary>> {
    let builder = OpenUiLibrary::builder()
        .id("openui-chat")
        .version(env!("CARGO_PKG_VERSION"));
    let builder = openui_gpui_ui::library::register_all(builder);
    let library = builder.build().ok()?;
    let core = library.library();
    if fallback::REQUIRED_COMPONENTS
        .iter()
        .all(|name| core.component(name).is_some())
    {
        Some(library)
    } else {
        None
    }
}
