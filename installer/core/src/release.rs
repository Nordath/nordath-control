// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! Reading the release manifest (`update.json`, published by each tool with its newest release): which file to download and the SHA-256 it must have.

use crate::product::Product;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// The newest non-draft release in the manifest, with its program file. The file must be under the product's own download address (unless
/// `trusted_prefix` is given, which the tests and `--manifest` use) and must come with a SHA-256: a release without one is refused.
pub fn pick(manifest: &str, product: &Product, trusted_prefix: Option<&str>) -> Result<Release, String> {
    let v: Value = serde_json::from_str(manifest).map_err(|_| "the release list is not readable".to_string())?;
    let list = match &v {
        Value::Array(a) => a.clone(),
        Value::Object(_) => vec![v.clone()],
        _ => return Err("the release list is not readable".into()),
    };
    let prefix = trusted_prefix.unwrap_or(&product.download_prefix);
    for r in list.iter().filter(|r| r["draft"].as_bool() != Some(true)) {
        let tag = r["tag_name"].as_str().unwrap_or("").trim_start_matches(['v', 'V']);
        for a in r["assets"].as_array().into_iter().flatten() {
            let name = a["name"].as_str().unwrap_or("");
            if !name.starts_with(&product.asset_prefix) || !name.ends_with(".exe") {
                continue;
            }
            let url = a["browser_download_url"].as_str().unwrap_or("");
            if !url.starts_with(prefix) {
                return Err(format!(
                    "the release points to an address outside {prefix}, so it was not downloaded"
                ));
            }
            let sha = a["digest"]
                .as_str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .unwrap_or("")
                .to_ascii_lowercase();
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("the release has no SHA-256 to check the file against, so it was not downloaded".into());
            }
            return Ok(Release {
                version: tag.to_string(),
                name: name.to_string(),
                url: url.to_string(),
                sha256: sha,
                size: a["size"].as_u64().unwrap_or(0),
            });
        }
    }
    Err(format!("no release of {} is published yet", product.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn product() -> Product {
        Product::embedded()
    }

    fn exe() -> String {
        format!("{}0.2.0.exe", product().asset_prefix)
    }

    fn manifest(url: &str, digest: &str) -> String {
        format!(
            r#"[{{"tag_name":"0.2.0","draft":false,"assets":[{{"name":"{}","size":1234,"digest":"{digest}","browser_download_url":"{url}"}}]}}]"#,
            exe()
        )
    }

    #[test]
    fn picks_the_program_with_its_hash() {
        let p = product();
        let sha = "ab".repeat(32);
        let r = pick(
            &manifest(&format!("{}0.2.0/{}", p.download_prefix, exe()), &format!("sha256:{sha}")),
            &p,
            None,
        )
        .unwrap();
        assert_eq!((r.version.as_str(), r.size, r.sha256.as_str()), ("0.2.0", 1234, sha.as_str()));
    }

    #[test]
    fn refuses_a_foreign_address_and_a_missing_hash() {
        let p = product();
        let sha = format!("sha256:{}", "ab".repeat(32));
        assert!(pick(&manifest(&format!("https://evil.example/{}", exe()), &sha), &p, None)
            .unwrap_err()
            .contains("outside"));
        let ok_url = format!("{}0.2.0/{}", p.download_prefix, exe());
        assert!(pick(&manifest(&ok_url, "sha256:zz"), &p, None).unwrap_err().contains("SHA-256"));
        assert!(pick(&manifest(&ok_url, ""), &p, None).unwrap_err().contains("SHA-256"));
        assert!(pick("[]", &p, None).unwrap_err().contains("no release"));
        assert!(pick("nope", &p, None).is_err());
    }

    #[test]
    fn skips_drafts_and_other_files() {
        let p = product();
        let sha = "cd".repeat(32);
        let json = format!(
            r#"[{{"tag_name":"0.3.0","draft":true,"assets":[{{"name":"{exe}","digest":"sha256:{sha}","browser_download_url":"{pre}x.exe"}}]}},
               {{"tag_name":"0.2.0","assets":[{{"name":"update.json"}},{{"name":"{exe}","size":5,"digest":"sha256:{sha}","browser_download_url":"{pre}0.2.0/{exe}"}}]}}]"#,
            pre = p.download_prefix,
            exe = exe()
        );
        assert_eq!(pick(&json, &p, None).unwrap().version, "0.2.0");
    }
}
