// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! Embeds what the setup carries: `product.json` (this tool's name, colours and texts), its icon (the path in it is relative to that file), the
//! program itself (`NORDATH_PAYLOAD`, compressed, with its SHA-256) and the version (the `VERSION` file one folder up). It also puts the icon, the name and
//! the version into the Windows exe.

use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=build.rs");

    // the product
    let product = manifest_dir.join("product.json");
    println!("cargo:rerun-if-changed={}", product.display());
    let text = std::fs::read_to_string(&product).unwrap_or_else(|e| panic!("cannot read {}: {e}", product.display()));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is not JSON: {e}", product.display()));
    let icon = json["icon"]
        .as_str()
        .unwrap_or_else(|| panic!("{} has no \"icon\"", product.display()));
    let icon_path = product.parent().unwrap().join(icon);
    println!("cargo:rerun-if-changed={}", icon_path.display());
    std::fs::write(out.join("product.json"), text).unwrap();
    std::fs::copy(&icon_path, out.join("icon.png")).unwrap_or_else(|e| panic!("cannot read icon {}: {e}", icon_path.display()));

    // the version
    let version_file = manifest_dir.join("../VERSION");
    println!("cargo:rerun-if-changed={}", version_file.display());
    let version = std::fs::read_to_string(&version_file)
        .map(|v| v.trim().to_string())
        .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap());
    println!("cargo:rustc-env=NORDATH_VERSION={version}");

    // the program: a release build refuses to go on without it, a test build carries a stand-in
    println!("cargo:rerun-if-env-changed=NORDATH_PAYLOAD");
    let release = std::env::var("PROFILE").as_deref() == Ok("release");
    let (payload, demo) = match std::env::var_os("NORDATH_PAYLOAD") {
        Some(p) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&p).display());
            (
                std::fs::read(&p).unwrap_or_else(|e| panic!("cannot read NORDATH_PAYLOAD {}: {e}", PathBuf::from(&p).display())),
                false,
            )
        }
        None if release => panic!("set NORDATH_PAYLOAD to the program file this setup carries (tools/Build-Release.ps1 does)"),
        None => (b"MZ stand-in for the program, carried by test builds only".to_vec(), true),
    };
    let sha: String = Sha256::digest(&payload).iter().map(|b| format!("{b:02x}")).collect();
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&payload).unwrap();
    std::fs::write(out.join("payload.z"), encoder.finish().unwrap()).unwrap();
    println!("cargo:rustc-env=NORDATH_PAYLOAD_SHA256={sha}");
    println!("cargo:rustc-env=NORDATH_PAYLOAD_SIZE={}", payload.len());
    println!("cargo:rustc-env=NORDATH_PAYLOAD_DEMO={demo}");

    // the exe's own icon and details (Explorer, the taskbar, the properties dialog). `exeIcon` is an .ico path relative to product.json.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && std::env::var_os("NORDATH_NO_RESOURCES").is_none() {
        let mut res = winresource::WindowsResource::new();
        if let Some(ico) = json["exeIcon"].as_str() {
            let ico = product.parent().unwrap().join(ico);
            println!("cargo:rerun-if-changed={}", ico.display());
            res.set_icon(&ico.display().to_string());
        }
        let name = json["name"].as_str().unwrap_or("Nordath");
        res.set("ProductName", name);
        res.set("CompanyName", json["publisher"].as_str().unwrap_or("Nordath"));
        res.set("FileDescription", &format!("Set up {name}"));
        res.set("FileVersion", &version);
        res.set("ProductVersion", &version);
        res.compile().expect("could not write the exe's resources");
    }
}
