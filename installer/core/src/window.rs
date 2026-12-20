// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! Showing the wizard in a window of its own: Chrome or Edge in app mode (no tabs, no address bar), as Nordath Control does.

use std::path::PathBuf;
use std::process::{Child, Command};

/// The browsers that can show a page as an app window, best first.
fn browsers() -> Vec<PathBuf> {
    let mut found = Vec::new();
    if cfg!(windows) {
        let parts = [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe"];
        for part in parts {
            for root in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
                if let Some(base) = std::env::var_os(root) {
                    let path = PathBuf::from(base).join(part);
                    if path.is_file() {
                        found.push(path);
                    }
                }
            }
        }
    } else {
        for name in ["google-chrome", "chromium", "chromium-browser", "microsoft-edge"] {
            if let Some(paths) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&paths) {
                    if dir.join(name).is_file() {
                        found.push(dir.join(name));
                    }
                }
            }
        }
    }
    found
}

/// Opens `url` as an app window of `width` x `height`. `None` when no such browser is installed (the caller then prints the address).
pub fn open(url: &str, width: u32, height: u32) -> Option<Child> {
    let profile = std::env::temp_dir().join(format!("nordath-setup-{}", std::process::id()));
    for browser in browsers() {
        let child = Command::new(&browser)
            .arg(format!("--app={url}"))
            .arg(format!("--window-size={width},{height}"))
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--no-first-run", "--no-default-browser-check", "--disable-extensions"])
            .spawn();
        if let Ok(c) = child {
            return Some(c);
        }
    }
    None
}
