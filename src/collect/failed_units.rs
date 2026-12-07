//! Every failed systemd unit, watched or not, for the alert line.

use crate::collect::{CollectError, Collector, Ctx};
use crate::model::{Item, SectionId, ServiceState, Value};
use crate::systemd::SystemdError;

/// The `failed_units` section: one item per unit in the `failed` state,
/// labelled like a service row (`.service` left out), sorted by name.
#[derive(Debug)]
pub struct FailedUnits;

impl Collector for FailedUnits {
    fn id(&self) -> SectionId {
        SectionId::FailedUnits
    }

    /// Without systemd (containers, other init systems): no item, as there
    /// is nothing to report. A section error there would make every such
    /// machine `unknown` as a whole. A call that fails is an
    /// error: failed units may exist and are not known.
    fn collect(&self, ctx: &Ctx) -> Result<Vec<Item>, CollectError> {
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

    /// Answers with a fixed result.
    #[derive(Debug, Clone)]
    struct Answer(Result<UnitsAnswer, SystemdError>);

    impl Systemd for Answer {
        fn query(
            &self,
            watched: &[String],
            with_failed: bool,
        ) -> Result<UnitsAnswer, SystemdError> {
            assert!(watched.is_empty() && with_failed);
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
        let items = FailedUnits.collect(&ctx(Box::new(systemd))).unwrap();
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
        let systemd = Answer(Ok(answer));
        let items = FailedUnits.collect(&ctx(Box::new(systemd))).unwrap();
        assert_eq!(labels(&items), ["b"]);
    }

    #[test]
    fn no_systemd_is_nothing_to_report() {
        let items = FailedUnits.collect(&ctx(Box::new(NoSystemd))).unwrap();
        assert_eq!(items, []);
    }

    #[test]
    fn failed_call_is_a_section_error() {
        let systemd = Answer(Err(SystemdError::Call("boom".into())));
        let err = FailedUnits.collect(&ctx(Box::new(systemd))).unwrap_err();
        assert_eq!(err.reason(), "bus error");
    }
}
