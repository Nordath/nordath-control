// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! What the setup is for: the tool's name, where its releases are and how the wizard presents it.

use serde_json::Value;

/// The tool's `product.json`, as embedded when the setup was built.
pub const EMBEDDED_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/product.json"));
pub const ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/icon.png"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub tagline: String,
    pub publisher: String,
    pub accent: String,
    pub exe: String,
    pub install_folder: String,
    pub manifest_url: String,
    pub download_prefix: String,
    pub asset_prefix: String,
    pub requires: String,
    pub license_name: String,
    pub license_url: String,
    pub notice: Vec<String>,
}

impl Product {
    pub fn embedded() -> Product {
        Product::parse(EMBEDDED_JSON).expect("the embedded product.json is checked by the build")
    }

    pub fn parse(json: &str) -> Result<Product, String> {
        let v: Value = serde_json::from_str(json).map_err(|e| format!("product.json is not JSON: {e}"))?;
        let s = |path: &[&str]| -> Result<String, String> {
            let mut cur = &v;
            for p in path {
                cur = &cur[*p];
            }
            cur.as_str()
                .filter(|x| !x.is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("product.json: \"{}\" is missing", path.join(".")))
        };
        let accent = s(&["accent"])?;
        if !(accent.len() == 7 && accent.starts_with('#') && accent[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("product.json: \"accent\" must look like #2f8f5b".into());
        }
        let exe = s(&["exe"])?;
        if exe.contains(['/', '\\']) || !exe.ends_with(".exe") {
            return Err("product.json: \"exe\" must be a plain file name ending in .exe".into());
        }
        let install_folder = s(&["installFolder"])?;
        if install_folder.contains(['/', '\\']) || install_folder.starts_with('.') {
            return Err("product.json: \"installFolder\" must be a plain folder name".into());
        }
        let download_prefix = s(&["downloadPrefix"])?;
        if !download_prefix.starts_with("https://") {
            return Err("product.json: \"downloadPrefix\" must start with https://".into());
        }
        Ok(Product {
            id: s(&["id"])?,
            name: s(&["name"])?,
            tagline: s(&["tagline"])?,
            publisher: s(&["publisher"])?,
            accent,
            exe,
            install_folder,
            manifest_url: s(&["manifestUrl"])?,
            download_prefix,
            asset_prefix: s(&["assetPrefix"])?,
            requires: s(&["requires"])?,
            license_name: s(&["license", "name"])?,
            license_url: s(&["license", "url"])?,
            notice: v["notice"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
        })
    }

    /// `#2f8f5b` as `47,143,91`, for the translucent accents of the page.
    pub fn accent_rgb(&self) -> String {
        let n = u32::from_str_radix(&self.accent[1..], 16).unwrap_or(0);
        format!("{},{},{}", (n >> 16) & 255, (n >> 8) & 255, n & 255)
    }

    /// The program's own page data, as the wizard reads it.
    pub fn to_page_json(&self) -> Value {
        serde_json::json!({
            "name": self.name, "tagline": self.tagline, "publisher": self.publisher, "requires": self.requires,
            "licenseName": self.license_name, "licenseUrl": self.license_url, "notice": self.notice,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_product_is_valid() {
        let p = Product::embedded();
        assert!(!p.name.is_empty() && p.exe.ends_with(".exe"));
        assert!(ICON.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn a_bad_product_is_refused_with_the_field_named() {
        let good: Value = serde_json::from_str(EMBEDDED_JSON).unwrap();
        for (field, value) in [
            ("accent", "green"),
            ("exe", "..\\evil.exe"),
            ("installFolder", "a/b"),
            ("downloadPrefix", "http://x/"),
        ] {
            let mut v = good.clone();
            v[field] = Value::String(value.into());
            let err = Product::parse(&v.to_string()).unwrap_err();
            assert!(err.contains(field), "{err}");
        }
        assert_eq!(Product::embedded().accent_rgb().split(',').count(), 3);
    }
}
