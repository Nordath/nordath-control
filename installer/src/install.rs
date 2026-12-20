// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The install itself: unpack the program next to its destination, check its SHA-256 against the one the build recorded, then put it in place.
//! A file that does not match is deleted and nothing is installed.

use crate::payload;
use crate::product::Product;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Where the wizard is, as the page reads it.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// `idle`, `extracting`, `verifying`, `installing`, `done` or `failed`.
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    pub installed: Option<String>,
}

impl Progress {
    pub fn to_json(&self) -> Value {
        json!({ "phase": if self.phase.is_empty() { "idle" } else { self.phase }, "done": self.done, "total": self.total,
                "version": payload::VERSION, "error": self.error, "installed": self.installed })
    }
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

/// Installs the program this setup carries. Progress is reported through `progress`; the installed program's path is returned.
pub fn run(product: &Product, dir: &Path, shortcut: bool, progress: &Mutex<Progress>) -> Result<PathBuf, String> {
    run_with(
        product,
        payload::reader(),
        payload::SHA256,
        payload::size(),
        dir,
        shortcut,
        progress,
    )
}

pub fn run_with(
    product: &Product,
    mut program: Box<dyn Read>,
    sha256: &str,
    size: u64,
    dir: &Path,
    shortcut: bool,
    progress: &Mutex<Progress>,
) -> Result<PathBuf, String> {
    let result = run_inner(product, &mut program, sha256, size, dir, shortcut, progress);
    if let Err(e) = &result {
        set(progress, |p| {
            p.phase = "failed";
            p.error = Some(e.clone());
        });
    }
    result
}

fn run_inner(
    product: &Product,
    program: &mut dyn Read,
    sha256: &str,
    size: u64,
    dir: &Path,
    shortcut: bool,
    progress: &Mutex<Progress>,
) -> Result<PathBuf, String> {
    if !dir.is_absolute() {
        return Err("the folder must be a full path".into());
    }
    set(progress, |p| {
        *p = Progress {
            phase: "extracting",
            total: size,
            ..Default::default()
        }
    });
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let part = dir.join(format!(".{}.part", product.exe));
    let hash = unpack(program, &part, progress).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    set(progress, |p| p.phase = "verifying");
    if !hash.eq_ignore_ascii_case(sha256) {
        let _ = std::fs::remove_file(&part);
        return Err("the program does not match its SHA-256, so it was deleted and nothing was installed".into());
    }
    set(progress, |p| p.phase = "installing");
    let target = dir.join(&product.exe);
    put_in_place(&part, &target)?;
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

/// Writes the program to `part`, counting what comes out, and returns its SHA-256 (lower-case hex).
fn unpack(program: &mut dyn Read, part: &Path, progress: &Mutex<Progress>) -> Result<String, String> {
    let mut file = std::fs::File::create(part).map_err(|e| format!("could not write {}: {e}", part.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = program.read(&mut buf).map_err(|e| format!("the setup file is damaged: {e}"))?;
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

/// Puts `part` in the place of `target`. An older copy is renamed aside first: a running program can be renamed but not deleted or overwritten
/// (this is how the program updates itself), and the program removes the `.old` copy at its next start.
fn put_in_place(part: &Path, target: &Path) -> Result<(), String> {
    let old = PathBuf::from(format!("{}.old", target.display()));
    if target.exists() {
        let _ = std::fs::remove_file(&old);
        std::fs::rename(target, &old).map_err(|e| format!("could not replace {}: {e}", target.display()))?;
    }
    if let Err(e) = std::fs::rename(part, target) {
        if old.exists() {
            let _ = std::fs::rename(&old, target);
        }
        return Err(format!("could not place {}: {e}", target.display()));
    }
    let _ = std::fs::remove_file(&old);
    Ok(())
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

/// Starts the installed program the way Explorer would (through the shell, so that its request for administrator rights shows the usual prompt),
/// with `arg` when given.
pub fn launch(path: &Path, arg: Option<&str>) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", "", &path.display().to_string()]);
        if let Some(a) = arg {
            command.arg(a);
        }
        command.spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, arg);
        Err("the program only runs on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nordath-setup-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn reader(b: &[u8]) -> Box<dyn Read> {
        Box::new(std::io::Cursor::new(b.to_vec()))
    }

    #[test]
    fn installs_the_embedded_program() {
        let product = Product::embedded();
        let dir = temp("embedded");
        let progress = Mutex::new(Progress::default());
        let exe = run(&product, &dir, false, &progress).unwrap();
        assert_eq!(sha(&std::fs::read(&exe).unwrap()), payload::SHA256);
        let p = progress.lock().unwrap();
        assert_eq!((p.phase, p.done), ("done", payload::size()));
        assert!(!dir.join(format!(".{}.part", product.exe)).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_hash_installs_nothing_and_cleans_up() {
        let product = Product::embedded();
        let dir = temp("bad");
        let progress = Mutex::new(Progress::default());
        let err = run_with(&product, reader(b"tampered"), &"0".repeat(64), 8, &dir, false, &progress).unwrap_err();
        assert!(err.contains("does not match"), "{err}");
        assert!(!dir.join(&product.exe).exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "no partial file is left");
        assert_eq!(progress.lock().unwrap().phase, "failed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replaces_an_older_install_and_refuses_a_relative_folder() {
        let product = Product::embedded();
        let dir = temp("upgrade");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&product.exe), b"old").unwrap();
        let progress = Mutex::new(Progress::default());
        run_with(&product, reader(b"new"), &sha(b"new"), 3, &dir, false, &progress).unwrap();
        assert_eq!(std::fs::read(dir.join(&product.exe)).unwrap(), b"new");
        assert!(!dir.join(format!("{}.old", product.exe)).exists(), "the old copy is removed");
        assert!(run_with(&product, reader(b"x"), &sha(b"x"), 1, Path::new("relative/dir"), false, &progress).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_setup_says_so() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("bad data"))
            }
        }
        let product = Product::embedded();
        let dir = temp("broken");
        let progress = Mutex::new(Progress::default());
        let err = run_with(&product, Box::new(Broken), "0", 1, &dir, false, &progress).unwrap_err();
        assert!(err.contains("damaged"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
