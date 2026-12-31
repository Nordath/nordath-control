# Nordath Control Contributors & Lineage

Nordath Control is free software under the GNU General Public License version 3 ([LICENSE](LICENSE)).

- cmpnn-romain: the tool

## Lineage

The build, versioning and release setup come from the [Cairn launcher](https://github.com/Cairn-client/Launcher), also GPLv3; the look follows its dark tool style.
The PawnIO modules in `rust/crates/control/assets/pawnio` are by namazso ([PawnIO.Modules](https://github.com/namazso/PawnIO.Modules), LGPL-2.1).
The lighting protocols follow [OpenRGB](https://openrgb.org) (GPLv2+), those of the USB controllers of Corsair, NZXT, Lian Li and Gigabyte follow [liquidctl](https://github.com/liquidctl/liquidctl) (GPLv3+), and the sensor registers follow the Linux `nct6775`, `f71882fg` and `k10temp` drivers and [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor).
The icons are from [Lucide](https://lucide.dev) (ISC licence), embedded in `rust/crates/control/web/app.js`.
