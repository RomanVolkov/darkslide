use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    #[cfg(target_os = "macos")]
    build_swift_photos();

    tauri_build::build()
}

#[cfg(target_os = "macos")]
fn build_swift_photos() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let swift_pkg_dir = manifest_dir.join("swift-photos");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let scratch_dir = out_dir.join("swift-photos-build");

    println!(
        "cargo:rerun-if-changed={}",
        swift_pkg_dir.join("Package.swift").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        swift_pkg_dir
            .join("Sources/DarkslidePhotos/FFIHelpers.swift")
            .display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        swift_pkg_dir
            .join("Sources/DarkslidePhotos/PhotosBridge.swift")
            .display()
    );

    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let swift_config = if profile == "release" { "release" } else { "debug" };
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x86_64",
        _ => "arm64",
    };

    let status = Command::new("swift")
        .args([
            "build",
            "--package-path",
            swift_pkg_dir.to_str().unwrap(),
            "--scratch-path",
            scratch_dir.to_str().unwrap(),
            "-c",
            swift_config,
            "--arch",
            arch,
        ])
        .status()
        .expect("failed to invoke `swift build` for DarkslidePhotos");

    assert!(
        status.success(),
        "`swift build` failed for DarkslidePhotos (exit status: {status})"
    );

    let bin_path_out = Command::new("swift")
        .args([
            "build",
            "--package-path",
            swift_pkg_dir.to_str().unwrap(),
            "--scratch-path",
            scratch_dir.to_str().unwrap(),
            "-c",
            swift_config,
            "--arch",
            arch,
            "--show-bin-path",
        ])
        .output()
        .expect("failed to query swift build bin path");

    assert!(bin_path_out.status.success(), "swift --show-bin-path failed");
    let lib_dir = String::from_utf8(bin_path_out.stdout)
        .expect("invalid utf8 from swift --show-bin-path")
        .trim()
        .to_string();

    println!("cargo:rustc-link-search=native={lib_dir}");
    println!("cargo:rustc-link-lib=static=DarkslidePhotos");

    // Link macOS frameworks required by DarkslidePhotos.
    for fw in [
        "Photos",
        "AppKit",
        "CoreGraphics",
        "Foundation",
        "UniformTypeIdentifiers",
        "ImageIO",
    ] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }

    // Add Swift runtime library search paths and rpath for macOS 13+ system Swift libs.
    if let Ok(sdk_out) = Command::new("xcrun").args(["--show-sdk-path"]).output() {
        if sdk_out.status.success() {
            let sdk = String::from_utf8_lossy(&sdk_out.stdout).trim().to_string();
            println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
        }
    }
    if let Ok(dev_out) = Command::new("xcode-select").args(["-p"]).output() {
        if dev_out.status.success() {
            let dev = String::from_utf8_lossy(&dev_out.stdout).trim().to_string();
            println!(
                "cargo:rustc-link-search=native={dev}/Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/macosx"
            );
        }
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
