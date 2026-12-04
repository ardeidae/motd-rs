//! Every failed systemd unit, watched or not, for the alert line.

use crate::collect::{CollectError, Collector, Ctx};
use crate::config;
use crate::model::{Item, SectionId, ServiceState, Value};
use crate::systemd::SystemdError;

/// The `failed_units` section: one item per unit in the `failed` state,
/// labelled like a service row (`.service` left out), sorted by name.
#[derive(Debug)]
pub struct FailedUnits {
    enabled: bool,
}

impl FailedUnits {
    /// Asks systemd only when `services.failed_units` is on.
    #[must_use]
    pub const fn new(config: &config::Services) -> Self {
        Self {
            enabled: config.failed_units,
        }
    }
}

impl Collector for FailedUnits {
    fn id(&self) -> SectionId {
        SectionId::FailedUnits
    }

    /// Turned off, or without systemd (containers, other init systems): no
    /// item, as there is nothing to report. A section error there would make
    /// every such machine `unknown` as a whole. A call that fails is an
    /// error: failed units may exist and are not known.
    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
        if !self.enabled {
            return Ok(Vec::new());
        }
        let mut units = match ctx.systemd.query(&[], true) {
            Ok(answer) => answer.failed,
            Err(SystemdError::Unavailable(_)) => return Ok(Vec::new()),
            Err(err @ SystemdError::Call(_)) => return Err(CollectError::Bus(err)),
        };
        // systemd lists them in hash order: sort so that the output does not
        // change from one run to the next.
        units.sort_by(|a, b| a.name.cmp(&b.name));
        units.dedup_by(|a, b| a.name == b.name);
        Ok(units
            .into_iter()
            .map(|unit| {
                let label = unit.name.strip_suffix(".service").unwrap_or(&unit.name);
                Item::new(label, Value::State(ServiceState::Failed))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{FakeSys, Sys};
    use crate::sysroot::Sysroot;
    use crate::systemd::{FakeSystemd, NoSystemd, Session, Systemd, UnitStatus, UnitsAnswer};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ctx(systemd: Box<dyn Systemd>) -> Ctx {
        let sys: Box<dyn Sys> = Box::new(FakeSys::default());
        Ctx {
            sysroot: Sysroot::new("/nonexistent"),
            sys,
            systemd,
        }
    }

    fn unit(name: &str, active: &str) -> UnitStatus {
        UnitStatus {
            name: name.into(),
            description: String::new(),
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: active.into(),
        }
    }

    fn labels(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.label.as_str()).collect()
    }

    /// Answers with a fixed result and counts the queries.
    #[derive(Debug, Clone)]
    struct Answer(Result<UnitsAnswer, SystemdError>, Arc<AtomicUsize>);

    impl Systemd for Answer {
        fn query(
            &self,
            watched: &[String],
            with_failed: bool,
        ) -> Result<UnitsAnswer, SystemdError> {
            assert!(watched.is_empty() && with_failed);
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.clone()
        }

        fn sessions(&self) -> Result<Vec<Session>, SystemdError> {
            NoSystemd.sessions()
        }
    }

    #[test]
    fn failed_units_sorted_without_service_suffix() {
        let systemd = FakeSystemd {
            units: vec![
                unit("sshd.service", "active"),
                unit("zz-backup.service", "failed"),
                unit("mnt-nas.mount", "failed"),
                unit("app@1.service", "failed"),
                unit("cron.service", "inactive"),
            ],
        };
        let items = FailedUnits { enabled: true }
            .collect(&ctx(Box::new(systemd)))
            .unwrap();
        assert_eq!(labels(&items), ["app@1", "mnt-nas.mount", "zz-backup"]);
        assert!(
            items
                .iter()
                .all(|i| i.value == Value::State(ServiceState::Failed))
        );
    }

    #[test]
    fn a_unit_listed_twice_is_one_item() {
        let answer = UnitsAnswer {
            watched: Vec::new(),
            failed: vec![unit("b.service", "failed"), unit("b.service", "failed")],
        };
        let systemd = Answer(Ok(answer), Arc::default());
        let items = FailedUnits { enabled: true }
            .collect(&ctx(Box::new(systemd)))
            .unwrap();
        assert_eq!(labels(&items), ["b"]);
    }

    #[test]
    fn no_systemd_is_nothing_to_report() {
        let items = FailedUnits { enabled: true }
            .collect(&ctx(Box::new(NoSystemd)))
            .unwrap();
        assert_eq!(items, []);
    }

    #[test]
    fn failed_call_is_a_section_error() {
        let systemd = Answer(Err(SystemdError::Call("boom".into())), Arc::default());
        let err = FailedUnits { enabled: true }
            .collect(&ctx(Box::new(systemd)))
            .unwrap_err();
        assert_eq!(err.reason(), "bus error");
    }

    #[test]
    fn turned_off_asks_nothing() {
        let count = Arc::new(AtomicUsize::new(0));
        let systemd = Answer(Ok(UnitsAnswer::default()), Arc::clone(&count));
        let items = FailedUnits::new(&config::Services {
            failed_units: false,
            ..config::Services::default()
        })
        .collect(&ctx(Box::new(systemd)))
        .unwrap();
        assert_eq!(items, []);
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }
}
