use openui_gpui::OpenUIComponent;

#[derive(OpenUIComponent)]
struct Broken {
    #[openui(name = "bad-name")]
    value: String,
}

fn main() {}
