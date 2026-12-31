// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! What is inside a driver package: fetching it, unpacking it, and choosing the drivers in it that are for this PC. Pure but for the files it writes in the
//! folder it is given.

use super::sources::{compare, Device};
use crate::http::Http;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as Mem};

/// Nothing bigger is downloaded or unpacked: the largest real package (a graphics driver) is a little over 1 GB.
const MAX_BYTES: u64 = 3 << 30;
const MAX_FILES: usize = 5000;

pub const CANCELLED: &str = "cancelled";

/// Downloads `url` to `file`. With a checksum the file is kept only when it matches.
pub fn fetch(
    http: &dyn Http,
    url: &str,
    sha256: Option<&str>,
    file: &Path,
    progress: &mut dyn FnMut(f64),
    cancel: &AtomicBool,
) -> Result<(), String> {
    let result = (|| {
        let resp = http.get(url).map_err(|e| format!("the download failed ({e})"))?;
        if !resp.is_success() {
            return Err(format!("the download server answered {}", resp.status));
        }
        let total = resp.content_length.unwrap_or(0);
        let mut src = resp.body.take(MAX_BYTES + 1);
        let mut dst = fs::File::create(file).map_err(|e| e.to_string())?;
        let mut hash = Sha256::new();
        let (mut buf, mut got) = (vec![0u8; 256 * 1024], 0u64);
        loop {
            if cancel.load(Mem::Relaxed) {
                return Err(CANCELLED.into());
            }
            let n = src.read(&mut buf).map_err(|e| format!("the download failed ({e})"))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            dst.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            got += n as u64;
            if total > 0 {
                progress((got as f64 / total as f64).min(1.0));
            }
        }
        if got > MAX_BYTES {
            return Err("the download is far too big".into());
        }
        if total > 0 && got != total {
            return Err("the download stopped before its end".into());
        }
        let have: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if sha256.is_some_and(|want| !have.eq_ignore_ascii_case(want)) {
            return Err("the downloaded file does not match the checksum its maker gives".into());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(file);
    }
    result
}

/// Unpacks a zip into `dir`. A name that would leave the folder, or a link, stops everything.
pub fn unpack(zip: &Path, dir: &Path) -> Result<(), String> {
    let bad = |e: &dyn std::fmt::Display| format!("the package could not be opened ({e})");
    let mut archive = zip::ZipArchive::new(fs::File::open(zip).map_err(|e| bad(&e))?).map_err(|e| bad(&e))?;
    if archive.len() > MAX_FILES {
        return Err("the package holds far too many files".into());
    }
    let mut left = MAX_BYTES;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| bad(&e))?;
        // some packages are made with Windows' own separators
        let name = entry.name().replace('\\', "/");
        let safe = !name.starts_with('/') && !name.contains(':') && !name.split('/').any(|p| p == "..");
        if !safe || entry.is_symlink() {
            return Err("the package holds a file with a strange name".into());
        }
        let to = dir.join(&name);
        if entry.is_dir() || name.ends_with('/') {
            fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&to).map_err(|e| e.to_string())?;
        // the size a zip announces is not trusted: what is written is counted
        let n = std::io::copy(&mut entry.take(left + 1), &mut out).map_err(|e| bad(&e))?;
        left = left.checked_sub(n).ok_or("the package is far too big once unpacked")?;
    }
    Ok(())
}

/// Every file under a folder whose name ends in `end` (in lower case).
fn files(dir: &Path, end: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files(&p, end));
        } else if e.file_name().to_string_lossy().to_lowercase().ends_with(end) {
            out.push(p);
        }
    }
    out.sort();
    out
}

/// A driver's INF is written in UTF-16 or in plain bytes.
fn read_inf(file: &Path) -> Option<String> {
    let bytes = fs::read(file).ok()?;
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    Some(match bytes.get(..2) {
        Some([0xFF, 0xFE]) => wide(u16::from_le_bytes),
        Some([0xFE, 0xFF]) => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// What an INF says: the version, its catalogue (the signed list of its files), and the hardware it is for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Inf {
    version: String,
    catalogs: Vec<String>,
    ids: Vec<String>,
}

fn parse_inf(text: &str) -> Inf {
    let mut out = Inf::default();
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim().to_lowercase(), value.trim());
        if key == "driverver" {
            // date, version
            out.version = value.split(',').nth(1).unwrap_or("").trim().to_string();
        } else if key == "catalogfile" || key.starts_with("catalogfile.nt") {
            out.catalogs.push(value.trim_matches('"').to_string());
        } else {
            // `%Name% = Section, PCI\VEN_8086&DEV_125C, ...`
            out.ids.extend(
                value
                    .split(',')
                    .skip(1)
                    .map(|v| v.trim().trim_matches('"').to_uppercase())
                    .filter(|v| v.contains('\\') && !v.contains(' ')),
            );
        }
    }
    out
}

/// The bus and the parts of a hardware id. `ACPI\VEN_RTK&DEV_5452` is also written `ACPI\RTK5452`: both read the same.
fn id_parts(id: &str) -> Option<(String, Vec<String>)> {
    let (bus, rest) = id.split_once('\\')?;
    let parts: Vec<&str> = rest.split('&').collect();
    let part = |p: &str| parts.iter().find_map(|x| x.strip_prefix(p));
    if bus == "ACPI" {
        if let (Some(v), Some(d)) = (part("VEN_"), part("DEV_")) {
            return Some((bus.into(), vec![format!("{v}{d}")]));
        }
    }
    Some((bus.into(), parts.into_iter().map(String::from).collect()))
}

/// Whether a driver made for the hardware id `made_for` is for the device `id`: every part of the first is in the second.
pub fn fits(made_for: &str, id: &str) -> bool {
    match (id_parts(made_for), id_parts(id)) {
        (Some((a, want)), Some((b, have))) => {
            // a whole maker is not a device
            a == b && want.iter().all(|w| have.contains(w)) && want.iter().any(|w| !w.starts_with("VEN_") && !w.starts_with("VID_"))
        }
        _ => false,
    }
}

/// A driver of the package to install, and its catalogue, whose signature is to be checked first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub inf: PathBuf,
    pub catalog: PathBuf,
    pub version: String,
}

/// The drivers in an unpacked package that are for a device of this PC and newer than what it runs on. An error when there is none.
pub fn choose(dir: &Path, devices: &[Device]) -> Result<Vec<Choice>, String> {
    let mut out: Vec<(Choice, Vec<&Device>)> = Vec::new();
    let mut seen_device = false;
    for file in files(dir, ".inf") {
        let Some(inf) = read_inf(&file).map(|t| parse_inf(&t)) else {
            continue;
        };
        let for_these: Vec<&Device> = devices.iter().filter(|d| inf.ids.iter().any(|i| fits(i, &d.id))).collect();
        if for_these.is_empty() {
            continue;
        }
        seen_device = true;
        let newer = for_these
            .iter()
            .any(|d| d.in_box() || compare(&d.version, &inf.version) == Some(Ordering::Less));
        if !newer {
            continue;
        }
        let folder = file.parent().unwrap_or(dir);
        let catalog = files(folder, ".cat")
            .into_iter()
            .filter(|c| c.parent() == Some(folder))
            .find(|c| {
                inf.catalogs
                    .iter()
                    .any(|n| c.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(n)))
            })
            .ok_or("a driver of the package has no signature")?;
        // the same device in two drivers of the package: the newer one
        if let Some((have, _)) = out.iter_mut().find(|(_, d)| d.iter().any(|d| for_these.contains(d))) {
            if compare(&have.version, &inf.version) == Some(Ordering::Less) {
                *have = Choice {
                    inf: file,
                    catalog,
                    version: inf.version,
                };
            }
            continue;
        }
        out.push((
            Choice {
                inf: file,
                catalog,
                version: inf.version,
            },
            for_these,
        ));
    }
    match (out.is_empty(), seen_device) {
        (false, _) => Ok(out.into_iter().map(|(c, _)| c).collect()),
        (true, true) => Err("the package holds nothing newer than what is installed".into()),
        (true, false) => Err("the package holds no driver for a device of this PC".into()),
    }
}

/// One field of a certificate's subject (`CN`, `O`), its quotes taken off.
pub fn field(subject: &str, name: &str) -> Option<String> {
    let (mut parts, mut part, mut quoted) = (Vec::new(), String::new(), false);
    for c in subject.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => parts.push(std::mem::take(&mut part)),
            c => part.push(c),
        }
    }
    parts.push(part);
    parts.iter().find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k.trim() == name).then(|| v.trim().to_string())
    })
}

/// Whether a driver's catalogue was signed by Windows' own hardware programme.
pub fn is_windows_signature(subject: &str) -> bool {
    field(subject, "O").as_deref() == Some("Microsoft Corporation")
        && matches!(
            field(subject, "CN").as_deref(),
            Some("Microsoft Windows Hardware Compatibility Publisher" | "Microsoft Windows")
        )
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::http::fake::FakeHttp;

    pub const INF: &str = "[Version]\r\nCatalogFile = e2fn.cat ; signed\r\nDriverVer   = 12/29/2025,2.1.5.10\r\n[Intel]\r\n%A% = I226.10.0.1..22000,         PCI\\VEN_8086&DEV_125C\r\n; %B% = X, PCI\\VEN_8086&DEV_9999\r\n";

    pub fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (n, b) in entries {
            w.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(b).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    pub fn sha(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nordath-package-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn device(id: &str, version: &str) -> Device {
        Device {
            id: id.into(),
            version: version.into(),
            provider: "Intel".into(),
            ..Device::default()
        }
    }

    const I226: &str = "PCI\\VEN_8086&DEV_125C&SUBSYS_88671043&REV_06";

    #[test]
    fn a_file_that_does_not_match_its_checksum_is_not_kept() {
        let d = folder("fetch");
        let http = FakeHttp::serving("https://x/a.zip", b"hello");
        let (f, no) = (d.join("a.zip"), AtomicBool::new(false));
        let mut seen = 0.0;
        assert!(fetch(&http, "https://x/a.zip", Some(&"0".repeat(64)), &f, &mut |_| {}, &no)
            .unwrap_err()
            .contains("checksum"));
        assert!(!f.exists());
        fetch(&http, "https://x/a.zip", Some(&sha(b"hello")), &f, &mut |p| seen = p, &no).unwrap();
        assert!(f.exists() && seen == 1.0);
        assert!(fetch(&http, "https://x/none", None, &f, &mut |_| {}, &no)
            .unwrap_err()
            .contains("404"));
        assert_eq!(
            fetch(&http, "https://x/a.zip", None, &f, &mut |_| {}, &AtomicBool::new(true)),
            Err(CANCELLED.into())
        );
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_package_cannot_write_outside_its_folder() {
        for bad in [
            "../evil.txt",
            "a/../../evil.txt",
            "/evil.txt",
            "C:/evil.txt",
            "a\\..\\..\\evil.txt",
            "\\evil.txt",
        ] {
            let d = folder("escape");
            fs::write(d.join("p.zip"), zip_of(&[(bad, b"x")])).unwrap();
            assert!(unpack(&d.join("p.zip"), &d.join("in")).is_err(), "{bad}");
            assert!(!d.join("evil.txt").exists());
            let _ = fs::remove_dir_all(d);
        }
    }

    #[test]
    fn the_driver_for_the_device_is_chosen_and_the_old_one_beside_it_is_not() {
        let d = folder("choose");
        let old = INF.replace("2.1.5.10", "1.1.4.45").replace("e2fn.cat", "e2f.cat");
        fs::write(
            d.join("p.zip"),
            zip_of(&[
                ("E2FN.inf", INF.as_bytes()),
                ("e2fn.CAT", b"s"),
                ("NDIS\\e2f.inf", old.as_bytes()),
                ("NDIS\\e2f.cat", b"s"),
            ]),
        )
        .unwrap();
        unpack(&d.join("p.zip"), &d.join("in")).unwrap();
        let c = choose(&d.join("in"), &[device(I226, "2.1.5.7")]).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(
            (
                c[0].version.as_str(),
                c[0].inf.ends_with("E2FN.inf"),
                c[0].catalog.ends_with("e2fn.CAT")
            ),
            ("2.1.5.10", true, true)
        );
        // from an older one both would do: the newer is taken
        assert_eq!(choose(&d.join("in"), &[device(I226, "1.0")]).unwrap()[0].version, "2.1.5.10");
        assert!(choose(&d.join("in"), &[device(I226, "2.1.5.10")]).unwrap_err().contains("newer"));
        assert!(choose(&d.join("in"), &[device("PCI\\VEN_8086&DEV_9999", "1.0")])
            .unwrap_err()
            .contains("no driver"));
        // Windows' own driver has a high number that means nothing here
        let boxed = Device {
            provider: "Microsoft".into(),
            ..device(I226, "10.0.26100.1")
        };
        assert_eq!(choose(&d.join("in"), &[boxed]).unwrap().len(), 1);
        fs::remove_file(d.join("in/e2fn.CAT")).unwrap();
        assert!(choose(&d.join("in"), &[device(I226, "2.1.5.7")]).unwrap_err().contains("signature"));
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn hardware_ids_are_matched_by_their_parts() {
        assert!(fits("PCI\\VEN_8086&DEV_125C", I226));
        assert!(fits("PCI\\VEN_8086&DEV_125C&SUBSYS_88671043", I226));
        assert!(!fits("PCI\\VEN_8086&DEV_125C&SUBSYS_00001043", I226));
        assert!(!fits("PCI\\VEN_8086&DEV_125", I226));
        assert!(!fits("PCI\\VEN_8086", I226));
        assert!(!fits("USB\\VEN_8086&DEV_125C", I226));
        // Windows gives one form, Realtek's driver writes the other
        assert!(fits("ACPI\\RTK5452", "ACPI\\VEN_RTK&DEV_5452"));
        assert!(!fits("ACPI\\RTK5450", "ACPI\\VEN_RTK&DEV_5452"));
        assert!(fits("USB\\VID_0489&PID_E13A&MI_00", "USB\\VID_0489&PID_E13A&REV_0100&MI_00"));
    }

    #[test]
    fn an_inf_in_utf_16_is_read() {
        let d = folder("utf16");
        let bytes: Vec<u8> = [0xFF, 0xFE]
            .into_iter()
            .chain(INF.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        fs::write(d.join("a.inf"), bytes).unwrap();
        let inf = parse_inf(&read_inf(&d.join("a.inf")).unwrap());
        assert_eq!(
            (inf.version.as_str(), inf.catalogs, inf.ids),
            ("2.1.5.10", vec!["e2fn.cat".to_string()], vec!["PCI\\VEN_8086&DEV_125C".to_string()])
        );
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_signer_is_read_from_the_whole_subject() {
        let ms = "CN=Microsoft Windows Hardware Compatibility Publisher, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";
        assert!(is_windows_signature(ms));
        assert!(!is_windows_signature(
            "CN=Evil, OU=\"x, O=Microsoft Corporation, CN=Microsoft Windows\", O=Evil"
        ));
        assert!(!is_windows_signature("CN=Microsoft Windows, O=Evil"));
        assert_eq!(field("CN=\"Foo, Inc.\", O=\"Foo, Inc.\"", "O").as_deref(), Some("Foo, Inc."));
        assert_eq!(
            field("CN=ASUSTeK COMPUTER INC., O=ASUSTeK COMPUTER INC., C=TW", "O").as_deref(),
            Some("ASUSTeK COMPUTER INC.")
        );
    }
}
