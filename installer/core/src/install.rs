// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The install itself: look up the latest release, download it next to its destination, check the SHA-256, then put it in place.
//! A file that does not match is deleted and nothing is installed.

use crate::http::Http;
use crate::product::Product;
use crate::release::{self, Release};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Where the wizard is, as the page reads it.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// `idle`, `looking`, `downloading`, `verifying`, `installing`, `done` or `failed`.
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
    pub version: String,
    pub error: Option<String>,
    pub installed: Option<String>,
}

impl Progress {
    pub fn to_json(&self) -> Value {
        json!({ "phase": if self.phase.is_empty() { "idle" } else { self.phase }, "done": self.done, "total": self.total,
                "version": self.version, "error": self.error, "installed": self.installed })
    }
}

/// What differs between the real run and a test: where the manifest is and which download addresses are trusted.
#[derive(Debug, Clone, Default)]
pub struct Source {
    pub manifest_url: Option<String>,
    pub trusted_prefix: Option<String>,
}

pub fn manifest_url<'a>(product: &'a Product, source: &'a Source) -> &'a str {
    source.manifest_url.as_deref().unwrap_or(&product.manifest_url)
}

pub fn latest(http: &dyn Http, product: &Product, source: &Source) -> Result<Release, String> {
    let url = manifest_url(product, source);
    let response = http.get(url).map_err(|e| format!("could not reach {url}: {e}"))?;
    if !(200..300).contains(&response.status) {
        return Err(format!(
            "the release list answered {} (is a release published yet?)",
            response.status
        ));
    }
    let mut text = String::new();
    response
        .body
        .take(2_000_000)
        .read_to_string(&mut text)
        .map_err(|e| format!("could not read the release list: {e}"))?;
    release::pick(&text, product, source.trusted_prefix.as_deref())
}

/// The folder offered by default: per user, so no administrator rights are needed to install.
pub fn default_dir(product: &Product) -> PathBuf {
    if cfg!(windows) {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
        base.join("Programs").join(&product.install_folder)
    } else {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join(".local/share").join(&product.install_folder)
    }
}

fn set(progress: &Mutex<Progress>, f: impl FnOnce(&mut Progress)) {
    f(&mut progress.lock().unwrap());
}

/// Runs the whole install. Progress is reported through `progress`; the installed program's path is returned.
pub fn run(
    http: &dyn Http,
    product: &Product,
    source: &Source,
    dir: &Path,
    shortcut: bool,
    progress: &Mutex<Progress>,
) -> Result<PathBuf, String> {
    let result = run_inner(http, product, source, dir, shortcut, progress);
    if let Err(e) = &result {
        set(progress, |p| {
            p.phase = "failed";
            p.error = Some(e.clone());
        });
    }
    result
}

fn run_inner(
    http: &dyn Http,
    product: &Product,
    source: &Source,
    dir: &Path,
    shortcut: bool,
    progress: &Mutex<Progress>,
) -> Result<PathBuf, String> {
    if !dir.is_absolute() {
        return Err("the folder must be a full path".into());
    }
    set(progress, |p| {
        *p = Progress {
            phase: "looking",
            ..Default::default()
        }
    });
    let release = latest(http, product, source)?;
    set(progress, |p| {
        p.phase = "downloading";
        p.version = release.version.clone();
        p.total = release.size;
    });
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let part = dir.join(format!(".{}.part", product.exe));
    let hash = download(http, &release, &part, progress).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    set(progress, |p| p.phase = "verifying");
    if hash != release.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(
            "the downloaded file does not match the SHA-256 published with the release, so it was deleted and nothing was installed".into(),
        );
    }
    set(progress, |p| p.phase = "installing");
    let target = dir.join(&product.exe);
    if target.exists() {
        std::fs::remove_file(&target)
            .map_err(|e| format!("could not replace {} (is it running? close it and retry): {e}", target.display()))?;
    }
    std::fs::rename(&part, &target).map_err(|e| format!("could not place {}: {e}", target.display()))?;
    if shortcut {
        // A missing shortcut is not worth failing a finished install for.
        let _ = create_shortcut(product, &target);
    }
    set(progress, |p| {
        p.phase = "done";
        p.installed = Some(target.display().to_string());
    });
    Ok(target)
}

/// Streams the file to `part`, counting what arrives, and returns its SHA-256 (lower-case hex).
fn download(http: &dyn Http, release: &Release, part: &Path, progress: &Mutex<Progress>) -> Result<String, String> {
    let response = http
        .get(&release.url)
        .map_err(|e| format!("could not download {}: {e}", release.name))?;
    if !(200..300).contains(&response.status) {
        return Err(format!("the download answered {}", response.status));
    }
    if let Some(len) = response.content_length {
        set(progress, |p| p.total = len);
    }
    let mut body = response.body;
    let mut file = std::fs::File::create(part).map_err(|e| format!("could not write {}: {e}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = body.read(&mut buf).map_err(|e| format!("the download was interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("could not write {}: {e}", part.display()))?;
        set(progress, |p| p.done += n as u64);
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(windows)]
fn create_shortcut(product: &Product, target: &Path) -> Result<(), String> {
    let q = |s: &str| s.replace('\'', "''");
    let script = format!(
        "$d=[Environment]::GetFolderPath('Programs'); $s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $d '{name}.lnk')); $s.TargetPath='{target}'; $s.WorkingDirectory='{dir}'; $s.Save()",
        name = q(&product.name),
        target = q(&target.display().to_string()),
        dir = q(&target.parent().unwrap().display().to_string()),
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("the shortcut was not created".into())
    }
}

#[cfg(not(windows))]
fn create_shortcut(_product: &Product, _target: &Path) -> Result<(), String> {
    Ok(())
}

/// Starts the installed program the way Explorer would (through the shell, so that its request for administrator rights shows the usual prompt).
pub fn launch(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.display().to_string()])
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("the program only runs on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpResponse;
    use std::collections::HashMap;

    struct Fake(HashMap<String, Vec<u8>>);
    impl Http for Fake {
        fn get(&self, url: &str) -> Result<HttpResponse, String> {
            match self.0.get(url) {
                Some(b) => Ok(HttpResponse {
                    status: 200,
                    content_length: Some(b.len() as u64),
                    body: Box::new(std::io::Cursor::new(b.clone())),
                }),
                None => Ok(HttpResponse {
                    status: 404,
                    content_length: None,
                    body: Box::new(std::io::empty()),
                }),
            }
        }
    }

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    fn world(payload: &[u8], digest: &str) -> (Fake, Source, Product) {
        let p = Product::embedded();
        let name = format!("{}0.1.0.exe", p.asset_prefix);
        let url = format!("{}0.1.0/{name}", p.download_prefix);
        let manifest = format!(
            r#"[{{"tag_name":"0.1.0","assets":[{{"name":"{name}","size":{},"digest":"sha256:{digest}","browser_download_url":"{url}"}}]}}]"#,
            payload.len()
        );
        let mut m = HashMap::new();
        m.insert("https://test.invalid/update.json".to_string(), manifest.into_bytes());
        m.insert(url, payload.to_vec());
        (
            Fake(m),
            Source {
                manifest_url: Some("https://test.invalid/update.json".into()),
                trusted_prefix: None,
            },
            p,
        )
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nordath-setup-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn installs_a_file_whose_hash_matches() {
        let payload = b"MZ pretend program".to_vec();
        let (http, source, product) = world(&payload, &sha(&payload));
        let dir = temp("ok");
        let progress = Mutex::new(Progress::default());
        let exe = run(&http, &product, &source, &dir, false, &progress).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), payload);
        let p = progress.lock().unwrap();
        assert_eq!((p.phase, p.done, p.version.as_str()), ("done", payload.len() as u64, "0.1.0"));
        assert!(!dir.join(format!(".{}.part", product.exe)).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_hash_installs_nothing_and_cleans_up() {
        let payload = b"tampered".to_vec();
        let (http, source, product) = world(&payload, &"0".repeat(64));
        let dir = temp("bad");
        let progress = Mutex::new(Progress::default());
        let err = run(&http, &product, &source, &dir, false, &progress).unwrap_err();
        assert!(err.contains("does not match"), "{err}");
        assert!(!dir.join(&product.exe).exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no partial file is left");
        assert_eq!(progress.lock().unwrap().phase, "failed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_an_older_install_and_refuses_a_relative_folder() {
        let payload = b"new".to_vec();
        let (http, source, product) = world(&payload, &sha(&payload));
        let dir = temp("upgrade");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&product.exe), b"old").unwrap();
        let progress = Mutex::new(Progress::default());
        run(&http, &product, &source, &dir, false, &progress).unwrap();
        assert_eq!(std::fs::read(dir.join(&product.exe)).unwrap(), payload);
        assert!(run(&http, &product, &source, Path::new("relative/dir"), false, &progress).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_manifest_says_so() {
        let product = Product::embedded();
        let http = Fake(HashMap::new());
        let err = latest(&http, &product, &Source::default()).unwrap_err();
        assert!(err.contains("404"), "{err}");
    }
}
