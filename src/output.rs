use std::collections::BTreeMap;
use std::fmt;

use serde::Serialize;

use crate::compare::{Changes, Condition, FirewallChanges, ModelDiff, UnitChanges, Verdict};
use crate::eval::Source as System;
use crate::machine::{Generation, Listener, Observation};
use crate::plan::{Bindings, Mode, Prediction};
use crate::position::Position;

pub const LEGEND: &str = "= computed  ~ observed  ! proven";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Flops,
    Iets,
    Ssh,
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

    pub fn unreachable(message: impl Into<String>) -> Self {
        Self {
            code: "unreachable".into(),
            source: Source::Ssh,
            message: message.into(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self.code.as_str() {
            "unreachable" => 75,
            "binding-changed" => 3,
            _ => 2,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    Computed,
    Observed,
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

pub fn observed<T>(value: T) -> Evidenced<T> {
    Evidenced {
        value,
        evidence: Evidence::Observed,
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Obtained<T> {
    Known(Evidenced<T>),
    Unknown {
        value: (),
        evidence: (),
        reason: String,
    },
}

impl<T> Obtained<T> {
    pub fn unknown(reason: &str) -> Self {
        Obtained::Unknown {
            value: (),
            evidence: (),
            reason: reason.to_string(),
        }
    }

    fn known(&self) -> Option<&T> {
        match self {
            Obtained::Known(evidenced) => Some(&evidenced.value),
            Obtained::Unknown { .. } => None,
        }
    }
}

fn nixos<T>(
    observation: &Observation,
    value: impl FnOnce(&crate::machine::Nixos) -> T,
) -> Obtained<T> {
    match &observation.nixos {
        Some(nixos) => Obtained::Known(observed(value(nixos))),
        None => Obtained::unknown("unsupported-platform"),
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
    pub drv: String,
    pub out: String,
    pub generation: Option<u32>,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineStatus {
    pub name: String,
    pub error: Option<Error>,
    pub current: Obtained<String>,
    pub booted: Obtained<String>,
    pub profile: Obtained<Option<u32>>,
    pub source: Obtained<Option<String>>,
    pub differs: Option<Obtained<bool>>,
    pub failed_units: Obtained<Vec<String>>,
    pub position: Obtained<Position>,
}

impl MachineStatus {
    pub fn new(
        name: &str,
        observation: Result<&Observation, &Error>,
        differs: Option<Obtained<bool>>,
        position: impl FnOnce(&Observation) -> Position,
    ) -> Self {
        match observation {
            Ok(observation) => MachineStatus {
                name: name.to_string(),
                error: None,
                current: Obtained::Known(observed(observation.current.out.clone())),
                booted: nixos(observation, |n| n.booted.out.clone()),
                profile: Obtained::Known(observed(observation.profile)),
                source: Obtained::Known(observed(observation.current.source.clone())),
                differs,
                failed_units: nixos(observation, |n| n.failed_units.clone()),
                position: Obtained::Known(computed(position(observation))),
            },
            Err(error) => MachineStatus {
                name: name.to_string(),
                error: Some(error.clone()),
                current: Obtained::unknown(&error.code),
                booted: Obtained::unknown(&error.code),
                profile: Obtained::unknown(&error.code),
                source: Obtained::unknown(&error.code),
                differs,
                failed_units: Obtained::unknown(&error.code),
                position: Obtained::unknown(&error.code),
            },
        }
    }

    fn exit_code(&self) -> u8 {
        match (&self.error, &self.differs) {
            (Some(error), _) => error.exit_code(),
            (None, Some(Obtained::Unknown { .. })) => 2,
            (None, Some(Obtained::Known(differs))) => u8::from(differs.value),
            (None, None) => 0,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct StatusResult {
    pub machines: Vec<MachineStatus>,
    #[serde(skip)]
    pub to: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowResult {
    pub current: Evidenced<String>,
    pub booted: Obtained<String>,
    pub source: Evidenced<Option<String>>,
    pub profile: Evidenced<Option<u32>>,
    pub generations: Evidenced<Vec<Generation>>,
    pub failed_units: Obtained<Vec<String>>,
    pub listeners: Obtained<Vec<Listener>>,
}

impl ShowResult {
    pub fn new(observation: &Observation) -> Self {
        ShowResult {
            current: observed(observation.current.out.clone()),
            booted: nixos(observation, |n| n.booted.out.clone()),
            source: observed(observation.current.source.clone()),
            profile: observed(observation.profile),
            generations: observed(observation.generations.clone()),
            failed_units: nixos(observation, |n| n.failed_units.clone()),
            listeners: nixos(observation, |n| n.listeners.clone()),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Current {
    #[serde(rename = "ref")]
    pub reference: &'static str,
    pub out: String,
    pub generation: Option<u32>,
    pub evidence: Evidence,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanResult {
    pub flops: u8,
    pub host: String,
    pub mode: Mode,
    pub from: Current,
    pub to: SystemRef,
    pub bound: Bindings,
    pub same_modulo_source: Obtained<bool>,
    pub predict: Evidenced<Prediction>,
    pub model: Obtained<ModelDiff>,
}

pub enum Report {
    Status(StatusResult),
    Show(ShowResult),
    Diff(Box<DiffResult>),
    Impact(ImpactResult),
    Plan(Box<PlanResult>),
}

impl Report {
    pub fn exit_code(&self) -> u8 {
        match self {
            Report::Status(status) => {
                let codes = status.machines.iter().map(MachineStatus::exit_code);
                codes.max().unwrap_or(0)
            }
            Report::Show(_) => 0,
            Report::Diff(diff) => u8::from(!diff.same_modulo_source.value),
            Report::Impact(impact) => u8::from(impact.differs()),
            Report::Plan(_) => 0,
        }
    }

    pub fn text(&self) -> String {
        let mut out = vec![LEGEND.to_string()];
        match self {
            Report::Status(status) => status_text(status, &mut out),
            Report::Show(show) => show_text(show, &mut out),
            Report::Diff(diff) => diff_text(diff, &mut out),
            Report::Impact(impact) => impact_text(impact, &mut out),
            Report::Plan(plan) => plan_text(plan, &mut out),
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
        Ok(Report::Status(status)) => envelope(command, Some(status), None),
        Ok(Report::Show(show)) => envelope(command, Some(show), None),
        Ok(Report::Diff(diff)) => envelope(command, Some(diff), None),
        Ok(Report::Impact(impact)) => envelope(command, Some(impact), None),
        Ok(Report::Plan(plan)) => envelope(command, Some(plan), None),
        Err(error) => envelope::<()>(command, None, Some(error)),
    };
    text + "\n"
}

fn status_text(status: &StatusResult, out: &mut Vec<String>) {
    for machine in &status.machines {
        let (Some(current), None) = (machine.current.known(), &machine.error) else {
            let error = machine
                .error
                .as_ref()
                .expect("an unknown current has an error");
            out.push(format!(
                "  {} {}: {}",
                machine.name, error.code, error.message
            ));
            continue;
        };
        let mut parts = vec![match machine.profile.known() {
            Some(Some(n)) => format!("~ {} {current} profile {n}", machine.name),
            _ => format!("~ {} {current} no profile", machine.name),
        }];
        if let Some(booted) = machine.booted.known() {
            parts.push(match booted == current {
                true => "booted the same".to_string(),
                false => format!("booted {booted}"),
            });
        }
        parts.push(match machine.source.known() {
            Some(Some(source)) => format!("source {source}"),
            _ => "no source link".to_string(),
        });
        match machine.failed_units.known() {
            Some(units) if units.is_empty() => parts.push("no failed units".to_string()),
            Some(units) => parts.push(format!("failed units {}", units.join(" "))),
            None => {}
        }
        let to = status.to.as_deref().unwrap_or_default();
        match &machine.differs {
            Some(Obtained::Known(differs)) => parts.push(format!(
                "= {} {to}",
                match differs.value {
                    true => "differs from",
                    false => "same modulo source as",
                }
            )),
            Some(Obtained::Unknown { reason, .. }) => {
                parts.push(format!("unknown whether it differs from {to}: {reason}"))
            }
            None => {}
        }
        out.push(parts.join(", "));
    }
}

fn show_text(show: &ShowResult, out: &mut Vec<String>) {
    out.push(format!("~ current {}", show.current.value));
    if let Some(booted) = show.booted.known() {
        out.push(format!("~ booted {booted}"));
    }
    out.push(match &show.source.value {
        Some(source) => format!("~ source {source}"),
        None => "~ no source link".to_string(),
    });
    out.push(match show.profile.value {
        Some(n) => format!("~ profile generation {n}"),
        None => "~ no system profile".to_string(),
    });
    for generation in &show.generations.value {
        let link = &generation.link;
        out.push(match &link.source {
            Some(source) => format!(
                "~ generation {} {} source {source}",
                generation.number, link.out
            ),
            None => format!("~ generation {} {}", generation.number, link.out),
        });
    }
    if let Some(units) = show.failed_units.known() {
        out.push(match units.is_empty() {
            true => "~ no failed units".to_string(),
            false => format!("~ failed units {}", units.join(" ")),
        });
    }
    if let Some(listeners) = show.listeners.known() {
        let listeners: Vec<String> = listeners
            .iter()
            .map(|l| format!("{}:{}", l.address, l.port))
            .collect();
        out.push(format!("~ listening {}", listeners.join(" ")));
    }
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
        let (mark, generation) = match (&system.evidence, system.generation) {
            (Evidence::Computed, _) => ("=", String::new()),
            (Evidence::Observed, Some(n)) => ("~", format!(" generation {n}")),
            (Evidence::Observed, None) => ("~", String::new()),
        };
        out.push(format!(
            "{mark} {side} {}{generation} {}",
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
    model_text(
        &diff.units.value,
        &diff.firewall.value,
        &diff.vhosts.value,
        &diff.state_dirs.value,
        out,
    );
}

fn model_text(
    units: &UnitChanges,
    firewall: &FirewallChanges,
    vhosts: &Changes,
    dirs: &Changes,
    out: &mut Vec<String>,
) {
    lines(
        out,
        "units",
        &[
            ("changed", &units.changed),
            ("added", &units.added),
            ("removed", &units.removed),
        ],
    );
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

fn plan_text(plan: &PlanResult, out: &mut Vec<String>) {
    let from = &plan.from;
    out.push(match from.generation {
        Some(n) => format!("~ from current generation {n} {}", from.out),
        None => format!("~ from current {}", from.out),
    });
    out.push(format!(
        "= to {} {}",
        revision(&plan.to.revision),
        plan.to.out
    ));
    out.push(match &plan.same_modulo_source {
        Obtained::Known(same) => format!(
            "= same modulo source: {}",
            match same.value {
                true => "yes",
                false => "no",
            }
        ),
        Obtained::Unknown { reason, .. } => format!("  same modulo source: unknown, {reason}"),
    });
    match &plan.model {
        Obtained::Known(model) => {
            let model = &model.value;
            model_text(
                &model.units,
                &model.firewall,
                &model.vhosts,
                &model.state_dirs,
                out,
            )
        }
        Obtained::Unknown { reason, .. } => out.push(format!("  model: unknown, {reason}")),
    }
    let predict = &plan.predict.value;
    for (verb, units) in [
        ("stop", &predict.stop),
        ("restart", &predict.restart),
        ("reload", &predict.reload),
        ("start", &predict.start),
    ] {
        if !units.is_empty() {
            out.push(format!("~ would {verb}: {}", units.join(", ")));
        }
    }
    out.extend(predict.other.iter().map(|line| format!("~ {line}")));
    let bound = &plan.bound;
    out.push(format!(
        "  mode {}",
        match plan.mode {
            Mode::Switch => "switch",
            Mode::Boot => "boot",
            Mode::Test => "test",
        }
    ));
    out.push(match &bound.host_key {
        Some(key) => format!("~ host key {key}"),
        None => "~ no host key, the machine is local".to_string(),
    });
    out.push(match &bound.profile {
        Some(profile) => format!("~ profile {profile}"),
        None => "~ no system profile".to_string(),
    });
    out.push(format!("~ gc root {}", bound.gc_root));
}
