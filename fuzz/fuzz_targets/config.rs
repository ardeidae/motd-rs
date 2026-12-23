//! The config loader on any text: it accepts the file or explains why not,
//! and never panics, since a broken config must not break a login.

#![no_main]

use std::path::Path;

use libfuzzer_sys::fuzz_target;
use motd_rs::config;

fuzz_target!(|text: &str| {
    if let Err(error) = config::parse(text, Path::new("fuzz.toml")) {
        assert!(!error.to_string().is_empty());
    }
});
