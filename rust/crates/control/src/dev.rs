// Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
//! Development aids, driven by environment variables; nothing happens without them.

/// With `NORDATH_ALLOW_SECOND=1` a second copy may run (to test while another one is, or was left, running).
pub fn allow_second_copy() -> bool {
    std::env::var_os("NORDATH_ALLOW_SECOND").is_some()
}

/// The demo keeps no choices, unless `NORDATH_SETTINGS=<file>` names a file to read them from (to look at a curve without clicking).
pub fn demo_store() -> Option<std::path::PathBuf> {
    std::env::var_os("NORDATH_SETTINGS").map(Into::into)
}

/// In the demo only, `NORDATH_TOKEN=<key>` fixes the key of the interface and `NORDATH_PORT=<port>` its port, so that a script can open the page.
pub fn demo_key() -> (Option<String>, u16) {
    let token = std::env::var("NORDATH_TOKEN").ok().filter(|t| !t.is_empty());
    let port = std::env::var("NORDATH_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    (token, port)
}
