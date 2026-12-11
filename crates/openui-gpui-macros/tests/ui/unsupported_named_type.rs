use std::time::Duration;

use openui_gpui::OpenUIComponent;

#[derive(OpenUIComponent)]
struct Broken {
    timeout: Duration,
}

fn main() {}
