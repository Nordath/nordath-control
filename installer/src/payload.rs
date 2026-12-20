// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The program this setup carries: embedded by the build, compressed, with the SHA-256 and the size of the original.

use flate2::read::DeflateDecoder;
use std::io::Read;

static COMPRESSED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.z"));

/// The release this setup installs (the `VERSION` file of the tool).
pub const VERSION: &str = env!("NORDATH_VERSION");
/// The SHA-256 (lower-case hex) of the program as it must come out of the setup.
pub const SHA256: &str = env!("NORDATH_PAYLOAD_SHA256");
/// True in a test build, which carries a stand-in; a release build refuses to be made without the program.
pub const IS_DEMO: bool = matches!(env!("NORDATH_PAYLOAD_DEMO").as_bytes(), b"true");

pub fn size() -> u64 {
    env!("NORDATH_PAYLOAD_SIZE").parse().unwrap_or(0)
}

/// The program's bytes, unpacked as they are read.
pub fn reader() -> Box<dyn Read> {
    Box::new(DeflateDecoder::new(COMPRESSED))
}
