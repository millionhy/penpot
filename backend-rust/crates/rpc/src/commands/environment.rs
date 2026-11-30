//! Anonymous environment probes: `get-environment-data` and the deprecated
//! `get-enabled-flags` (`app.rpc.commands.audit`).
//!
//! Both expose only the audited flags, intersected with
//! `#{:audit-log :telemetry}` exactly like `environment-data`.

use config::FlagSet;
use transit::{Set, Value};

use crate::params::ParamSchema;
use crate::registry::{Command, Registry};
use crate::response::CommandResult;

/// The only flags `environment-data` exposes.
const VISIBLE_FLAGS: [&str; 2] = ["audit-log", "telemetry"];

/// `get-environment-data` and `get-enabled-flags`, which share their state.
#[derive(Clone)]
pub struct EnvironmentCommands {
    is_saas: bool,
    flags: FlagSet,
}

impl EnvironmentCommands {
    #[must_use]
    pub fn new(is_saas: bool, flags: FlagSet) -> Self {
        Self { is_saas, flags }
    }

    pub fn register(&self, registry: &mut Registry) {
        let environment = self.clone();
        registry.register(
            Command::new("get-environment-data", move |_ctx| {
                let deployment = if environment.is_saas {
                    "saas"
                } else {
                    "selfhost"
                };
                let flags = visible_flags(&environment.flags);
                Box::pin(async move {
                    Ok(CommandResult::ok(Value::map([
                        (Value::kw("deployment"), Value::str(deployment)),
                        (Value::kw("flags"), flags),
                    ])))
                })
            })
            .public()
            .params(ParamSchema::new([])),
        );

        let flags = self.flags.clone();
        registry.register(
            Command::new("get-enabled-flags", move |_ctx| {
                let flags = visible_flags(&flags);
                Box::pin(async move { Ok(CommandResult::ok(flags)) })
            })
            .public()
            .params(ParamSchema::new([])),
        );
    }
}

fn visible_flags(flags: &FlagSet) -> Value {
    let names: Set = VISIBLE_FLAGS
        .iter()
        .filter(|name| flags.contains(name))
        .map(|name| Value::kw(*name))
        .collect();
    Value::Set(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_flags_keep_only_the_audited_names() {
        let mut flags = FlagSet::default();
        flags.insert("audit-log");
        flags.insert("telemetry");
        flags.insert("registration");
        let value = visible_flags(&flags);
        let items = value.items().expect("set");
        assert_eq!(items.len(), 2);
        assert!(items
            .iter()
            .any(|item| item.as_keyword() == Some("audit-log")));
        assert!(items
            .iter()
            .any(|item| item.as_keyword() == Some("telemetry")));
    }

    #[test]
    fn visible_flags_are_empty_when_disabled() {
        let value = visible_flags(&FlagSet::default());
        assert!(value.items().expect("set").is_empty());
    }
}
