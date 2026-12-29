use slint_build::CompilerConfiguration;

fn main() {
    // One fixed style, so that the few standard widgets look the same on every system. Colours come from the tokens.
    let config = CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_debug_info(cfg!(debug_assertions));
    if let Err(error) = slint_build::compile_with_config("ui/main.slint", config) {
        panic!("the interface does not compile: {error}");
    }
}
