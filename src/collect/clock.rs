//! NTP synchronisation of the system clock, from the kernel (`adjtimex`).

use crate::collect::{CollectError, Collector, Ctx};
use crate::model::{Item, SectionId, Value};

/// Label of the one item of the `clock` section.
pub const SYNC: &str = "sync";

/// The `clock` section: one item, the kernel's maximum clock error.
///
/// Read from the kernel rather than from an NTP daemon, so it works the same
/// with chrony, ntpd or systemd-timesyncd, and needs no D-Bus call:
/// `timedatectl` asks `systemd-timedated`, which is started on demand and
/// reads this same value. In a container this is the host's clock, the one
/// the container uses.
#[derive(Debug)]
pub struct Clock;

impl Collector for Clock {
    fn id(&self) -> SectionId {
        SectionId::Clock
    }

    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
        let max_error_us =
            ctx.sys
                .clock_max_error_us()
                .map_err(|source| CollectError::Syscall {
                    call: "adjtimex",
                    source,
                })?;
        Ok(vec![Item::new(SYNC, Value::Clock { max_error_us })])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::FakeSys;
    use crate::sysroot::Sysroot;
    use crate::systemd::NoSystemd;

    fn collect(clock_max_error_us: Option<u64>) -> Result<Vec<Item>, CollectError> {
        let ctx = Ctx {
            sysroot: Sysroot::new("/nonexistent-motd-rs-root"),
            sys: Box::new(FakeSys {
                clock_max_error_us,
                ..FakeSys::default()
            }),
            systemd: Box::new(NoSystemd),
        };
        Clock.collect(&ctx)
    }

    #[test]
    fn one_item_with_the_kernel_answer() {
        assert_eq!(
            collect(Some(250_000)).unwrap(),
            [Item::new(
                SYNC,
                Value::Clock {
                    max_error_us: 250_000
                }
            )]
        );
    }

    #[test]
    fn a_refused_call_fails_the_section() {
        let err = collect(None).unwrap_err();
        assert_eq!(err.reason(), "unreadable");
        assert!(err.to_string().starts_with("adjtimex failed: "), "{err}");
    }
}
