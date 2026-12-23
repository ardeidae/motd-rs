//! Every parser of system files, on any input: none may panic or hang.
//!
//! All of them get the same input. A parser gives up quickly on a file that is
//! not its own, and this way the seeds are plain captured files and a crash
//! file can be read as it is.

#![no_main]

use std::hint::black_box;

use libfuzzer_sys::fuzz_target;
use motd_rs::parse;

fuzz_target!(|data: &[u8]| {
    let _ = black_box(parse::utmp::parse(data));

    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let _ = black_box(parse::comm::parse(text));
    let _ = black_box(parse::cpu_list::count(text));
    let _ = black_box(parse::environ::var(text, "container"));
    let _ = black_box(parse::if_inet6::addresses_of(text, "eth0"));
    let _ = black_box(parse::kernel_release::parse(text));
    let _ = black_box(parse::loadavg::parse(text));
    let _ = black_box(parse::mdstat::arrays(text));
    let _ = black_box(parse::meminfo::parse(text));
    let _ = black_box(parse::mountinfo::parse(text));
    let _ = black_box(parse::net_sockets::parse(text, "fuzz"));
    let _ = black_box(parse::net_sockets::parse_bindv6only(text));
    let _ = black_box(parse::os_release::parse(text).display_name());
    let _ = black_box(parse::pid_list::count(text));
    let _ = black_box(parse::pid_stat::parse(text));
    let _ = black_box(parse::pressure::some_avg10(text));
    let _ = black_box(parse::reboot_pkgs::packages(text));
    let _ = black_box(parse::route::default_v4(text));
    let _ = black_box(parse::route::default_v6(text));
    let _ = black_box(parse::thermal::millicelsius(text));
    let _ = black_box(parse::uptime::parse(text));
});
