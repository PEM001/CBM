fn main() {
    // Pin the application to Slint's Fluent 2 widget style on every platform.
    std::env::set_var("SLINT_STYLE", "fluent");
    slint_build::compile("ui/main.slint").expect("failed to compile Slint UI");
}
