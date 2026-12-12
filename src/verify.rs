use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::listener::{Listener, Protocol};
use crate::machine::Observation;
use crate::output::boot_required;
use crate::plan::Prediction;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Match,
    Unknown,
    Mismatch,
}

#[derive(Debug, Serialize)]
pub struct PortCheck {
    pub result: Verdict,
    pub ok: usize,
    pub missing: Vec<String>,
    pub unexpected: Vec<String>,
}

fn wildcard(listener: &Listener) -> bool {
    matches!(listener.address.as_str(), "*" | "0.0.0.0" | "[::]" | "::")
}

pub fn ports(observation: &Observation) -> PortCheck {
    let mut check = PortCheck {
        result: Verdict::Unknown,
        ok: 0,
        missing: vec![],
        unexpected: vec![],
    };
    let Some(model) = &observation.model else {
        return check;
    };
    let fw = &model.model.firewall;
    if !fw.unmodeled.is_empty() {
        return check;
    }
    let mut allowed = BTreeMap::<_, BTreeSet<&str>>::new();
    if fw.enable {
        let interfaces = fw
            .interfaces
            .iter()
            .map(|(name, ports)| (name.as_str(), ports));
        for (name, ports) in std::iter::once(("", &fw.ports)).chain(interfaces) {
            for (protocol, numbers, ranges) in [
                (Protocol::Tcp, &ports.tcp, &ports.tcp_ranges),
                (Protocol::Udp, &ports.udp, &ports.udp_ranges),
            ] {
                for port in numbers
                    .iter()
                    .copied()
                    .chain(ranges.iter().flat_map(|r| r.from..=r.to))
                {
                    allowed.entry((protocol, port)).or_default().insert(name);
                }
            }
        }
    }
    let mut open = BTreeMap::<_, Vec<&Listener>>::new();
    for socket in observation.listeners.iter().filter(|l| !l.is_loopback()) {
        open.entry((socket.protocol, socket.port))
            .or_default()
            .push(socket);
    }
    let pairs: BTreeSet<_> = open.keys().chain(allowed.keys()).copied().collect();
    for pair @ (protocol, port) in pairs {
        let sockets = open.get(&pair).map_or(&[][..], Vec::as_slice);
        let scopes = allowed.get(&pair);
        let label = format!(
            "{}/{port}",
            match protocol {
                Protocol::Tcp => "tcp",
                Protocol::Udp => "udp",
            }
        );
        let missing = scopes.is_some_and(|rules| {
            rules.iter().any(|name| {
                !sockets.iter().any(|s| {
                    name.is_empty() || wildcard(s) || s.interface.as_deref() == Some(*name)
                })
            })
        });
        let unexpected = fw.enable
            && sockets.iter().any(|s| {
                let trusted = s
                    .interface
                    .as_ref()
                    .is_some_and(|name| fw.trusted_interfaces.contains(name));
                !trusted
                    && !scopes.is_some_and(|rules| {
                        rules.contains("")
                            || wildcard(s)
                            || s.interface
                                .as_deref()
                                .is_some_and(|name| rules.contains(name))
                    })
            });
        if missing {
            check.missing.push(label.clone());
        }
        if unexpected {
            check.unexpected.push(label);
        }
        if !missing && !unexpected {
            check.ok += 1;
        }
    }
    check.result = if check.missing.is_empty() && check.unexpected.is_empty() {
        Verdict::Match
    } else {
        Verdict::Mismatch
    };
    check
}

impl PortCheck {
    pub fn summary(&self) -> String {
        if self.result == Verdict::Unknown {
            return "unknown".into();
        }
        let n = self
            .missing
            .iter()
            .chain(&self.unexpected)
            .collect::<BTreeSet<_>>()
            .len();
        let suffix = if n == 1 { "" } else { "s" };
        format!("{} ok, {n} problem{suffix}", self.ok)
    }
}

pub type Readings = BTreeMap<String, Unit>;

#[derive(Deserialize)]
pub struct Unit {
    invocation: Option<String>,
    reload: Option<String>,
    start: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub current: String,
    pub reboot_required: bool,
    pub failed_units: Vec<String>,
    pub ports: PortCheck,
    pub restarts: BTreeMap<String, Verdict>,
    pub reloads: BTreeMap<String, Verdict>,
    pub result: Verdict,
}

pub fn check(
    state: &Observation,
    target: &str,
    predict: &Prediction,
    before: &Readings,
    after: &Readings,
) -> Verification {
    let ports = ports(state);
    let mut result = ports.result;
    if !state.failed_units.is_empty() || state.current.out != target {
        result = Verdict::Mismatch;
    }
    let mut restarts = BTreeMap::new();
    let mut reloads = BTreeMap::new();
    for unit in &predict.restart {
        let verdict = match (
            before.get(unit).and_then(|u| u.invocation.as_deref()),
            after.get(unit).and_then(|u| u.invocation.as_deref()),
        ) {
            (Some(a), Some(b)) if a != b => Verdict::Match,
            (Some(_), Some(_)) => Verdict::Mismatch,
            _ => Verdict::Unknown,
        };
        restarts.insert(unit.clone(), verdict);
        result = result.max(verdict);
    }
    for unit in &predict.reload {
        let previous = before.get(unit).and_then(|u| u.start.as_ref());
        let current = after.get(unit);
        let verdict = match current.and_then(|u| u.reload.as_deref()) {
            Some("success")
                if current
                    .and_then(|u| u.start.as_ref())
                    .is_some_and(|s| Some(s) != previous) =>
            {
                Verdict::Match
            }
            Some("success") | None => Verdict::Unknown,
            Some(_) => Verdict::Mismatch,
        };
        reloads.insert(unit.clone(), verdict);
        result = result.max(verdict);
    }
    Verification {
        current: state.current.out.clone(),
        reboot_required: boot_required(state, state.nixos.as_ref().expect("NixOS verification")),
        failed_units: state.failed_units.clone(),
        ports,
        restarts,
        reloads,
        result,
    }
}
