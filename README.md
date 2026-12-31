<a name="readme-top"></a>

<br />
<div align="center">
  <img src="assets/nordath-control-icon.png" alt="Nordath Control" width="140">
  <h3 align="center">Nordath Control</h3>
  <p align="center">Fans, cooling, lights and USB. Nothing else.</p>
</div>

## Table of Contents

- [About](#about)
  - [Built With](#built-with)
- [Getting Started](#getting-started)
  - [Prerequisites](#prerequisites)
  - [Installation](#installation)
- [Usage](#usage)
- [Credits](#credits)

## About

A control centre for a PC that does everything itself, with no big app to install: sensors (processor, graphics card, drives, network, batteries), fan control with curves, profiles and a **Smart** mode that learns your PC's cooling, a liquid cooler, lights (effects, lights that follow a temperature, the memory sticks driven directly), screen brightness, warnings, an MCP server for AI assistants, and the USB devices, which it can virtually switch off.

### Built With

* [![Rust](https://img.shields.io/badge/Rust-tool-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)

## Getting Started

### Prerequisites

* Windows 10 or 11

### Installation

Download `setup-X.Y.Z.exe` from the [Releases](https://github.com/Nordath/nordath-control/releases) page and run it. It carries the program (nothing is downloaded), checks it against its SHA-256 and installs it for you alone, in a folder you choose (no administrator rights are needed to set it up).

The program is not code-signed yet, so Windows may warn: click **More info**, then **Run anyway**. It asks for administrator rights, because
turning a USB device off and driving a graphics card's fans need them.

## Usage

Launch the `.exe`. Nordath Control lives in the tray and serves its interface to a Chrome (or Edge) window of its own, which opens at start and from the tray icon. Closing that window leaves Nordath Control running and driving the fans; **Quit Nordath Control** (or the tray's Exit) ends it. Nothing is reachable from the network: the interface listens on the local address only and answers only the window Nordath Control opened.

| Page | What it does |
| --- | --- |
| Dashboard | The state of the PC at a glance: the main temperatures, loads, power and fan speeds as graphs. A temperature that is high turns red |
| Fans | A profile bar (Smart, Auto, Super Silent, Silent, Balanced, Performance, Fixed with one slider for every fan, and your own), a curve or a fixed speed per fan, a link to follow another fan, a test and a locate button, an **Ignore** button for a fan that reads 0 RPM (an empty header), and a warning on a fan that stalls or turns weakly |
| Lighting | Effect, colour and brightness of each light (the motherboard, the memory sticks, the ARGB headers, the liquid cooler, the keyboard); one colour for **every light**, with a correction for each one, because the same colour code does not look the same on every maker's LEDs; lights that **follow a temperature** |
| Screens | The brightness of the screens that accept it over their cable |
| USB devices | Switch a device off so no application can read it. A controller keeps its power and its lights |
| Processor, Graphics card, Memory, Storage, Network | One page each, as in Task Manager: the big graphs (utilization and each thread; 3D, copy, video encode and decode; memory in use; active time, speeds and response time; send and receive) and the lists beside them (base speed, caches, slots and speed of the memory, the card's driver and place on the board, each drive's size and type, the adapter's addresses) |
| Power | What the processor and the graphics card draw, added up as kWh for today, the week and the month (and what it costs, with the price you give), a bar for each of the last 30 days, and what may keep the PC from resting: idle power, the programs that start with Windows, hard drives that spin, USB devices that are on |
| Motherboard | Temperatures, voltages, the power the PC draws, batteries |
| Settings | The **setup file** (save and load the case layout, the fan counts and the benchmark), the **remote view** and start with Windows (a scheduled task, so there is no prompt each time), warnings, and a **Restart** that stops Nordath Control completely and starts it again (drivers, lights, sensors and the tray opened anew) |
| Updates | The drivers and the BIOS of this PC beside the newest their makers offer, when you ask. A driver is installed on a click, after a restore point; a BIOS is only shown |
| Maintenance | Is the processor or the graphics card hotter, or a fan slower, than it used to be at the same load or speed? One small summary a day for a year. Also the **drives' health**: Windows' verdict, the life used of an SSD and errors the drive could not correct, asked once an hour |
| Self-check | What works on this PC, what does not and what to do about it |
| MCP | Let an AI assistant read your sensors, the last hours' history, and drive your fans, lights and screens |

**Smart cooling.** A benchmark of about eight minutes loads the processor at four fan speeds, waiting at each one until the temperature has settled (a liquid cooler's water takes minutes to warm), and measures how this PC's cooling behaves. When the target cannot be reached at any speed, Smart stops at the speed past which more air buys only a few degrees instead of running the fans flat out. The benchmark also tries each fan header on its own and the pump at a lower speed: a header that does little of the cooling is kept slower (tell Nordath Control how many fans are on it, which nothing can read; each one adds to the noise), and a pump that costs next to nothing at 50% is allowed down to it. The test load is the hardest the processor can be given (wide fused multiply-adds on every thread), and it is held just under 76 °C: as hard as the cooling allows, cut before the processor gets near the 88 °C that stops the benchmark. When it ends, the fans go on Smart. The notice of use is always shown in the small window that opens with the program. After it, Smart keeps the fans as quiet as the PC allows while the processor stays cool: it follows the processor's *power* rather than its temperature, so a short burst of work does not make the fans howl, and they slow down only after a while of calm. **Case layout** (on the Fans page): say how many fans each side of your case has (front, top, rear, bottom, each side), turn its 3D view with the mouse (or jump to a side, the front or the top with the buttons), and drag each fan of each header (as many as you said it drives) from the tray onto the place it is in; click a placed fan to turn its air round. If a liquid cooler (an AIO) cools the processor, say which fans are on its radiator, one by one or a whole header at once: the benchmark then tests them together, Smart counts on them first and never slows them to balance the air, and it says so when what it measured does not go with what you said. A header can have fans in different places, and a place can be tilted (the angled front). Smart then shares the cooling between headers by where their fans point when the benchmark could not tell them apart, raises the fans that face the graphics card when it runs hot, and keeps the air sent out from outrunning the air taken in. The graphics card's fans are left to the card while it is cool, then driven from a model that Nordath Control corrects as it runs.

**Lights.** Besides one rule for every light, each light can take a ready-made rule (ice to fire, calm, card, white to red) or be left alone, and every light turns red and breathes while a warning lasts (a button previews it).

**Remote view.** Off until switched on in Settings. While on, a page for a phone on the home network (port 47616) shows the temperatures, loads, power and fans, read only, behind a PIN of six digits; five wrong PINs lock it for five minutes. The traffic is not encrypted: for a network you trust.

**Warnings.** A Windows notification when the processor passes 90 °C, the graphics card 88 °C, or a fan is asked to turn and does not. The tray icon's tooltip always shows the temperatures.

What Nordath Control can drive depends on the make of the device: each has its own driver in Nordath Control. Until one exists for yours, the page says so; the Self-check lists what works. `--demo` shows the pages with made-up hardware.

**Updates.** Nothing is looked for until you click. Then ASUS is told the model of the motherboard and NVIDIA the model of the card, and Windows Update is asked for any PC. MSI, Gigabyte, ASRock and AMD do not let a program read their lists: you get a link to their page, and what Windows Update has. A driver is taken only from its maker's own server; an ASUS package must match the checksum ASUS gives, a driver must carry the signature of Windows' hardware programme, a setup (chipset, audio, NVIDIA) that of its maker, and is then opened for you to follow. Windows makes a restore point first, or Nordath Control asks you. A BIOS or a firmware is never written.

**Which fans it can read.** The motherboard's fans, through its chip: Nuvoton NCT6106D, NCT6775F to NCT6799D and NCT6701D, the NCT6683D, NCT6686D and NCT6687D of MSI's boards, ITE's IT86xx and IT87xx (Gigabyte and others), and Fintek's F718xx (older boards), two chips on one board included. Driving them was only tried on a real board with the NCT6701D: on another chip the fans are read, and driven once you allow it on the Fans page. The NCT6683D, the NCT6686D and the second ITE chip of Gigabyte's boards are only read. A pump on a header the board does not name can be marked as one in that fan's Settings: it then never goes under 60%. The graphics card's fans: NVIDIA (read and driven), AMD Radeon (read, and driven where its driver accepts it). When the chip is not known, the Fans page gives its number, so that it can be added. The same goes for the fan controllers on USB (Corsair Commander Pro, NZXT Smart Device V2 and RGB & Fan Controller, Lian Li Uni hubs) and for a Radeon's fans, none of which was tried on a real one. The Corsair and NZXT controllers have no mode of their own to go back to: their fans are left at 60% or more when Nordath Control ends.

**Which lights it can drive.** ASUS motherboards and ARGB headers, ASUS Aura memory (on AMD and Intel boards), Gigabyte graphics cards (RTX 50 included), Gigabyte and ASRock motherboards, Corsair Commander Pro and Lighting Nodes, NZXT HUE 2 and Smart Device V2, and any device that follows the USB lighting standard (the one Windows calls Dynamic Lighting: turn that off in Windows for a device you drive here). Tried on a real PC: an ASUS X870E motherboard and Aura memory. The others follow protocols worked out by others, and were not tried on a real device by us.

Not done: MSI motherboards' lights (a wrong write has damaged some of them), Lian Li's lights, the lights of Radeon cards, and SteelSeries devices.

## Credits

The motherboard's fans, the processor's temperature and the memory's lights are read and driven through [PawnIO](https://pawnio.eu) by namazso, a signed driver that Nordath Control offers to install (a click, with the
installer checked against a checksum), and its `LpcIO`, `AMDFamily17`, `SmbusPIIX4` and `SmbusI801` modules (`rust/crates/control/assets/pawnio`, LGPL-2.1, from
[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules)). The chip's registers follow the Linux `nct6775` driver and
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor).

See [AUTHORS.md](AUTHORS.md) for the complete list of contributors and the lineage.

## License

Nordath Control is free software under the [GNU General Public License v3.0](LICENSE).

<p align="right">(<a href="#readme-top">back to top</a>)</p>
