use openui_gpui::OpenUIComponent;

#[derive(OpenUIComponent)]
struct Broken {
    #[openui(name = "value")]
    first: String,
    value: String,
}

fn main() {}
