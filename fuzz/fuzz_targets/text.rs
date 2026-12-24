//! String helpers that handle names chosen by users or by the system, checked
//! against the properties the output relies on.

#![no_main]

use libfuzzer_sys::fuzz_target;
use motd_rs::glob;
use motd_rs::parse::kernel_release;
use motd_rs::render::{OutputCharset, sanitize};

fuzz_target!(|input: &str| {
    // No control character or right-to-left override reaches the terminal, and
    // ASCII output is 7-bit.
    let utf8 = sanitize(input, OutputCharset::Utf8);
    assert!(!utf8.contains(|c: char| c.is_control() || c == '\u{202e}'));
    assert_eq!(utf8.chars().count(), input.chars().count());
    let ascii = sanitize(input, OutputCharset::Ascii);
    assert!(ascii.is_ascii() && !ascii.contains(char::is_control));

    // The first line against the rest: two strings from one readable input.
    let (a, b) = input.split_once('\n').unwrap_or((input, ""));

    let _ = glob::matches(a, b);
    assert!(glob::matches(b, b), "`*` and `?` also match themselves");
    assert!(glob::matches(&format!("{a}*"), &format!("{a}{b}")));
    assert!(glob::matches(&format!("*{b}"), &format!("{a}{b}")));

    // Sorting needs a consistent order.
    let order = kernel_release::natural_cmp(a, b);
    assert_eq!(order, kernel_release::natural_cmp(b, a).reverse());
    assert!(kernel_release::natural_cmp(a, a).is_eq());
});
