pub fn embed(component: &str, internal_name: Option<&str>) {
    println!("cargo:rerun-if-changed=../assets/app-icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let icon = output.join("wanguan.ico");
    std::fs::copy("../assets/app-icon.ico", &icon).expect("stage application icon");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(icon.to_str().expect("build-cache icon path"));
    resource.set("ProductName", "Wanguan Downloader");
    resource.set(
        "FileDescription",
        &format!("Wanguan Downloader {component}"),
    );
    resource.set("ProductVersion", env!("CARGO_PKG_VERSION"));
    resource.set("FileVersion", env!("CARGO_PKG_VERSION"));
    resource.set("LegalCopyright", "Wanguan Downloader");
    // A single native_clients build script serves several differently named executables.
    if let Some(name) = internal_name {
        resource.set("InternalName", name);
        resource.set("OriginalFilename", &format!("{name}.exe"));
    }
    resource
        .compile()
        .expect("embed Windows application identity");
}
