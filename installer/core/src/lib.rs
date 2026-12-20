// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The Nordath setup wizard. One program for every Nordath tool: what differs is the tool's `product.json`, embedded at build time.
//! It looks up the latest release, downloads it, checks its SHA-256 and puts it in a folder; the wizard itself is a local page shown in
//! a browser window of its own (the way Nordath Control shows its interface).

pub mod http;
pub mod install;
pub mod product;
pub mod release;
pub mod server;
pub mod window;
