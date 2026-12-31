// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! A made-up PC with updates waiting, for `--demo`: it answers for the makers too, so that nothing is asked of the network and nothing is installed.

use super::sources::{self, Machine};
use super::{Done, Platform};
use crate::http::{Http, HttpError, HttpResponse};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const PACKAGE: &str = "https://dlcdnets.asus.com/demo.zip";

#[derive(Default)]
pub struct Demo {
    updated: AtomicBool,
}

fn package() -> Vec<u8> {
    let inf = "CatalogFile=demo.cat\nDriverVer=12/29/2026,2.1.5.10\n%a%=b, PCI\\VEN_8086&DEV_125C\n";
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("demo.inf", inf.as_bytes()),
        ("demo.cat", b"demo".as_slice()),
        ("AsusSetup.exe", b"demo".as_slice()),
    ] {
        // writing to memory does not fail
        let _ = w.start_file(name, zip::write::SimpleFileOptions::default());
        let _ = w.write_all(bytes);
    }
    w.finish().map(Cursor::into_inner).unwrap_or_default()
}

impl Demo {
    fn pc(&self) -> Machine {
        let intel = if self.updated.load(Ordering::Relaxed) {
            "2.1.5.10"
        } else {
            "2.1.5.7"
        };
        Machine::from_json(&json!({
            "maker": "ASUSTeK COMPUTER INC.", "board": "Demo motherboard", "bios": "1512", "build": 26100,
            "drivers": [
                {"name": "Intel(R) Ethernet Controller I226-V", "class": "NET", "provider": "Intel", "version": intel, "id": "PCI\\VEN_8086&DEV_125C"},
                {"name": "MediaTek Wi-Fi 7 Wireless LAN Card", "class": "NET", "provider": "MediaTek, Inc.", "version": "5.7.0.6054", "id": "PCI\\VEN_14C3&DEV_7927"},
                {"name": "Realtek High Definition Audio", "class": "MEDIA", "provider": "Realtek", "version": "6.0.9679.1", "id": "HDAUDIO\\FUNC_01&VEN_10EC&DEV_1168"},
                {"name": "NVIDIA GeForce RTX 5090", "class": "DISPLAY", "provider": "NVIDIA", "version": "32.0.16.2147", "id": "PCI\\VEN_10DE&DEV_2B85"}
            ],
            "programs": {"name": "AMD Chipset Software", "version": "8.09.10.2141"}
        }))
    }

    fn answer(&self, url: &str) -> Option<Vec<u8>> {
        let sha: String = Sha256::digest(package()).iter().map(|b| format!("{b:02x}")).collect();
        let file = |title: &str, version: &str, date: &str, size: &str| json!({"Title": title, "Version": version, "ReleaseDate": date, "FileSize": size, "sha256": sha, "DownloadUrl": {"Global": PACKAGE}});
        let group = |name: &str, f: Value| json!({"Name": name, "Files": [f]});
        let list = |groups: Vec<Value>| json!({"Status": "SUCCESS", "Result": {"Obj": groups}}).to_string().into_bytes();
        let m = self.pc();
        Some(if url == PACKAGE {
            package()
        } else if url == sources::asus_url("GetPDBIOS", &m) {
            list(vec![group("BIOS", file("BIOS", "2604", "2026/11/26", "13.4 MB"))])
        } else if url == sources::asus_url("GetPDDrivers", &m) {
            list(vec![
                group("LAN", file("Intel I226 LAN driver", "2.1.5.10", "2026/03/31", "5.2 MB")),
                group("Wireless", file("MTK WiFi Driver", "5.7.0.6054", "2026/07/16", "23.6 MB")),
                group("Audio", file("Realtek Audio Driver", "6.0.9888.1", "2026/05/13", "308.5 MB")),
                group("Chipset", file("AMD Chipset Driver", "8.09.10.2141", "2026/10/19", "79.6 MB")),
            ])
        } else if url == sources::NVIDIA_PRODUCTS {
            b"<LookupValue ParentID=\"131\"><Name>NVIDIA GeForce RTX 5090</Name><Value>1066</Value></LookupValue>".to_vec()
        } else if url == sources::nvidia_url(&m, (131, 1066)) {
            json!({"IDS": [{"downloadInfo": {"Version": "621.47", "ReleaseDateTime": "Tue Dec 01, 2026", "DownloadURLFileSize": "1.04 GB",
                "DetailsURL": "https://www.nvidia.com/en-us/drivers/", "DownloadURL": "https://us.download.nvidia.com/demo.exe"}}]})
            .to_string()
            .into_bytes()
        } else {
            return None;
        })
    }
}

impl Http for Demo {
    fn get_with(&self, url: &str, _accept: Option<&str>) -> Result<HttpResponse, HttpError> {
        let body = self.answer(url).ok_or(HttpError("the demo has no network".into()))?;
        Ok(HttpResponse {
            status: 200,
            content_length: Some(body.len() as u64),
            body: Box::new(Cursor::new(body)),
        })
    }
}

impl Platform for Demo {
    fn machine(&self) -> Result<Machine, String> {
        Ok(self.pc())
    }
    fn windows_updates(&self) -> Result<Value, String> {
        std::thread::sleep(Duration::from_millis(600));
        Ok(json!({"updates": [{"id": "de-00", "title": "Maker - Headset - 1.3.3.0", "model": "Gaming headset", "date": "2026-11-02"}]}))
    }
    fn install_windows_update(&self, _: &str) -> Result<Done, String> {
        std::thread::sleep(Duration::from_millis(900));
        Ok(Done::Installed)
    }
    fn workspace(&self) -> Result<PathBuf, String> {
        let name: String = crate::winapi::random_bytes(8).iter().map(|b| format!("{b:02x}")).collect();
        let dir = std::env::temp_dir().join(format!("nordath-demo-{name}"));
        std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }
    fn signer(&self, file: &Path) -> Result<String, String> {
        Ok(if file.extension().is_some_and(|e| e == "cat") {
            "CN=Microsoft Windows Hardware Compatibility Publisher, O=Microsoft Corporation".into()
        } else {
            "CN=ASUSTeK COMPUTER INC., O=ASUSTeK COMPUTER INC.".into()
        })
    }
    fn restore_point(&self) -> Result<(), String> {
        std::thread::sleep(Duration::from_millis(600));
        Ok(())
    }
    fn add_driver(&self, _: &Path) -> Result<Done, String> {
        std::thread::sleep(Duration::from_millis(900));
        self.updated.store(true, Ordering::Relaxed);
        Ok(Done::Installed)
    }
    fn run_setup(&self, _: &Path) -> Result<Done, String> {
        std::thread::sleep(Duration::from_millis(900));
        Ok(Done::Installed)
    }
}
