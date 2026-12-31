// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! The updates' [`Platform`] on Windows. The lists, Windows Update, the signatures and the restore point are asked of Windows through its PowerShell; what
//! varies (a path, an id) is handed over in the environment, never written into a script. Drivers are installed by Windows' own `pnputil`.

use super::sources::Machine;
use super::{Done, Platform};
use crate::winapi::{powershell, system_folder};
use serde_json::Value;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{LocalFree, FALSE};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

pub struct Windows;

const INVENTORY: &str = r"
$d=@(Get-CimInstance Win32_PnPSignedDriver | Where-Object { $_.DriverVersion -and $_.HardWareID -match '^(PCI|USB|HDAUDIO|ACPI|SWC)\\' } | ForEach-Object {
  [pscustomobject]@{name=$_.DeviceName;class=$_.DeviceClass;provider=$_.DriverProviderName;version=$_.DriverVersion;id=$_.HardWareID} })
$p=@(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*' |
  Where-Object { $_.DisplayName -match 'chipset' } | ForEach-Object { [pscustomobject]@{name=$_.DisplayName;version=$_.DisplayVersion} })
$b=Get-CimInstance Win32_BIOS; $m=Get-CimInstance Win32_BaseBoard
ConvertTo-Json -Compress -Depth 3 -InputObject ([pscustomobject]@{maker=$m.Manufacturer;board=$m.Product;bios=$b.SMBIOSBIOSVersion;
  biosDate=$(if($b.ReleaseDate){$b.ReleaseDate.ToString('yyyy-MM-dd')});build=[Environment]::OSVersion.Version.Build;drivers=$d;programs=$p})";

const SEARCH: &str = r#"
$ErrorActionPreference='Stop'
$r=(New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher().Search("IsInstalled=0 and IsHidden=0 and Type='Driver'")
$u=@($r.Updates | ForEach-Object { [pscustomobject]@{id=$_.Identity.UpdateID;title=$_.Title;model=$_.DriverModel;date=$(if($_.DriverVerDate){$_.DriverVerDate.ToString('yyyy-MM-dd')})} })
ConvertTo-Json -Compress -Depth 3 -InputObject ([pscustomobject]@{updates=$u})"#;

/// Prints the result: 2 is done, then whether Windows wants a restart.
const INSTALL: &str = r#"
$ErrorActionPreference='Stop'
$s=New-Object -ComObject Microsoft.Update.Session
$c=New-Object -ComObject Microsoft.Update.UpdateColl
foreach($u in $s.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver'").Updates){ if($u.Identity.UpdateID -eq $env:NC_ID){
  if(-not $u.EulaAccepted){ throw 'it has terms to accept first: install it from the settings of Windows Update' }
  [void]$c.Add($u) } }
if($c.Count -ne 1){ throw 'Windows Update no longer offers it' }
$d=$s.CreateUpdateDownloader(); $d.Updates=$c
if($d.Download().ResultCode -ne 2){ throw 'Windows Update could not download it' }
$i=$s.CreateUpdateInstaller(); $i.Updates=$c
$r=$i.Install()
if($r.ResultCode -ne 2){ throw ('Windows Update answered 0x{0:X8}' -f $r.GetUpdateResult(0).HResult) }
if($r.RebootRequired){'restart'}else{'done'}"#;

const SIGNER: &str = r"
$ErrorActionPreference='Stop'
$s=Get-AuthenticodeSignature -LiteralPath $env:NC_FILE
if($s.Status -ne 'Valid'){ throw 'Windows does not find its signature good' }
$s.SignerCertificate.Subject";

/// A restore point is new, or less than a day old (Windows makes no more than one a day this way).
const RESTORE: &str = r"
$ErrorActionPreference='Stop'
Checkpoint-Computer -Description 'Before a driver update (Nordath Control)' -RestorePointType DEVICE_DRIVER_INSTALL -WarningAction SilentlyContinue
$p=Get-ComputerRestorePoint | Sort-Object SequenceNumber | Select-Object -Last 1
if(-not $p -or ((Get-Date)-[Management.ManagementDateTimeConverter]::ToDateTime($p.CreationTime)).TotalHours -gt 24){ throw 'Windows made none' }";

/// Only the system and administrators, whoever else may be signed in; nothing is inherited from the folder above.
const ADMINS_ONLY: &str = "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn json(text: &str) -> Result<Value, String> {
    serde_json::from_str(text.trim_start_matches('\u{feff}').trim()).map_err(|_| "Windows gave no readable answer".into())
}

/// Runs a program to its end; `window` when the player is meant to see it.
fn run(program: &Path, args: &[&std::ffi::OsStr], window: bool) -> Result<i32, String> {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.args(args);
    if let Some(dir) = program.parent() {
        c.current_dir(dir);
    }
    if !window {
        c.creation_flags(0x0800_0000);
    }
    c.status()
        .map(|s| s.code().unwrap_or(-1))
        .map_err(|e| format!("it could not be started ({e})"))
}

impl Platform for Windows {
    fn machine(&self) -> Result<Machine, String> {
        powershell(INVENTORY, &[]).and_then(|t| json(&t)).map(|v| Machine::from_json(&v))
    }

    fn windows_updates(&self) -> Result<Value, String> {
        powershell(SEARCH, &[]).and_then(|t| json(&t))
    }

    fn install_windows_update(&self, id: &str) -> Result<Done, String> {
        let said = powershell(INSTALL, &[("NC_ID", id.as_ref())])?;
        Ok(if said.trim() == "restart" {
            Done::RestartNeeded
        } else {
            Done::Installed
        })
    }

    fn workspace(&self) -> Result<PathBuf, String> {
        let name: String = crate::winapi::random_bytes(16).iter().map(|b| format!("{b:02x}")).collect();
        // beside System32: users may add to this folder, but not rename or remove what is not theirs
        let dir = system_folder()
            .parent()
            .ok_or("Windows has no folder")?
            .join("Temp")
            .join(format!("NordathControl-{name}"));
        let (path, sddl) = (wide(&dir.to_string_lossy()), wide(ADMINS_ONLY));
        unsafe {
            let mut descriptor = std::ptr::null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut())
                == 0
            {
                return Err("a protected folder could not be made".into());
            }
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: FALSE,
            };
            // it fails when something of that name is there already, which nobody can have guessed
            let made = CreateDirectoryW(path.as_ptr(), &attributes);
            LocalFree(descriptor);
            if made == 0 {
                return Err("a protected folder could not be made (is Nordath Control running as administrator?)".into());
            }
        }
        Ok(dir)
    }

    fn signer(&self, file: &Path) -> Result<String, String> {
        powershell(SIGNER, &[("NC_FILE", file.as_os_str())]).map(|s| s.trim().to_string())
    }

    fn restore_point(&self) -> Result<(), String> {
        powershell(RESTORE, &[]).map(|_| ())
    }

    fn add_driver(&self, inf: &Path) -> Result<Done, String> {
        match run(
            &system_folder().join("pnputil.exe"),
            &["/add-driver".as_ref(), inf.as_os_str(), "/install".as_ref()],
            false,
        )? {
            0 => Ok(Done::Installed),
            // ERROR_SUCCESS_REBOOT_REQUIRED, ERROR_SUCCESS_REBOOT_INITIATED
            3010 | 1641 => Ok(Done::RestartNeeded),
            // ERROR_NO_MORE_ITEMS: added, and no device takes it over the one it has
            259 => Ok(Done::Kept),
            n => Err(format!("Windows refused the driver (code {n})")),
        }
    }

    fn run_setup(&self, exe: &Path) -> Result<Done, String> {
        match run(exe, &[], true)? {
            3010 | 1641 => Ok(Done::RestartNeeded),
            0 | 1 => Ok(Done::Installed),
            // a setup closed by the player ends with a code of its own: said, not judged
            n => Err(format!(
                "its setup ended with code {n}, as it does when it is closed before its end"
            )),
        }
    }
}
