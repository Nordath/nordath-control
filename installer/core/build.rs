// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! Embeds the tool's `product.json` and its icon. The product file is `NORDATH_PRODUCT` when set, else `../product.json` (the tool repo's
//! `installer/product.json`, or the demo one in the installer repo), and the icon path in it is relative to that file.

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let product = std::env::var_os("NORDATH_PRODUCT")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../product.json"));
    println!("cargo:rerun-if-env-changed=NORDATH_PRODUCT");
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
}
