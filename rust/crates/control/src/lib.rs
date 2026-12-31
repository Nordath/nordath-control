// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Nordath Control: a small control centre for a PC: sensors, fans and coolers, lights, and the USB devices, which it can turn off at the driver level.
//! It runs in the tray and serves its interface, a web page, to a browser window on the same computer.

pub mod alerts;
pub mod automation;
pub mod backend;
pub mod core;
pub mod dev;
pub mod device;
pub mod energy;
pub mod hardware;
pub mod history;
pub mod http;
pub mod hub;
pub mod layout;
pub mod maintenance;
pub mod mcp;
pub mod remote;
pub mod reports;
pub mod selfcheck;
pub mod server;
pub mod update_check;
pub mod updates;
pub mod winapi;

/// The release number, read from the repository's `VERSION` file at build time.
pub const VERSION: &str = env!("NORDATH_VERSION");
