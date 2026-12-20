// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! Embeds `product.json` (this tool's name, colours, release address and texts) and its icon (the path in it is relative to that file), and puts the
//! icon, the name and the version into the Windows exe.

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let product = manifest_dir.join("product.json");
    println!("cargo:rerun-if-changed={}", product.display());
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string(&product).unwrap_or_else(|e| panic!("cannot read {}: {e}", product.display()));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{} is not JSON: {e}", product.display()));
    let icon = json["icon"]
        .as_str()
        .unwrap_or_else(|| panic!("{} has no \"icon\"", product.display()));
    let icon_path = product.parent().unwrap().join(icon);
    println!("cargo:rerun-if-changed={}", icon_path.display());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("product.json"), text).unwrap();
    std::fs::copy(&icon_path, out.join("icon.png")).unwrap_or_else(|e| panic!("cannot read icon {}: {e}", icon_path.display()));

    // The exe's own icon and details (Explorer, the taskbar, the properties dialog). `exeIcon` is an .ico path relative to product.json.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && std::env::var_os("NORDATH_NO_RESOURCES").is_none() {
        let version = std::fs::read_to_string(manifest_dir.join("../VERSION"))
            .map(|v| v.trim().to_string())
            .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap());
        println!("cargo:rerun-if-changed=../VERSION");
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
