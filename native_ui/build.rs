#[path = "../scripts/build/windows_identity.rs"]
mod windows_identity;

fn main() {
    println!("cargo:rerun-if-changed=lang");
    // The Windows build-script main thread has a small default stack. Slint's
    // compiler traverses the shared icon and layout trees recursively.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            slint_build::compile_with_config(
                "ui/hot.slint",
                slint_build::CompilerConfiguration::new()
                    .with_style("cupertino".into())
                    .with_bundled_translations("lang"),
            )
            .expect("compile v7 hot presenter UI");
        })
        .expect("start Slint compiler")
        .join()
        .expect("Slint compiler failed");
    windows_identity::embed("Presenter", Some("WanguanPresenter"));
}
