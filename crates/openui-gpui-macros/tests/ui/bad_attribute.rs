use openui_gpui::OpenUIComponent;

#[derive(OpenUIComponent)]
struct Broken {
    #[openui(nmae = "x")]
    value: String,
}

fn main() {}
