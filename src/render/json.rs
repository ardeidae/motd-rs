//! JSON output: the whole report, for scripts and monitoring.
//!
//! Hand-written: the document has a fixed shape, so a few small functions
//! do what `serde_json` would, without its size. One line, UTF-8, keys in a
//! fixed order, followed by a newline.
//!
//! Display settings (width, icons, colour, charset, the `header` and
//! `columns` choice) do not apply: every collected section is written, and
//! quantities stay raw (bytes, seconds) so scripts never parse a rounded
//! `4.2G`. Only the percentage of a usage is given ready-made, because it is
//! the number thresholds are checked against (rounded up).

use std::fmt::Write as _;
use std::net::IpAddr;

use crate::model::{
    CLOCK_UNSYNC_US, Host, Item, Meta, RebootCause, Report, Section, Value, pressure_percent,
    temperature_celsius, usage_percent,
};

/// Version of the document's shape. Raised when a key is removed, renamed or
/// changes meaning; adding a key keeps the version, so readers must ignore
/// keys they do not know.
pub const SCHEMA_VERSION: u32 = 1;

/// The report as one JSON object followed by a newline.
#[must_use]
pub fn render(report: &Report) -> String {
    let mut out = String::with_capacity(2048);
    out.push('{');
    let _ = write!(
        out,
        "\"schema_version\":{SCHEMA_VERSION},\"generated_at\":{},\"status\":\"{}\",",
        report.generated_at,
        report.status()
    );
    out.push_str("\"host\":");
    host(&mut out, &report.host);
    out.push_str(",\"sections\":{");
    for (index, section_value) in report.sections.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(out, "\"{}\":", section_value.id);
        section(&mut out, section_value);
    }
    out.push_str("},\"meta\":");
    meta(&mut out, &report.meta);
    out.push_str("}\n");
    out
}

fn host(out: &mut String, host: &Host) {
    out.push_str("{\"hostname\":");
    optional_string(out, host.hostname.as_deref());
    out.push_str(",\"os\":");
    optional_string(out, host.os.as_deref());
    out.push_str(",\"kernel\":");
    optional_string(out, host.kernel.as_deref());
    out.push_str(",\"arch\":");
    optional_string(out, host.arch.as_deref());
    out.push_str(",\"uptime_secs\":");
    match host.uptime_secs {
        Some(secs) => {
            let _ = write!(out, "{secs}");
        }
        None => out.push_str("null"),
    }
    out.push_str(",\"local_time\":");
    optional_string(out, host.local_time.as_deref());
    out.push('}');
}

fn section(out: &mut String, section: &Section) {
    let _ = write!(out, "{{\"status\":\"{}\",\"error\":", section.status);
    optional_string(out, section.error);
    out.push_str(",\"items\":[");
    for (index, item_value) in section.items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        item(out, item_value);
    }
    out.push_str("]}");
}

/// The type and keys of a filled capacity: `used`, `total`, and the
/// `percent` thresholds use (`null` when there is nothing to fill).
fn usage(out: &mut String, kind: &str, used: u64, total: u64) {
    let _ = write!(
        out,
        "\"{kind}\",\"used\":{used},\"total\":{total},\"percent\":"
    );
    match usage_percent(used, total) {
        Some(percent) => {
            let _ = write!(out, "{percent}");
        }
        None => out.push_str("null"),
    }
}

/// An item is flat: its label and status, the value's `type`, then the
/// value's own keys, so `jq 'select(.percent >= 80)'` needs no nesting.
fn item(out: &mut String, item: &Item) {
    out.push_str("{\"label\":");
    string(out, &item.label);
    let _ = write!(out, ",\"status\":\"{}\",\"type\":", item.status);
    match &item.value {
        Value::Usage { used, total } => usage(out, "usage", *used, *total),
        Value::Inodes { used, total } => usage(out, "inodes", *used, *total),
        Value::Load { hundredths, cpus } => {
            out.push_str("\"load\",\"load\":[");
            for (index, value) in hundredths.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                // Exact: the kernel gives two decimals, kept as hundredths.
                let _ = write!(out, "{}.{:02}", value / 100, value % 100);
            }
            out.push_str("],\"cpus\":");
            if *cpus == 0 {
                out.push_str("null");
            } else {
                let _ = write!(out, "{cpus}");
            }
        }
        Value::Pressure { some_avg10 } => {
            // Exact, like the load: two decimals kept as hundredths.
            let _ = write!(
                out,
                "\"pressure\",\"avg10\":{}.{:02},\"percent\":{}",
                some_avg10 / 100,
                some_avg10 % 100,
                pressure_percent(*some_avg10)
            );
        }
        Value::Temperature { millicelsius } => {
            // Exact millidegrees as the kernel gives them, and the rounded
            // degrees shown and judged.
            let _ = write!(
                out,
                "\"temperature\",\"millicelsius\":{millicelsius},\"celsius\":{}",
                temperature_celsius(*millicelsius)
            );
        }
        Value::Count(count) => {
            let _ = write!(out, "\"count\",\"count\":{count}");
        }
        Value::Bytes(bytes) => {
            let _ = write!(out, "\"bytes\",\"bytes\":{bytes}");
        }
        Value::Address { interface, addr } => {
            out.push_str("\"address\",\"interface\":");
            string(out, interface);
            out.push_str(",\"address\":");
            match addr {
                Some(addr) => address(out, *addr),
                None => out.push_str("null"),
            }
        }
        Value::State(state) => {
            let _ = write!(out, "\"state\",\"state\":\"{state}\"");
        }
        Value::Reboot(cause) => {
            let _ = write!(out, "\"reboot\",\"cause\":\"{}\"", cause.as_str());
            match cause {
                RebootCause::Requested { packages } => {
                    out.push_str(",\"packages\":[");
                    for (index, package) in packages.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                        }
                        string(out, package);
                    }
                    out.push(']');
                }
                RebootCause::NewerKernel { installed } => {
                    out.push_str(",\"installed\":");
                    string(out, installed);
                }
                RebootCause::KernelRemoved => {}
            }
        }
        Value::Raid {
            level,
            disks,
            working,
        } => {
            out.push_str("\"raid\",\"level\":");
            string(out, level);
            let _ = write!(out, ",\"disks\":{disks},\"working\":{working}");
        }
        Value::Clock { max_error_us } => {
            // `synchronised` as `timedatectl` decides it, whatever the
            // configured levels.
            let _ = write!(
                out,
                "\"clock\",\"max_error_us\":{max_error_us},\"synchronised\":{}",
                *max_error_us < CLOCK_UNSYNC_US
            );
        }
        Value::Text(text) => {
            out.push_str("\"text\",\"text\":");
            string(out, text);
        }
        Value::Missing => out.push_str("\"missing\""),
    }
    out.push('}');
}

fn address(out: &mut String, addr: IpAddr) {
    // `IpAddr`'s display is plain ASCII (digits, hex, `.`, `:`).
    let _ = write!(out, "\"{addr}\"");
}

fn meta(out: &mut String, meta: &Meta) {
    out.push_str("{\"config_error\":");
    optional_string(out, meta.config_error.as_deref());
    out.push_str(",\"timings\":[");
    for (index, timing) in meta.timings.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"section\":\"{}\",\"elapsed_us\":{}}}",
            timing.section,
            timing.elapsed.as_micros()
        );
    }
    out.push_str("]}");
}

fn optional_string(out: &mut String, text: Option<&str>) {
    match text {
        Some(text) => string(out, text),
        None => out.push_str("null"),
    }
}

/// A JSON string. Nothing is lost: a script gets the exact system string
/// back. Control characters (C0, DEL, C1, including ESC), the line and
/// paragraph separators and the bidirectional controls are written as
/// `\uXXXX` escapes, so the document is also safe to print in a terminal:
/// a crafted mount point can neither send an escape sequence nor reorder
/// the text around it. Other characters are written as they are (UTF-8).
fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if needs_escape(c) => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Every one of these is in the Basic Multilingual Plane, so a single
/// `\uXXXX` escape always fits.
fn needs_escape(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::time::Duration;

    use super::*;
    use crate::model::{SectionId, ServiceState, Status, Timing};
    use crate::render::json_check::{Json, parse};

    fn item(label: &str, value: Value, status: Status) -> Item {
        Item {
            label: label.to_owned(),
            value,
            status,
        }
    }

    fn sample() -> Report {
        let mut disks = Section::new(
            SectionId::Disks,
            vec![
                item(
                    "/",
                    Value::Usage {
                        used: 7901,
                        total: 10_000,
                    },
                    Status::Warn,
                ),
                item(
                    "/",
                    Value::Inodes {
                        used: 12,
                        total: 1000,
                    },
                    Status::Ok,
                ),
                item("/srv", Value::Missing, Status::Unknown),
            ],
        );
        disks.refresh_status();
        Report {
            generated_at: 1_764_237_960,
            host: Host {
                hostname: Some("web1".into()),
                os: Some("Debian GNU/Linux 13 (trixie)".into()),
                kernel: Some("6.12.20".into()),
                arch: Some("aarch64".into()),
                uptime_secs: Some(1_642_000),
                local_time: None,
            },
            sections: vec![
                Section::new(
                    SectionId::Load,
                    vec![
                        item(
                            "load",
                            Value::Load {
                                hundredths: [156, 5, 1200],
                                cpus: 4,
                            },
                            Status::Ok,
                        ),
                        item("procs", Value::Count(98), Status::Ok),
                    ],
                ),
                disks,
                Section::new(
                    SectionId::Memory,
                    vec![
                        item("swap", Value::Usage { used: 0, total: 0 }, Status::Ok),
                        item("cache", Value::Bytes(3_300_000_000), Status::Ok),
                    ],
                ),
                Section::new(
                    SectionId::Network,
                    vec![
                        item(
                            "ipv4",
                            Value::Address {
                                interface: "eth0".into(),
                                addr: Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1))),
                            },
                            Status::Ok,
                        ),
                        item(
                            "ipv6",
                            Value::Address {
                                interface: "eth0".into(),
                                addr: None,
                            },
                            Status::Ok,
                        ),
                    ],
                ),
                Section::new(
                    SectionId::Services,
                    vec![item(
                        "sshd",
                        Value::State(ServiceState::NotFound),
                        Status::Warn,
                    )],
                ),
                Section::failed(SectionId::Users, "timeout"),
            ],
            meta: Meta {
                timings: vec![Timing {
                    section: SectionId::Load,
                    elapsed: Duration::from_micros(1234),
                }],
                config_error: Some("line 2: unknown key".into()),
            },
        }
    }

    #[test]
    fn whole_document() {
        assert_eq!(
            render(&sample()),
            concat!(
                r#"{"schema_version":1,"generated_at":1764237960,"status":"warn","#,
                r#""host":{"hostname":"web1","os":"Debian GNU/Linux 13 (trixie)","kernel":"6.12.20","#,
                r#""arch":"aarch64","uptime_secs":1642000,"local_time":null},"#,
                r#""sections":{"#,
                r#""load":{"status":"ok","error":null,"items":["#,
                r#"{"label":"load","status":"ok","type":"load","load":[1.56,0.05,12.00],"cpus":4},"#,
                r#"{"label":"procs","status":"ok","type":"count","count":98}]},"#,
                r#""disks":{"status":"warn","error":null,"items":["#,
                r#"{"label":"/","status":"warn","type":"usage","used":7901,"total":10000,"percent":80},"#,
                r#"{"label":"/","status":"ok","type":"inodes","used":12,"total":1000,"percent":2},"#,
                r#"{"label":"/srv","status":"unknown","type":"missing"}]},"#,
                r#""memory":{"status":"ok","error":null,"items":["#,
                r#"{"label":"swap","status":"ok","type":"usage","used":0,"total":0,"percent":null},"#,
                r#"{"label":"cache","status":"ok","type":"bytes","bytes":3300000000}]},"#,
                r#""net":{"status":"ok","error":null,"items":["#,
                r#"{"label":"ipv4","status":"ok","type":"address","interface":"eth0","address":"192.0.2.1"},"#,
                r#"{"label":"ipv6","status":"ok","type":"address","interface":"eth0","address":null}]},"#,
                r#""services":{"status":"warn","error":null,"items":["#,
                r#"{"label":"sshd","status":"warn","type":"state","state":"not-found"}]},"#,
                r#""users":{"status":"unknown","error":"timeout","items":[]}},"#,
                r#""meta":{"config_error":"line 2: unknown key","#,
                r#""timings":[{"section":"load","elapsed_us":1234}]}}"#,
                "\n"
            )
        );
    }

    #[test]
    fn output_is_valid_json() {
        let doc = parse(&render(&sample())).unwrap();
        assert_eq!(doc.get("schema_version").u64(), u64::from(SCHEMA_VERSION));
        assert_eq!(
            doc.get("sections").keys(),
            ["load", "disks", "memory", "net", "services", "users"]
        );
        let empty = parse(&render(&Report::default())).unwrap();
        assert_eq!(empty.get("status").str(), "ok");
        assert_eq!(empty.get("sections"), &Json::Object(vec![]));
        assert_eq!(empty.get("host").get("hostname"), &Json::Null);
        assert_eq!(empty.get("meta").get("timings").items(), &[]);
    }

    #[test]
    fn every_value_type_and_extreme_numbers() {
        let report = Report {
            generated_at: i64::MIN,
            sections: vec![Section::new(
                SectionId::Load,
                vec![
                    item(
                        "load",
                        Value::Load {
                            hundredths: [u32::MAX, 0, 99],
                            cpus: 0,
                        },
                        Status::Unknown,
                    ),
                    item(
                        "huge",
                        Value::Usage {
                            used: u64::MAX,
                            total: 1,
                        },
                        Status::Crit,
                    ),
                    item("kernel_threads", Value::Count(u64::MAX), Status::Ok),
                    item("note", Value::Text("free text".into()), Status::Ok),
                    item(
                        "ipv6",
                        Value::Address {
                            interface: "wg0".into(),
                            addr: Some(IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1))),
                        },
                        Status::Ok,
                    ),
                    item(
                        "cold",
                        Value::Temperature {
                            millicelsius: -5_501,
                        },
                        Status::Ok,
                    ),
                ],
            )],
            ..Report::default()
        };
        let text = render(&report);
        let doc = parse(&text).unwrap();
        assert_eq!(doc.get("generated_at").num(), "-9223372036854775808");
        let items = doc.get("sections").get("load").get("items").items();
        let load = &items[0];
        assert_eq!(load.get("type").str(), "load");
        let values: Vec<&str> = load.get("load").items().iter().map(Json::num).collect();
        assert_eq!(values, ["42949672.95", "0.00", "0.99"]);
        assert_eq!(load.get("cpus"), &Json::Null, "0 = unknown CPU count");
        assert_eq!(items[1].get("percent").u64(), u64::MAX, "clamped");
        assert_eq!(items[2].get("count").u64(), u64::MAX);
        assert_eq!(items[3].get("text").str(), "free text");
        assert_eq!(items[4].get("address").str(), "2001:db8::1");
        assert_eq!(items[5].get("type").str(), "temperature");
        assert_eq!(items[5].get("millicelsius").num(), "-5501");
        assert_eq!(items[5].get("celsius").num(), "-6");
    }

    #[test]
    fn reboot_causes() {
        let report = Report {
            sections: vec![Section::new(
                SectionId::Reboot,
                vec![
                    item(
                        "packages",
                        Value::Reboot(RebootCause::Requested {
                            packages: vec!["libc6".into(), "linux-\u{1b}base".into()],
                        }),
                        Status::Warn,
                    ),
                    item(
                        "kernel",
                        Value::Reboot(RebootCause::NewerKernel {
                            installed: "6.8.0-1068-raspi".into(),
                        }),
                        Status::Warn,
                    ),
                    item(
                        "kernel",
                        Value::Reboot(RebootCause::KernelRemoved),
                        Status::Crit,
                    ),
                    item(
                        "packages",
                        Value::Reboot(RebootCause::Requested { packages: vec![] }),
                        Status::Warn,
                    ),
                ],
            )],
            ..Report::default()
        };
        let doc = parse(&render(&report)).unwrap();
        let items = doc.get("sections").get("reboot").get("items").items();
        assert_eq!(items[0].get("type").str(), "reboot");
        assert_eq!(items[0].get("cause").str(), "requested");
        let packages: Vec<&str> = items[0]
            .get("packages")
            .items()
            .iter()
            .map(Json::str)
            .collect();
        assert_eq!(packages, ["libc6", "linux-\u{1b}base"], "exact, escaped");
        assert_eq!(items[1].get("cause").str(), "newer_kernel");
        assert_eq!(items[1].get("installed").str(), "6.8.0-1068-raspi");
        assert_eq!(items[2].get("cause").str(), "kernel_removed");
        assert_eq!(items[2].get("status").str(), "crit");
        assert_eq!(items[3].get("packages").items(), &[]);
    }

    #[test]
    fn raid_arrays() {
        let report = Report {
            sections: vec![Section::new(
                SectionId::Raid,
                vec![
                    item(
                        "md1",
                        Value::Raid {
                            level: "raid1".into(),
                            disks: 2,
                            working: 1,
                        },
                        Status::Crit,
                    ),
                    item("md0", Value::Missing, Status::Unknown),
                ],
            )],
            ..Report::default()
        };
        let doc = parse(&render(&report)).unwrap();
        let items = doc.get("sections").get("raid").get("items").items();
        assert_eq!(items[0].get("label").str(), "md1");
        assert_eq!(items[0].get("type").str(), "raid");
        assert_eq!(items[0].get("level").str(), "raid1");
        assert_eq!(items[0].get("disks").u64(), 2);
        assert_eq!(items[0].get("working").u64(), 1);
        assert_eq!(items[0].get("status").str(), "crit");
        assert_eq!(items[1].get("type").str(), "missing");
    }

    #[test]
    fn clock() {
        let report = Report {
            sections: vec![Section::new(
                SectionId::Clock,
                vec![
                    item(
                        "sync",
                        Value::Clock {
                            max_error_us: 4_500_000,
                        },
                        Status::Warn,
                    ),
                    item(
                        "sync",
                        Value::Clock {
                            max_error_us: 16_000_000,
                        },
                        Status::Crit,
                    ),
                ],
            )],
            ..Report::default()
        };
        let doc = parse(&render(&report)).unwrap();
        let items = doc.get("sections").get("clock").get("items").items();
        assert_eq!(items[0].get("type").str(), "clock");
        assert_eq!(items[0].get("status").str(), "warn");
        assert_eq!(items[0].get("max_error_us").u64(), 4_500_000);
        assert!(items[0].get("synchronised").bool());
        assert_eq!(items[1].get("max_error_us").u64(), 16_000_000);
        assert!(!items[1].get("synchronised").bool());
    }

    #[test]
    fn strings_are_escaped_losslessly() {
        let nasty = "a\"b\\c\nd\re\tf\u{1b}[31m\u{7f}\u{85}\u{0}/media/Donn\u{e9}es \u{202e}gpj.exe\u{2028}\u{1f600}";
        let mut out = String::new();
        string(&mut out, nasty);
        assert_eq!(
            out,
            "\"a\\\"b\\\\c\\nd\\re\\tf\\u001b[31m\\u007f\\u0085\\u0000/media/Donn\u{e9}es \\u202egpj.exe\\u2028\u{1f600}\""
        );
        assert!(
            !out.chars().any(needs_escape),
            "nothing unsafe left for a terminal"
        );
        assert_eq!(parse(&out), Ok(Json::String(nasty.to_owned())));
    }

    #[test]
    fn labels_and_host_strings_are_escaped() {
        let report = Report {
            host: Host {
                os: Some("Evil\u{1b}]0;title\u{7}".into()),
                ..Host::default()
            },
            sections: vec![Section::new(
                SectionId::Disks,
                vec![item(
                    "/mnt/\u{1b}[2J",
                    Value::Usage { used: 1, total: 2 },
                    Status::Ok,
                )],
            )],
            ..Report::default()
        };
        let text = render(&report);
        assert!(!text.contains('\u{1b}') && !text.contains('\u{7}'));
        let doc = parse(&text).unwrap();
        assert_eq!(doc.get("host").get("os").str(), "Evil\u{1b}]0;title\u{7}");
        let label = doc.get("sections").get("disks").get("items").items()[0].get("label");
        assert_eq!(label.str(), "/mnt/\u{1b}[2J");
    }
}
