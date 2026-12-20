// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The Nordath setup wizard. One program for every Nordath tool: what differs is the tool's `product.json`, embedded at build time.
//! It looks up the latest release, downloads it, checks its SHA-256 and puts it in a folder; the wizard itself is a local page shown in
//! a native window of its own (WebView2), or a browser window when WebView2 is missing.

pub mod http;
pub mod install;
#[cfg(windows)]
pub mod native;
pub mod product;
pub mod release;
pub mod server;
pub mod window;
