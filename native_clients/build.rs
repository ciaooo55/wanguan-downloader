#[path = "../scripts/build/windows_identity.rs"]
mod windows_identity;

use std::{env, path::PathBuf, process::Command};

fn main() -> std::io::Result<()> {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    // winresource emits a package-wide linker directive. Isolate that output
    // while keeping its SDK discovery and resource compilation unchanged.
    if let (Some(name), Some(component)) = (env::args().nth(1), env::args().nth(2)) {
        windows_identity::embed(&component, Some(&name));
        return Ok(());
    }
    println!("cargo:rerun-if-changed=../assets/app-icon.ico");
    println!("cargo:rerun-if-env-changed=RC_PATH");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = match env::var("CARGO_CFG_TARGET_ENV").unwrap().as_str() {
        "msvc" => "resource.res",
        "gnu" => "resource.o",
        other => panic!("unsupported Windows resource target: {other}"),
    };
    for (name, component) in [
        ("Wanguan", ""),
        ("WanguanCli", "CLI"),
        ("WanguanNativeHost", "Native Messaging Host"),
        ("WanguanPreflight", "Installation Preflight"),
        ("WanguanUpdater", "Updater"),
    ] {
        let dir = out.join(name);
        std::fs::create_dir_all(&dir)?;
        let result = Command::new(env::current_exe()?)
            .args([name, component])
            .env("OUT_DIR", &dir)
            .output()?;
        if !result.status.success() {
            return Err(std::io::Error::other(format!(
                "Windows resources for {name}: {}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr),
            )));
        }
        println!(
            "cargo:rustc-link-arg-bin={name}={}",
            dir.join(object).display()
        );
    }
    Ok(())
}
