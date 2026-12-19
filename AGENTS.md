# Nordath Control

A Windows control centre for a PC (the former "Unplug"): sensors, fan control (curves, profiles, a learned "Smart" mode), a liquid cooler, lights
(scenes, effects, lights that follow a temperature), screen brightness, warnings, an MCP server for AI assistants, and a list of USB devices it can
turn off (and on) so no application can read them (joysticks that drive games on their own). It manages everything itself: the only third-party piece
is the PawnIO driver, offered with one click. The GitHub repository is `Nordath/nordath-control`, and the
update check reads its releases. Same build and release system as the Cairn launcher. The look is a dark control tool's: warm stone (a little warmth, no blue), hairlines, one accent (pine green), all in the variables at the top of `web/app.css`, which are meant to be reused as they are on a website. No decorative drawings or hidden shapes. The logo follows Nordath's rules: Plus Jakarta Sans Bold, white on dark, never recoloured or redrawn.

## Rules

- Conventional Commits: `<type>(<scope>): <imperative summary>`, lowercase, subject at most 72 characters, no ending period (`nordath-dev/docs/COMMITS.md`). `docs`, `chore` and `style` commits end with `[skip ci]`; `feat`, `fix` and `perf` never do.
- No `Co-Authored-By` trailer and no AI attribution anywhere (commits, code, docs, pull requests). A commit is authored by the person running the session, with the repo's own git identity.
- No em dashes anywhere. Use a hyphen. Simple, professional wording.
- Tests for every change (`cargo test`). Never lower a test to make it pass.
- Never commit secrets, keys or `%APPDATA%` files; never print them.
- Work on `staging`; `main` only receives what is released. A release is a bare `X.Y.Z` tag on `main` (see Releases and versions).
- Hooks: `git config core.hooksPath .githooks` after a clone. `commit-msg` refuses a bad subject or an AI attribution, `pre-push` runs `scripts/check.sh`. Do not skip them with `--no-verify`.
- This repo is one of the Nordath repos listed in `nordath-dev/AGENTS.md`: keep the layout, the README and these rules in step with the others.

## Commands

- `scripts/check.sh`: format, lints (also for Windows when the target is installed), tests, and the copy rules. Run it before every commit.
- `cd rust && cargo build --release`: the exe. `nordath-control --demo` shows the pages with made-up hardware (Linux too).
- `tools/Build-Release.ps1`: the release exe (CI runs it on a tag).

## Layout

| Path | What it is |
| --- | --- |
| `rust/crates/control/src/device.rs` | the device model and the rules: categories, hubs, composite devices (`group` adds the interfaces' ids to their device) |
| `rust/crates/control/src/update_check.rs`, `http.rs`, `ui/update.rs` | the update, as the launcher's: `update.json` of the latest release (then the API), the download checked against its SHA-256, the exe replaced and started again with `--relaunch` |
| `rust/crates/control/src/winapi.rs` | the tray icon (its tooltip shows the temperatures, `notify` shows a Windows notification), "Start with Windows" (a scheduled task `NordathControl`, `--background`, highest privileges, written as UTF-16 XML), administrator check, the tray icon and its menu, opening the interface as a Chrome (else Edge) `--app` window started with the shell's token, not Nordath Control's administrator one (`open_window`), one copy at a time (a second start opens the first one's window through `%LOCALAPPDATA%\Nordath Control\ui.url`), a small log (`helm.log`) |
| `rust/crates/control/src/backend.rs` | `Backend` trait: Windows' SetupAPI (`DIF_PROPERTYCHANGE`, `DICS_DISABLE` / `DICS_ENABLE`) with two ways to turn a device off (`How`: `InputOnly` disables the `HID\` nodes under the USB device so it keeps its power and lights, controllers use it; `Whole` disables the device itself), and a `Demo` list |
| `rust/crates/control/src/hardware/` | `Hardware` trait (sensors, fans, lights) with `Demo` and, on Windows, `System`: processor and memory load, plus an NVIDIA card through `nvml.dll` (loaded by hand; temperature, load, power, fan speed and fan control). A new make of device is one more implementation. No driver of Nordath Control's own |
| `rust/crates/control/src/hardware/superio.rs`, `pawnio.rs`, `driver.rs` | the motherboard's Nuvoton Super I/O chip (fan tachometers, fan outputs, board and socket temperatures), read only. `superio.rs` is pure (the `Io` trait, tested with a made-up chip); `pawnio.rs` (Windows) loads PawnIO's `PawnIOLib.dll`, gives it the bundled `assets/pawnio/LpcIO.bin` (LGPL-2.1, from `namazso/PawnIO.Modules`) and takes the `Global\\Access_ISABUS.HTP.Method` mutex around every access; `driver.rs` downloads the installer of one pinned PawnIO release (URL and SHA-256 in the file, never "latest"), and it is run with `-install -silent` when the player clicks the button on the Fans or Cooling page. Writing a fan is not done yet |
| `rust/crates/control/src/hardware/sdk.rs`, `aura.rs`, `effects.rs` | lighting. `sdk.rs` drives ASUS's own Aura SDK (COM, `aura.sdk.1`, installed with Armoury Crate; needs admin) for the motherboard, the memory and the ARGB headers, on a thread of its own that also draws breathing and rainbow at 10 fps; it takes control (`SwitchMode`) only when the player first sets something and gives it back (`ReleaseControl`) on exit. `aura.rs` is the raw-HID fallback for the board's controller (`0B05:19AF`) when the SDK is not installed. `effects.rs` has the pure parts, which are tested everywhere |
| `rust/crates/control/src/hardware/extra.rs`, `readings.rs` | the readings and the facts (`Hardware::facts`: Task Manager's lists: caches, memory slots and speed, drives, adapter addresses; the graphics card's come from `nvml.rs`) Windows gives without a driver; the graphics engines (3D, copy, video) are wildcard PDH counters that are made again every 30 s, the new set taking over once it has a reading: each thread's load (`NtQuerySystemInformation`), network speed (`GetIfTable2`, hardware adapters only), disk speed (PDH), drive temperatures (`IOCTL_STORAGE_QUERY_PROPERTY`, opened with no access), the battery, Bluetooth devices' batteries (a property of the device node, asked once a minute), the running programs (ToolHelp), screens' brightness (DDC/CI through dxva2). `readings.rs` is the pure arithmetic and parsing, tested everywhere |
| `rust/crates/control/src/hardware/smart.rs` | Smart cooling, pure and tested: `Calibration` (`T = t0 + watts * R(fan%)`, the fan RPM map), `Controller` (follows power, not temperature; slow to ramp down, 100% at once at the panic temperature), `GpuCooling` (leaves the card's fans to the card while it is cool, learns its model from steady load), `Run` (the ~5 minute benchmark: idle, RPM map, three loaded levels, cooldown; aborts at 88 °C) |
| `rust/crates/control/src/hardware/ene.rs`, `fusion.rs`, `nvapi.rs` | RAM lighting driven directly over SMBus (`ene.rs` is pure: it only writes to an address first confirmed to be an ENE chip by its fingerprint registers, addresses 0x70..0x77; the bus is PawnIO's `SmbusPIIX4.bin`), and the Gigabyte RTX 5090's lighting (`fusion.rs` the packets, `nvapi.rs` the I²C transport). **The card's lighting does not work on the tested card: every NVAPI I²C call returns -1.** It never writes unless the probe answers |
| `rust/crates/control/src/alerts.rs`, `automation.rs`, `history.rs`, `selfcheck.rs` | pure and tested: warnings (CPU 90 °C, GPU 88 °C, repeated at most every 10 minutes, a stalled fan, the tray tooltip text), lights that follow a temperature and fan profiles by running program, the minute-by-minute history (three days, `history.json`), the self-check |
| `rust/crates/control/src/maintenance.rs` | pure and tested: the maintenance insight. One small summary a day for a year (`maintenance.json`, beside `history.json`): the temperature of the processor and the graphics card averaged in bands of power (only under load). The last 7 days are compared with what is older than 14 days, band by band; 3 °C is noticed, 6 °C is a warning. It says "learning" until both periods have 10 minutes in a common band. Shown on the Self-check page and through MCP (`get_maintenance`) |
| `rust/crates/control/src/hub.rs` | the thread that reads the hardware every 1.5 s, applies the player's choices (`FanSetting`: auto, fixed, curve, follow another fan, smart; lights, scenes, follow-a-temperature, program rules) and saves them to `%APPDATA%\Nordath Control\settings.json` (the history to `history.json` beside it). It runs while the window is hidden. A fan never goes under its `floor`, goes to 100% at 85 °C, and goes back to the device when its temperature cannot be read; `restore` runs when Nordath Control exits |
| `rust/crates/control/src/server.rs`, `web/` | the interface (one page per part: Dashboard, Fans, Processor, Graphics card, Memory, Storage, Network, Motherboard, Lighting, USB, Settings, Self-check, MCP; icons are Lucide, inlined in `app.js`): a small HTTP server on `127.0.0.1`, port 47615 (`server::PORT`, any free port when it is taken), opened as `http://nordath-control.localhost:<port>/` (browsers send `*.localhost` to the machine itself) that serves `web/index.html`, `app.css`, `app.js` (plain JS, no framework, no build step; embedded in the exe) and a JSON API (`/api/state` is polled every 1.5 s; the POSTs set a fan, a profile, a light (`id: "*"` for every light), a scene, a follow rule, a program rule, a screen, a USB device, the driver, the benchmark, the options, the update). Every request is checked: `Host`, a random key that becomes an `HttpOnly` `SameSite=Strict` cookie, `Origin` and JSON for POSTs, a strict CSP. The fan curve editor is in `app.js` |
| `rust/crates/control/src/mcp.rs` | the MCP server (`/mcp`, off by default, a bearer key; JSON-RPC over HTTP): sensors, fans, profiles, lights, scenes, history, the benchmark, the self-check, screens. It cannot switch USB devices, quit Nordath Control or update it |
| `rust/crates/control/src/core.rs` | the state that is not the hardware's: the USB devices (read while the interface is open, turned off and on on threads) and Nordath Control's own update |
| `tools/` | `Build-Release.ps1`, `Test-VersionPolicy.ps1`, `New-ReleaseNotes.ps1` |

## Build and test

```bash
cd rust && cargo build --release && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check
```

The same list runs through `scripts/check.sh`. On Linux the tests and `--demo` run; the real backend compiles only for Windows (`cargo check --target x86_64-pc-windows-gnu`).
`nordath-control --demo` prints the address of the interface instead of opening it; `NORDATH_TOKEN=<key>` fixes the key (demo only) and `NORDATH_SETTINGS=<file>` loads choices into the demo. To look at a page without a person, load `http://127.0.0.1:<port>/?t=<key>#<page>` (the demo takes any free port) in a headless Chrome (`--headless=new --screenshot=<png> --virtual-time-budget=6000`).

## Releases and versions

`VERSION` is the single source of truth (strict `MAJOR.MINOR.PATCH`). Merge `staging` into `main`, tag `X.Y.Z` on `main` and push the tag; CI builds and publishes
`NordathControl-X.Y.Z.exe`. Do not upload by hand. Commits follow Conventional Commits; the release notes are generated from `feat`/`fix`/`perf`/`refactor`
titles. See `docs/VERSIONING.md`.

## Pitfalls

- The notice (use at your own risk, no warranty, limit of liability) is asked on first start and kept in Settings. Its text is `NOTICE` in `web/app.js` and its version is `hub::TERMS_VERSION`: raise the version when the text changes, so that it is asked again. Nothing in it may claim to remove rights the law does not let a person give up. The GPL-3.0 licence has its own warranty disclaimer.
- The exe requests administrator rights (manifest in `build.rs`); without them SetupAPI answers access denied.
- A keyboard or a mouse must never be blockable (lock-out): the category decides. Hubs and `&MI_` interfaces are never listed.
- Closing the window does not end Nordath Control: it lives in the tray and the tray's Exit (or the page's "Quit Nordath Control") ends it. The server is the only way in: keep it on `127.0.0.1`, keep every check in `server::authorize` (it can drive fans and write to the motherboard), and never serve anything from outside the exe. Never start a browser with Nordath Control's own token (it would run as administrator). Everything must stay possible from the keyboard (Ctrl+1-0 for the first ten pages, arrows, Space, Ctrl+U unblock all; no on-screen list).
- The release workflow uploads `update.json` (with each asset's SHA-256 digest): the update check reads it, so keep the asset name `NordathControl-X.Y.Z.exe`.
- Text files are LF; no BOM.
- Fans are driven blind of the player: never add a path that leaves a fan at a speed when Nordath Control ends or when the temperature is unknown (see `hub.rs` and `Hardware::restore`).
- Windows-only code (`hardware/nvml.rs`, `hardware/windows.rs`, `backend.rs`) is checked with `cargo clippy --target x86_64-pc-windows-gnu`; it cannot be run on Linux.
- Leave a Windows process with `winapi::quit()` (TerminateProcess), never `std::process::exit`: with ASUS's lighting SDK loaded, `exit` hangs on unloading and leaves a process that cannot be ended (it kept the single-instance mutex).
- ASUS's BIOS WMI (`root\wmi`, `ASUSManagement`: `GetFanPolicy`, `GetManualFanCurvePro`, `SetManualFanCurvePro`, `SetFanPolicy`) reads fan policies and curves for the CPU fan and chassis fan 1 on the ProArt X870E, but every write answers error 26 (the ASUS service holds a key, `App_Keys.ini`): do not try to get round it. The AIO pump header is not exposed there either. Driving those fans needs a hardware-access driver and the Super I/O chip's registers.
- PawnIO: bump `driver::URL` and `driver::SHA256` together, and `assets/pawnio/LpcIO.bin` from the same-era modules release. The module refuses ports outside the chip's own, and every call must hold the ISA bus mutex.
- Smart cooling needs the benchmark (it loads the processor fully): the Smart profile and tab are unavailable until `calibration` exists in the settings. Panic temperature means 100% at once; a fan never goes under its floor; a pump never goes under `PUMP_MIN`.
- The tray tooltip and notifications are set after the hub's lock is released (`winapi::set_tooltip` / `notify`); never call them with the lock held.
- RAM lighting: Nordath Control writes only to an SMBus address that passed the ENE fingerprint. Never add a write that skips it.
- Disk and drive queries open `\\.\PhysicalDriveN` with only the right to read attributes (a question, not a read); keep it that way.
- Per-thread loads (`cpu-thread*`) are folded on the dashboard by default; battery sensors have the group `Battery` and are kept out of the Usage section.
- A fan can be stalled only if it was seen turning (since Nordath Control started, or in `history.json`): an empty header reads 0 RPM. The player can also ignore a fan (`ignoredFans` in the settings); an ignored fan is not judged and gives no notification.
