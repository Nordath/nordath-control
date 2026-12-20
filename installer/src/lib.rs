// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The Nordath setup wizard. One design for every Nordath tool: what differs is the tool's `product.json` and the program the setup carries.
//! The program is inside the setup (compressed, with its SHA-256), so nothing is downloaded; the wizard unpacks it, checks it and puts it in a folder.
//! The wizard itself is a local page shown in a native window of its own (WebView2), or in a browser window when WebView2 is missing.

pub mod install;
#[cfg(windows)]
pub mod native;
pub mod payload;
pub mod product;
pub mod server;
pub mod window;
