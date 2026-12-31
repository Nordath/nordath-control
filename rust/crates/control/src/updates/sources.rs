// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! What is installed, what the makers offer, and which goes with which. Pure: the answers come in as text, so that all of it is tested everywhere.
//!
//! ASUS and NVIDIA answer a program that asks (the same addresses their own support pages use). MSI, Gigabyte and ASRock refuse programs, and that is
//! respected: their PCs get Windows Update's drivers and a link to the maker's page.

use super::{Action, Item, Package, Standing};
use serde_json::Value;
use std::cmp::Ordering;

/// A device and the driver it runs on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// Windows' class, in capitals: `NET`, `BLUETOOTH`, `MEDIA`, `DISPLAY`, `USB`...
    pub class: String,
    pub provider: String,
    pub version: String,
    /// The hardware id: `PCI\VEN_8086&DEV_125C&SUBSYS_...`.
    pub id: String,
}

impl Device {
    /// Whether it runs on the driver that comes with Windows, whose version says nothing about the maker's.
    pub fn in_box(&self) -> bool {
        self.provider.eq_ignore_ascii_case("microsoft")
    }

    fn wireless(&self) -> bool {
        let n = self.name.to_lowercase();
        ["wi-fi", "wifi", "wireless", "802.11"].iter().any(|w| n.contains(w))
    }
}

/// What the PC is made of, as far as updates go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    pub maker: String,
    pub board: String,
    pub bios: String,
    pub bios_date: String,
    /// Windows' build number: 22000 and above is Windows 11.
    pub build: u32,
    pub drivers: Vec<Device>,
    /// Installed driver packages that are programs of their own (the chipset's): name and version.
    pub programs: Vec<(String, String)>,
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn list(v: &Value, k: &str) -> Vec<Value> {
    match v.get(k) {
        Some(Value::Array(a)) => a.clone(),
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => Vec::new(),
    }
}

impl Machine {
    pub fn from_json(v: &Value) -> Machine {
        Machine {
            maker: text(v, "maker"),
            board: text(v, "board"),
            bios: text(v, "bios"),
            bios_date: text(v, "biosDate"),
            build: v.get("build").and_then(Value::as_u64).unwrap_or(0) as u32,
            drivers: list(v, "drivers")
                .iter()
                .map(|d| Device {
                    name: text(d, "name"),
                    class: text(d, "class").to_uppercase(),
                    provider: text(d, "provider"),
                    version: text(d, "version"),
                    id: text(d, "id").to_uppercase(),
                })
                .collect(),
            programs: list(v, "programs").iter().map(|p| (text(p, "name"), text(p, "version"))).collect(),
        }
    }

    pub fn is_asus(&self) -> bool {
        self.maker.to_lowercase().contains("asus")
    }

    fn windows_11(&self) -> bool {
        self.build >= 22000
    }

    pub fn nvidia(&self) -> Option<&Device> {
        self.drivers.iter().find(|d| d.class == "DISPLAY" && d.id.contains("VEN_10DE"))
    }

    fn radeon(&self) -> Option<&Device> {
        self.drivers.iter().find(|d| d.class == "DISPLAY" && d.id.contains("VEN_1002"))
    }
}

/// Compares two versions number by number (`8.09` is `8.9`); nothing when one of them is not made of numbers.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let parts = |s: &str| -> Option<Vec<u64>> { s.trim().split('.').map(|p| p.parse().ok()).collect() };
    let (mut a, mut b) = (parts(a)?, parts(b)?);
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    Some(a.cmp(&b))
}

fn standing(installed: &str, latest: &str) -> Standing {
    match compare(installed, latest) {
        Some(Ordering::Less) => Standing::Newer,
        Some(_) => Standing::Current,
        None => Standing::Unknown,
    }
}

/// Text for the query of an address: everything but letters, digits and `-_.~` is escaped.
pub fn escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Whether an address is `https` on exactly this host (or, when it starts with a dot, on one under it). Anything unusual (a port, a user) is refused.
pub fn on_host(url: &str, host: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let at = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    if at.is_empty() || !at.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return false;
    }
    if host.starts_with('.') {
        at.len() > host.len() && at.ends_with(host)
    } else {
        at == host
    }
}

// ---------- ASUS

/// The only place ASUS packages are taken from.
pub const ASUS_FILES: &str = "dlcdnets.asus.com";
/// The only places NVIDIA drivers are taken from (`us.download.nvidia.com` and its like).
pub const NVIDIA_FILES: &str = ".download.nvidia.com";

/// `what` is `GetPDDrivers` or `GetPDBIOS`.
pub fn asus_url(what: &str, m: &Machine) -> String {
    // ASUS's numbers for 64-bit Windows 11 and 10
    let os = if m.windows_11() { 52 } else { 45 };
    format!(
        "https://www.asus.com/support/api/product.asmx/{what}?website=global&model={}&pdhashedid=&cpu=&osid={os}",
        escape(&m.board)
    )
}

/// ASUS's page for a board, where its BIOS is.
pub fn asus_page(m: &Machine) -> String {
    format!(
        "https://www.asus.com/supportonly/{}/helpdesk_bios/",
        escape(&m.board.to_lowercase())
    )
}

/// One file ASUS offers, with the category it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub category: String,
    pub title: String,
    pub package: Package,
}

/// The files in an answer of ASUS. An error when the answer is not one (the board is unknown, the service has changed).
pub fn asus_offers(json: &str) -> Result<Vec<Offer>, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| "ASUS answered something that is not a list")?;
    if text(&v, "Status") != "SUCCESS" {
        return Err("ASUS has no list for this motherboard".into());
    }
    let mut out = Vec::new();
    for group in list(v.get("Result").unwrap_or(&Value::Null), "Obj") {
        for f in list(&group, "Files") {
            let url = f.get("DownloadUrl").map(|d| text(d, "Global")).unwrap_or_default();
            let sha256 = text(&f, "sha256").to_lowercase();
            out.push(Offer {
                category: text(&group, "Name"),
                title: text(&f, "Title"),
                package: Package {
                    version: text(&f, "Version"),
                    date: text(&f, "ReleaseDate").replace('/', "-"),
                    size: text(&f, "FileSize"),
                    sha256: (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha256),
                    // the model after the "?" is only for ASUS's statistics
                    url: url.split('?').next().unwrap_or("").to_string(),
                },
            });
        }
    }
    Ok(out)
}

/// Which of ASUS's files is for which device: the category and the words of its title on one side, the device on the other.
struct Rule {
    category: &'static str,
    /// One of these words is in the title.
    title: &'static [&'static str],
    class: &'static str,
    /// One of these is in the hardware id, or the provider's name starts with `provider`.
    ids: &'static [&'static str],
    provider: &'static str,
    /// Whether the device is a wireless one, when that tells two of a maker apart.
    wireless: Option<bool>,
    kind: &'static str,
    /// The package is a program of its own, not a bare driver.
    setup: bool,
}

const RULES: &[Rule] = &[
    Rule {
        category: "LAN",
        title: &["intel"],
        class: "NET",
        ids: &["VEN_8086"],
        provider: "intel",
        wireless: Some(false),
        kind: "Network",
        setup: false,
    },
    Rule {
        category: "LAN",
        title: &["marvell", "aquantia"],
        class: "NET",
        ids: &["VEN_1D6A", "VEN_11AB"],
        provider: "marvell",
        wireless: Some(false),
        kind: "Network",
        setup: false,
    },
    Rule {
        category: "LAN",
        title: &["realtek"],
        class: "NET",
        ids: &["VEN_10EC"],
        provider: "realtek",
        wireless: Some(false),
        kind: "Network",
        setup: false,
    },
    Rule {
        category: "Wireless",
        title: &["mtk", "mediatek"],
        class: "NET",
        ids: &["VEN_14C3"],
        provider: "mediatek",
        wireless: None,
        kind: "Wi-Fi",
        setup: false,
    },
    Rule {
        category: "Wireless",
        title: &["qca", "qualcomm"],
        class: "NET",
        ids: &["VEN_17CB", "VEN_168C"],
        provider: "qualcomm",
        wireless: None,
        kind: "Wi-Fi",
        setup: false,
    },
    Rule {
        category: "Wireless",
        title: &["intel"],
        class: "NET",
        ids: &["VEN_8086"],
        provider: "intel",
        wireless: Some(true),
        kind: "Wi-Fi",
        setup: false,
    },
    Rule {
        category: "Wireless",
        title: &["realtek", "rtk"],
        class: "NET",
        ids: &["VEN_10EC"],
        provider: "realtek",
        wireless: Some(true),
        kind: "Wi-Fi",
        setup: false,
    },
    Rule {
        category: "Bluetooth",
        title: &["mtk", "mediatek"],
        class: "BLUETOOTH",
        ids: &["VID_0E8D"],
        provider: "mediatek",
        wireless: None,
        kind: "Bluetooth",
        setup: false,
    },
    Rule {
        category: "Bluetooth",
        title: &["qca", "qualcomm"],
        class: "BLUETOOTH",
        ids: &["VID_0CF3"],
        provider: "qualcomm",
        wireless: None,
        kind: "Bluetooth",
        setup: false,
    },
    Rule {
        category: "Bluetooth",
        title: &["intel"],
        class: "BLUETOOTH",
        ids: &["VID_8087"],
        provider: "intel",
        wireless: None,
        kind: "Bluetooth",
        setup: false,
    },
    Rule {
        category: "Bluetooth",
        title: &["realtek", "rtk"],
        class: "BLUETOOTH",
        ids: &["VID_0BDA"],
        provider: "realtek",
        wireless: None,
        kind: "Bluetooth",
        setup: false,
    },
    Rule {
        category: "USB",
        title: &["ite"],
        class: "USB",
        ids: &["VEN_ITE"],
        provider: "ite",
        wireless: None,
        kind: "USB-C",
        setup: false,
    },
    Rule {
        category: "USB",
        title: &["realtek"],
        class: "USB",
        ids: &["VEN_RTK"],
        provider: "realtek",
        wireless: None,
        kind: "USB-C",
        setup: false,
    },
    Rule {
        category: "Audio",
        title: &["realtek"],
        class: "MEDIA",
        ids: &["VEN_10EC"],
        provider: "realtek",
        wireless: None,
        kind: "Audio",
        setup: true,
    },
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// The network chips a title names (`i226`, `x550`): a driver for one is not for another.
fn chips(words: &[String]) -> Vec<&String> {
    words
        .iter()
        .filter(|w| w.len() == 4 && matches!(w.as_bytes()[0], b'i' | b'x') && w[1..].bytes().all(|b| b.is_ascii_digit()))
        .collect()
}

impl Rule {
    fn takes(&self, d: &Device) -> bool {
        d.class == self.class
            && self.wireless.is_none_or(|w| w == d.wireless())
            && (self.ids.iter().any(|i| d.id.contains(i)) || d.provider.to_lowercase().starts_with(self.provider))
    }

    fn offers(&self, o: &Offer, d: &Device) -> bool {
        let title = words(&o.title);
        let name = words(&d.name);
        let named = chips(&title);
        o.category.eq_ignore_ascii_case(self.category)
            && self.title.iter().any(|w| title.iter().any(|t| t == w))
            && (named.is_empty() || named.iter().any(|c| name.contains(c)))
    }
}

/// The highest version among some offers (ASUS lists a file again under a new date now and then).
fn best<'a>(offers: impl Iterator<Item = &'a Offer>) -> Option<&'a Offer> {
    offers.filter(|o| compare(&o.package.version, "0").is_some()).reduce(|a, b| {
        if compare(&a.package.version, &b.package.version) == Some(Ordering::Less) {
            b
        } else {
            a
        }
    })
}

/// What can be done with a file of ASUS: installed when it has a checksum and is where ASUS keeps its files, else only looked at.
fn asus_action(p: &Package, setup: bool, page: &str) -> Action {
    if p.sha256.is_none() || !on_host(&p.url, ASUS_FILES) {
        Action::Page(page.to_string())
    } else if setup {
        Action::Setup(p.clone())
    } else {
        Action::Driver(p.clone())
    }
}

/// Everything ASUS offers for what is in this PC, the BIOS first.
pub fn asus_items(m: &Machine, drivers: &[Offer], bios: &[Offer]) -> Vec<Item> {
    let page = asus_page(m);
    let mut out = Vec::new();
    if let Some(b) = best(bios.iter().filter(|o| o.category.eq_ignore_ascii_case("BIOS"))) {
        out.push(Item {
            id: "asus-bios".into(),
            kind: "BIOS".into(),
            name: m.board.clone(),
            source: "ASUS".into(),
            installed: m.bios.clone(),
            latest: b.package.version.clone(),
            date: b.package.date.clone(),
            size: b.package.size.clone(),
            standing: standing(&m.bios, &b.package.version),
            // never installed from here: a BIOS that stops half way leaves a PC that does not start
            action: Action::Page(page.clone()),
            note: "Shown, never installed from here. Update it from the BIOS itself (EZ Flash), with the file from ASUS's page.".into(),
        });
    }
    for (n, rule) in RULES.iter().enumerate() {
        // one line per maker and kind: two identical network ports share a driver
        let Some(d) = m.drivers.iter().find(|d| rule.takes(d)) else {
            continue;
        };
        let Some(o) = best(drivers.iter().filter(|o| rule.offers(o, d))) else {
            continue;
        };
        out.push(Item {
            id: format!("asus-{n}"),
            kind: rule.kind.into(),
            name: d.name.clone(),
            source: "ASUS".into(),
            installed: d.version.clone(),
            latest: o.package.version.clone(),
            date: o.package.date.clone(),
            size: o.package.size.clone(),
            standing: if d.in_box() {
                Standing::Unknown
            } else {
                standing(&d.version, &o.package.version)
            },
            action: asus_action(&o.package, rule.setup, &page),
            note: if d.in_box() {
                "It runs on the driver that comes with Windows.".into()
            } else {
                String::new()
            },
        });
    }
    for (id, word, program) in [
        ("asus-amd-chipset", "amd", "amd chipset software"),
        ("asus-intel-chipset", "intel", "chipset device software"),
    ] {
        let offers = drivers.iter().filter(|o| {
            let t = words(&o.title);
            o.category.eq_ignore_ascii_case("Chipset") && t.iter().any(|w| w == word) && t.iter().any(|w| w == "chipset")
        });
        let Some(o) = best(offers) else { continue };
        let have = m.programs.iter().find(|(n, _)| n.to_lowercase().contains(program));
        out.push(Item {
            id: id.into(),
            kind: "Chipset".into(),
            name: if word == "amd" {
                "AMD chipset drivers".into()
            } else {
                "Intel chipset drivers".into()
            },
            source: "ASUS".into(),
            installed: have.map(|(_, v)| v.clone()).unwrap_or_default(),
            latest: o.package.version.clone(),
            date: o.package.date.clone(),
            size: o.package.size.clone(),
            standing: have.map_or(Standing::Unknown, |(_, v)| standing(v, &o.package.version)),
            action: asus_action(&o.package, true, &page),
            note: if have.is_none() {
                "The package is not installed as a whole on this PC.".into()
            } else {
                String::new()
            },
        });
    }
    out
}

// ---------- NVIDIA

pub const NVIDIA_PRODUCTS: &str = "https://www.nvidia.com/Download/API/lookupValueSearch.aspx?TypeID=3";
pub const NVIDIA_PAGE: &str = "https://www.nvidia.com/en-us/drivers/";

/// NVIDIA's own number for the version Windows gives: `32.0.16.2147` is `621.47`.
pub fn nvidia_version(windows: &str) -> Option<String> {
    let digits: String = {
        let mut parts = windows.rsplit('.');
        let last = parts.next()?;
        format!("{}{:0>4}", parts.next()?, last)
    };
    if digits.len() < 5 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let five = &digits[digits.len() - 5..];
    Some(format!("{}.{}", five[..3].trim_start_matches('0'), &five[3..]))
}

/// The series and the product numbers of a card in NVIDIA's list.
pub fn nvidia_product(xml: &str, card: &str) -> Option<(u32, u32)> {
    let plain = |s: &str| s.trim().to_lowercase().replace("nvidia ", "");
    let between = |s: &str, a: &str, b: &str| -> Option<String> {
        let at = s.find(a)? + a.len();
        Some(s[at..at + s[at..].find(b)?].to_string())
    };
    xml.split("<LookupValue ").skip(1).find_map(|v| {
        if plain(&between(v, "<Name>", "</Name>")?) != plain(card) {
            return None;
        }
        Some((
            between(v, "ParentID=\"", "\"")?.parse().ok()?,
            between(v, "<Value>", "</Value>")?.parse().ok()?,
        ))
    })
}

pub fn nvidia_url(m: &Machine, (series, product): (u32, u32)) -> String {
    let os = if m.windows_11() { 135 } else { 57 };
    format!(
        "https://gfwsl.geforce.com/services_toolkit/services/com/nvidia/services/AjaxDriverService.php?func=DriverManualLookup&psfid={series}&pfid={product}&osID={os}&languageCode=1033&beta=0&isWHQL=1&dltype=-1&dch=1&upCRD=0&sort1=0&numberOfResults=1"
    )
}

pub fn nvidia_item(card: &Device, json: &str) -> Result<Item, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| "NVIDIA answered something that is not a list")?;
    let info = v
        .pointer("/IDS/0/downloadInfo")
        .ok_or("NVIDIA has no driver for this card in its list")?;
    let latest = text(info, "Version");
    if compare(&latest, "0").is_none() {
        return Err("NVIDIA gave no version".into());
    }
    let installed = if card.in_box() { None } else { nvidia_version(&card.version) };
    let url = text(info, "DownloadURL");
    let page = text(info, "DetailsURL");
    Ok(Item {
        id: "nvidia".into(),
        kind: "Graphics".into(),
        name: card.name.clone(),
        source: "NVIDIA".into(),
        standing: installed.as_deref().map_or(Standing::Unknown, |i| standing(i, &latest)),
        installed: installed.unwrap_or_default(),
        date: nvidia_date(&text(info, "ReleaseDateTime")),
        size: text(info, "DownloadURLFileSize"),
        action: if on_host(&url, NVIDIA_FILES) {
            Action::Nvidia(Package {
                version: latest.clone(),
                url,
                ..Package::default()
            })
        } else {
            Action::Page(if on_host(&page, "www.nvidia.com") {
                page
            } else {
                NVIDIA_PAGE.into()
            })
        },
        latest,
        note: String::new(),
    })
}

/// `Tue Dec 01, 2026` as `2026-12-01`.
fn nvidia_date(s: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let p: Vec<&str> = s.split([' ', ',']).filter(|p| !p.is_empty()).collect();
    match p[..] {
        [_, month, day, year] => match MONTHS.iter().position(|m| *m == month) {
            Some(n) => format!("{year}-{:02}-{day:0>2}", n + 1),
            None => String::new(),
        },
        _ => String::new(),
    }
}

// ---------- Windows Update and the other makers

/// The drivers Windows Update has and has not installed.
pub fn windows_items(v: &Value) -> Vec<Item> {
    list(v, "updates")
        .iter()
        .filter_map(|u| {
            let (id, title) = (text(u, "id"), text(u, "title"));
            // the id is given back to Windows: only the shape of one is taken
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
                return None;
            }
            let model = text(u, "model");
            Some(Item {
                kind: "Driver".into(),
                name: if model.is_empty() { title.clone() } else { model },
                source: "Windows Update".into(),
                installed: String::new(),
                latest: title
                    .rsplit(' ')
                    .next()
                    .map(|w| w.trim_matches(['(', ')']))
                    .filter(|w| w.contains('.') && compare(w, "0").is_some())
                    .unwrap_or("")
                    .to_string(),
                date: text(u, "date"),
                size: text(u, "size"),
                standing: Standing::Newer,
                action: Action::Windows(id.clone()),
                note: title,
                id: format!("wu-{id}"),
            })
        })
        .collect()
}

/// The support page of each maker, for the PCs whose maker does not answer programs.
const MAKERS: &[(&str, &str, &str)] = &[
    ("asus", "ASUS", "https://www.asus.com/support/download-center/"),
    ("micro-star", "MSI", "https://www.msi.com/support/download"),
    ("msi", "MSI", "https://www.msi.com/support/download"),
    ("gigabyte", "Gigabyte", "https://www.gigabyte.com/Support"),
    ("asrock", "ASRock", "https://www.asrock.com/support/index.asp"),
    ("biostar", "Biostar", "https://www.biostar.com.tw/app/en/support/download.php"),
    ("nzxt", "NZXT", "https://support.nzxt.com/"),
    ("evga", "EVGA", "https://www.evga.com/support/download/"),
    ("dell", "Dell", "https://www.dell.com/support/home"),
    ("alienware", "Dell", "https://www.dell.com/support/home"),
    ("hewlett", "HP", "https://support.hp.com/drivers"),
    ("hp", "HP", "https://support.hp.com/drivers"),
    ("lenovo", "Lenovo", "https://pcsupport.lenovo.com/"),
    ("acer", "Acer", "https://www.acer.com/us-en/support/drivers-and-manuals"),
    ("razer", "Razer", "https://mysupport.razer.com/"),
    ("framework", "Framework", "https://knowledgebase.frame.work/"),
    ("intel", "Intel", "https://www.intel.com/content/www/us/en/support/detect.html"),
];

/// The BIOS line of a board whose maker's list cannot be read.
pub fn maker_item(m: &Machine) -> Option<Item> {
    let maker = m.maker.to_lowercase();
    let (_, name, page) = MAKERS.iter().find(|(w, _, _)| maker.starts_with(w))?;
    Some(Item {
        id: "maker".into(),
        kind: "BIOS".into(),
        name: format!("{} {}", name, m.board),
        source: name.to_string(),
        installed: m.bios.clone(),
        latest: String::new(),
        date: String::new(),
        size: String::new(),
        standing: Standing::Unknown,
        action: Action::Page(page.to_string()),
        note: format!("{name}'s list could not be read by a program. Compare your version with the one on its page."),
    })
}

/// A Radeon's line: AMD has no list a program may read.
pub fn radeon_item(m: &Machine) -> Option<Item> {
    let d = m.radeon()?;
    Some(Item {
        id: "amd".into(),
        kind: "Graphics".into(),
        name: d.name.clone(),
        source: "AMD".into(),
        installed: d.version.clone(),
        latest: String::new(),
        date: String::new(),
        size: String::new(),
        standing: Standing::Unknown,
        action: Action::Page("https://www.amd.com/en/support/download/drivers.html".into()),
        note: "AMD's list cannot be read by a program: its page finds the newest driver.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed from ASUS's real answers for a ProArt X870E-CREATOR WIFI (December 2026).
    const DRIVERS: &str = include_str!("fixtures/asus-drivers.json");
    const BIOS: &str = include_str!("fixtures/asus-bios.json");
    const INVENTORY: &str = include_str!("fixtures/inventory.json");

    fn machine() -> Machine {
        Machine::from_json(&serde_json::from_str(INVENTORY).unwrap())
    }

    fn items(m: &Machine) -> Vec<Item> {
        asus_items(m, &asus_offers(DRIVERS).unwrap(), &asus_offers(BIOS).unwrap())
    }

    fn of<'a>(items: &'a [Item], name: &str) -> &'a Item {
        items
            .iter()
            .find(|i| i.name.contains(name))
            .unwrap_or_else(|| panic!("{name} is not in {items:#?}"))
    }

    #[test]
    fn versions_are_compared_by_their_numbers() {
        assert_eq!(compare("2.1.5.7", "2.1.5.10"), Some(Ordering::Less));
        assert_eq!(compare("8.09.10.2141", "8.9.10.2141"), Some(Ordering::Equal));
        assert_eq!(compare("1.2", "1.2.0.0"), Some(Ordering::Equal));
        assert_eq!(compare("F31", "F32"), None);
        assert_eq!(compare("", "1"), None);
    }

    #[test]
    fn each_device_is_compared_with_the_package_made_for_it() {
        let items = items(&machine());
        let of = |n| of(&items, n);
        assert_eq!(items[0].kind, "BIOS");
        assert_eq!(
            (items[0].installed.as_str(), items[0].latest.as_str(), items[0].standing),
            ("1512", "2604", Standing::Newer)
        );
        let intel = of("I226-V");
        assert_eq!((intel.latest.as_str(), intel.standing), ("2.1.5.10", Standing::Newer));
        assert!(matches!(&intel.action, Action::Driver(p) if p.sha256.is_some() && p.url.ends_with(".zip")));
        for (name, version) in [
            ("AQtion", "3.1.11.0"),
            ("MT7927", "5.7.0.6054"),
            ("MediaTek Bluetooth Adapter", "1.1147.0.610"),
            ("Realtek High Definition Audio", "6.0.9888.1"),
            ("Realtek UcmCx", "10.0.28000.118"),
            ("ITE USB Connector", "2.3.8.21"),
            ("AMD chipset", "8.09.10.2141"),
        ] {
            assert_eq!(
                (of(name).latest.as_str(), of(name).standing),
                (version, Standing::Current),
                "{name}"
            );
        }
        assert!(matches!(of("AMD chipset").action, Action::Setup(_)));
        assert!(matches!(of("Realtek High Definition Audio").action, Action::Setup(_)));
        // what ASUS lists for the other wireless card of this board is not offered
        assert!(items.iter().all(|i| i.latest != "3.1.0.1571"));
    }

    #[test]
    fn the_bios_is_never_something_to_install() {
        assert!(
            matches!(&items(&machine())[0].action, Action::Page(p) if p == "https://www.asus.com/supportonly/proart%20x870e-creator%20wifi/helpdesk_bios/")
        );
    }

    #[test]
    fn a_package_without_a_checksum_or_from_elsewhere_is_only_a_link() {
        let mut offers = asus_offers(DRIVERS).unwrap();
        for o in &mut offers {
            o.package.sha256 = None;
        }
        assert!(asus_items(&machine(), &offers, &[])
            .iter()
            .all(|i| matches!(i.action, Action::Page(_))));
        let mut offers = asus_offers(DRIVERS).unwrap();
        for o in &mut offers {
            o.package.url = o.package.url.replace("dlcdnets.asus.com", "dlcdnets.asus.com.example.net");
        }
        assert!(asus_items(&machine(), &offers, &[])
            .iter()
            .all(|i| matches!(i.action, Action::Page(_))));
    }

    #[test]
    fn a_driver_for_another_network_chip_is_not_offered() {
        let mut m = machine();
        for d in &mut m.drivers {
            d.name = d.name.replace("I226-V", "I219-V");
        }
        assert!(!items(&m).iter().any(|i| i.name.contains("I219")));
    }

    #[test]
    fn windows_own_driver_is_not_compared_by_number() {
        let mut m = machine();
        let d = m.drivers.iter_mut().find(|d| d.name.contains("I226")).unwrap();
        (d.provider, d.version) = ("Microsoft".into(), "10.0.26100.1".into());
        let items = items(&m);
        assert_eq!(of(&items, "I226").standing, Standing::Unknown);
    }

    #[test]
    fn only_the_makers_own_addresses_are_taken() {
        assert!(on_host("https://dlcdnets.asus.com/pub/a.zip", ASUS_FILES));
        assert!(on_host("https://us.download.nvidia.com/Windows/a.exe", NVIDIA_FILES));
        for bad in [
            "http://dlcdnets.asus.com/a.zip",
            "https://dlcdnets.asus.com.evil.net/a.zip",
            "https://dlcdnets.asus.com@evil.net/a.zip",
            "https://dlcdnets.asus.com:444/a.zip",
            "https://evil.net/dlcdnets.asus.com",
            "https://evil.net\\.download.nvidia.com/a",
            "https://evildownload.nvidia.com/a",
        ] {
            assert!(!on_host(bad, ASUS_FILES) && !on_host(bad, NVIDIA_FILES), "{bad}");
        }
    }

    #[test]
    fn nvidias_versions_and_products_are_read() {
        assert_eq!(nvidia_version("32.0.16.2147").as_deref(), Some("621.47"));
        assert_eq!(nvidia_version("31.0.15.5186").as_deref(), Some("551.86"));
        assert_eq!(nvidia_version("nothing"), None);
        let xml = "<x><LookupValue ParentID=\"131\"><Name>NVIDIA GeForce RTX 5090 D</Name><Value>1067</Value></LookupValue>\
                   <LookupValue ParentID=\"131\"><Name>NVIDIA GeForce RTX 5090</Name><Value>1066</Value></LookupValue></x>";
        assert_eq!(nvidia_product(xml, "NVIDIA GeForce RTX 5090"), Some((131, 1066)));
        assert_eq!(nvidia_product(xml, "NVIDIA GeForce RTX 4090"), None);
        let m = machine();
        let card = m.nvidia().unwrap();
        let json = |url: &str| {
            format!("{{\"IDS\":[{{\"downloadInfo\":{{\"Version\":\"630.10\",\"ReleaseDateTime\":\"Tue Dec 01, 2026\",\"DownloadURL\":\"{url}\"}}}}]}}")
        };
        let i = nvidia_item(card, &json("https://us.download.nvidia.com/a.exe")).unwrap();
        assert_eq!(
            (i.installed.as_str(), i.latest.as_str(), i.date.as_str(), i.standing),
            ("621.47", "630.10", "2026-12-01", Standing::Newer)
        );
        assert!(matches!(i.action, Action::Nvidia(_)));
        assert!(matches!(
            nvidia_item(card, &json("https://example.net/a.exe")).unwrap().action,
            Action::Page(_)
        ));
        assert!(nvidia_item(card, "{\"IDS\":[]}").is_err());
    }

    #[test]
    fn windows_update_is_listed_and_a_strange_id_is_not() {
        let v = serde_json::json!({"updates": [
            {"id": "0a1b2c3d-0000-4000-8000-000000000001", "title": "SteelSeries ApS SoftwareComponent Driver Update (1.3.3.0)", "model": "SteelSeries GG Component Device"},
            {"id": "x'; Remove-Item C:\\", "title": "no"}]});
        let items = windows_items(&v);
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].name.as_str(), items[0].latest.as_str()),
            ("SteelSeries GG Component Device", "1.3.3.0")
        );
        // one alone comes as an object
        assert_eq!(
            windows_items(&serde_json::json!({"updates": {"id": "ab-1", "title": "t"}})).len(),
            1
        );
    }

    #[test]
    fn a_pc_of_another_make_gets_its_makers_page() {
        for (maker, name) in [
            ("Micro-Star International Co., Ltd.", "MSI"),
            ("Gigabyte Technology Co., Ltd.", "Gigabyte"),
            ("ASRock", "ASRock"),
            ("HP", "HP"),
        ] {
            let m = Machine {
                maker: maker.into(),
                board: "B".into(),
                bios: "F31".into(),
                ..Machine::default()
            };
            let i = maker_item(&m).unwrap();
            assert_eq!(i.source, name);
            assert!(matches!(&i.action, Action::Page(p) if p.starts_with("https://")));
        }
        assert!(maker_item(&Machine::default()).is_none());
    }

    #[test]
    fn an_answer_that_is_not_a_list_is_an_error() {
        assert!(asus_offers("<html>").is_err());
        assert!(asus_offers("{\"Status\":\"FAIL\"}").is_err());
        assert_eq!(asus_offers("{\"Status\":\"SUCCESS\",\"Result\":{\"Obj\":[]}}"), Ok(vec![]));
    }
}
