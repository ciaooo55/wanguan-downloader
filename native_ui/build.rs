#[path = "../scripts/build/windows_identity.rs"]
mod windows_identity;

fn main() {
    // The Windows build-script main thread has a small default stack. Slint's
    // compiler traverses the shared icon and layout trees recursively.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            slint_build::compile_with_config(
                "ui/hot.slint",
                slint_build::CompilerConfiguration::new().with_style("cupertino".into()),
            )
            .expect("compile v7 hot presenter UI");
        })
        .expect("start Slint compiler")
        .join()
        .expect("Slint compiler failed");
    windows_identity::embed("Presenter", Some("WanguanPresenter"));
}
