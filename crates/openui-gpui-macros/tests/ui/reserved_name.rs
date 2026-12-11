use openui_gpui::OpenUIComponent;

#[derive(OpenUIComponent)]
#[openui(name = "Action")]
struct Broken {
    value: String,
}

fn main() {}
