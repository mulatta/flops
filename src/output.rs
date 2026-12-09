use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

use crate::compare::{Changes, Condition, FirewallChanges, ModelDiff, UnitChanges, Verdict};
use crate::eval::Source as System;

pub const LEGEND: &str = "= computed  ~ observed  ! proven";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Flops,
    Iets,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Error {
    pub code: String,
    pub source: Source,
    pub message: String,
}

impl Error {
    pub fn usage(message: impl Into<String>) -> Self {
        Self::flops("usage", message)
    }

    pub fn flops(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            source: Source::Flops,
            message: message.into(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        2
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    Computed,
}

#[derive(Debug, Serialize)]
pub struct Evidenced<T> {
    pub value: T,
    pub evidence: Evidence,
}

pub fn computed<T>(value: T) -> Evidenced<T> {
    Evidenced {
        value,
        evidence: Evidence::Computed,
    }
}

#[derive(Debug, Serialize)]
pub struct Revision {
    #[serde(rename = "ref")]
    pub reference: String,
    pub rev: Option<String>,
    pub dirty: bool,
}

impl From<&System> for Revision {
    fn from(system: &System) -> Self {
        Revision {
            reference: system.reference.to_string(),
            rev: system.rev.clone(),
            dirty: system.dirty,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct SystemRef {
    #[serde(flatten)]
    pub revision: Revision,
    pub drv: Option<String>,
    pub out: String,
    pub generation: Option<u64>,
    pub evidence: Evidence,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffResult {
    pub from: SystemRef,
    pub to: SystemRef,
    pub same_modulo_source: Evidenced<bool>,
    pub units: Evidenced<UnitChanges>,
    pub firewall: Evidenced<FirewallChanges>,
    pub vhosts: Evidenced<Changes>,
    pub state_dirs: Evidenced<Changes>,
    #[serde(skip)]
    pub verdict: Verdict,
}

impl DiffResult {
    pub fn new(from: SystemRef, to: SystemRef, verdict: Verdict, model: ModelDiff) -> Self {
        DiffResult {
            from,
            to,
            same_modulo_source: computed(verdict.same_modulo_source()),
            units: computed(model.units),
            firewall: computed(model.firewall),
            vhosts: computed(model.vhosts),
            state_dirs: computed(model.state_dirs),
            verdict,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ImpactResult {
    pub from: Revision,
    pub to: Revision,
    pub changed: Evidenced<Vec<String>>,
    pub added: Evidenced<Vec<String>>,
    pub removed: Evidenced<Vec<String>>,
    pub units: Evidenced<BTreeMap<String, UnitChanges>>,
}

impl ImpactResult {
    fn differs(&self) -> bool {
        !(self.changed.value.is_empty()
            && self.added.value.is_empty()
            && self.removed.value.is_empty())
    }
}

pub enum Report {
    Diff(Box<DiffResult>),
    Impact(ImpactResult),
}

impl Report {
    pub fn exit_code(&self) -> u8 {
        u8::from(match self {
            Report::Diff(diff) => !diff.same_modulo_source.value,
            Report::Impact(impact) => impact.differs(),
        })
    }

    pub fn text(&self) -> String {
        let mut out = vec![LEGEND.to_string()];
        match self {
            Report::Diff(diff) => diff_text(diff, &mut out),
            Report::Impact(impact) => impact_text(impact, &mut out),
        }
        out.join("\n") + "\n"
    }
}

#[derive(Serialize)]
struct Envelope<'a, T> {
    flops: u8,
    command: &'a str,
    result: Option<T>,
    error: Option<&'a Error>,
}

pub fn json(command: &str, report: Result<&Report, &Error>) -> String {
    fn envelope<T: Serialize>(command: &str, result: Option<T>, error: Option<&Error>) -> String {
        let envelope = Envelope {
            flops: 1,
            command,
            result,
            error,
        };
        serde_json::to_string(&envelope).expect("the result serializes")
    }
    let text = match report {
        Ok(Report::Diff(diff)) => envelope(command, Some(diff), None),
        Ok(Report::Impact(impact)) => envelope(command, Some(impact), None),
        Err(error) => envelope::<()>(command, None, Some(error)),
    };
    text + "\n"
}

fn revision(revision: &Revision) -> String {
    let mut notes = Vec::new();
    if let Some(rev) = &revision.rev {
        notes.push(rev.chars().take(12).collect::<String>());
    }
    if revision.dirty {
        notes.push("dirty".to_string());
    }
    match notes.is_empty() {
        true => revision.reference.clone(),
        false => format!("{} ({})", revision.reference, notes.join(", ")),
    }
}

fn lines(out: &mut Vec<String>, what: &str, changes: &[(&str, &[String])]) {
    for (verb, items) in changes {
        if !items.is_empty() {
            out.push(format!("= {what} {verb}: {}", items.join(", ")));
        }
    }
}

fn reason(condition: &Condition) -> &'static str {
    match condition {
        Condition::InputDerivations => "input derivations differ",
        Condition::SourceSwap => "the input sources differ by more than one source",
        Condition::OtherParts => "the name, builder, arguments, or outputs differ",
        Condition::LinkLine => "the environment differs outside the source link line",
    }
}

fn diff_text(diff: &DiffResult, out: &mut Vec<String>) {
    for (side, system) in [("from", &diff.from), ("to", &diff.to)] {
        out.push(format!(
            "= {side} {} {}",
            revision(&system.revision),
            system.out
        ));
    }
    out.push(match &diff.verdict {
        Verdict::Equal => "= same modulo source: yes, the same derivation".to_string(),
        Verdict::EqualModuloSource => "= same modulo source: yes".to_string(),
        Verdict::Different(failed) => {
            let reasons: Vec<&str> = failed.iter().map(reason).collect();
            format!("= same modulo source: no, {}", reasons.join("; "))
        }
    });
    let units = &diff.units.value;
    lines(
        out,
        "units",
        &[
            ("changed", &units.changed),
            ("added", &units.added),
            ("removed", &units.removed),
        ],
    );
    let firewall = &diff.firewall.value;
    if firewall.enable.from != firewall.enable.to {
        out.push(format!(
            "= firewall enable: {} -> {}",
            firewall.enable.from, firewall.enable.to
        ));
    }
    lines(
        out,
        "firewall",
        &[
            ("opens", &firewall.opens),
            ("closes", &firewall.closes),
            ("unmodeled", &firewall.unmodeled),
        ],
    );
    let (vhosts, dirs) = (&diff.vhosts.value, &diff.state_dirs.value);
    lines(
        out,
        "vhosts",
        &[("added", &vhosts.added), ("removed", &vhosts.removed)],
    );
    lines(
        out,
        "state directories",
        &[("added", &dirs.added), ("removed", &dirs.removed)],
    );
}

fn impact_text(impact: &ImpactResult, out: &mut Vec<String>) {
    out.push(format!(
        "= from {} to {}",
        revision(&impact.from),
        revision(&impact.to)
    ));
    for name in &impact.changed.value {
        let units = &impact.units.value[name];
        let parts: Vec<String> = [
            ("changed", &units.changed),
            ("added", &units.added),
            ("removed", &units.removed),
        ]
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(verb, items)| format!("units {verb} {}", items.join(", ")))
        .collect();
        out.push(match parts.is_empty() {
            true => format!("= changed {name}, no unit changed"),
            false => format!("= changed {name}: {}", parts.join("; ")),
        });
    }
    out.extend(
        impact
            .added
            .value
            .iter()
            .map(|name| format!("= added {name}")),
    );
    out.extend(
        impact
            .removed
            .value
            .iter()
            .map(|name| format!("= removed {name}")),
    );
    if !impact.differs() {
        out.push("= no machine changes".to_string());
    }
}
