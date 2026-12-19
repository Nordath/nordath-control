// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Getting the PawnIO driver onto the machine. PawnIO is a signed driver that lets a program talk to the motherboard's chips through small modules it
//! loads itself, and it is what FanControl and LibreHardwareMonitor use. Nordath Control downloads the installer of one fixed release, checks it against the
//! checksum written here, and runs it silently. A newer release is a new line here, never "the latest".

use crate::http::Http;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;

pub const URL: &str = "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";
pub const SHA256: &str = "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032";
/// Never more than this is read: the installer is a few megabytes.
const LIMIT: u64 = 16 * 1024 * 1024;

/// Where the driver is, as far as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Driver {
    /// Not installed: the pages offer to install it.
    Missing,
    Installing,
    /// Installed, but Windows wants a restart before it works.
    RestartNeeded,
    Failed(String),
}

/// Downloads the installer into `dir` and checks it; the path, or why not.
pub fn fetch(http: &dyn Http, dir: &std::path::Path) -> Result<PathBuf, String> {
    let resp = http.get(URL).map_err(|e| format!("the download failed ({e})"))?;
    if !resp.is_success() {
        return Err(format!("the download server answered {}", resp.status));
    }
    let mut bytes = Vec::new();
    resp.body
        .take(LIMIT)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("the download failed ({e})"))?;
    let have: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if !have.eq_ignore_ascii_case(SHA256) {
        return Err("the downloaded installer does not match its checksum".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = dir.join("PawnIO_setup.exe");
    std::fs::File::create(&file)
        .and_then(|mut f| f.write_all(&bytes))
        .map_err(|e| e.to_string())?;
    Ok(file)
}

/// What the installer's exit code means: `Ok(true)` when Windows wants a restart.
pub fn outcome(code: i32) -> Result<bool, String> {
    match code {
        0 => Ok(false),
        // ERROR_SUCCESS_REBOOT_REQUIRED, which a silent run gives instead of asking
        3010 => Ok(true),
        n => Err(format!("the installer ended with code {n}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::fake::FakeHttp;

    #[test]
    fn a_wrong_file_is_refused_and_not_kept() {
        let dir = std::env::temp_dir().join("nordath-driver-test-wrong");
        let _ = std::fs::remove_dir_all(&dir);
        let http = FakeHttp::serving(URL, b"not the installer");
        assert!(fetch(&http, &dir).unwrap_err().contains("checksum"));
        assert!(!dir.join("PawnIO_setup.exe").exists());
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let dir = std::env::temp_dir().join("nordath-driver-test-missing");
        assert!(fetch(&FakeHttp::default(), &dir).unwrap_err().contains("404"));
    }

    #[test]
    fn exit_codes() {
        assert_eq!(outcome(0), Ok(false));
        assert_eq!(outcome(3010), Ok(true));
        assert!(outcome(5).is_err());
    }

    #[test]
    fn the_checksum_is_a_checksum() {
        assert_eq!(SHA256.len(), 64);
        assert!(SHA256.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
