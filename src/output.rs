use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;

use serde::Serialize;

use Evidence::{Computed, Observed};

use crate::compare::{Changes, Condition, FirewallChanges, ModelDiff, UnitChanges, Verdict};
use crate::eval::Source as System;
use crate::fleet::{Class, Machine};
use crate::machine::{Generation, Link, Listener, Observation};
use crate::plan::{Bindings, Mode, Prediction};
use crate::position::{Place, Position};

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

    fn display(&self, format: impl FnOnce(&T) -> String) -> String {
        match self {
            Self::Known(value) => format(&value.value),
            Self::Unknown { reason, .. } => reason.clone(),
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
    pub profile: Obtained<Option<u32>>,
    pub differs: Option<Obtained<bool>>,
    pub failed_units: Obtained<Vec<String>>,
    pub position: Obtained<Position>,
    pub boot_required: Obtained<bool>,
    pub state: State,
    pub class: Class,
    pub target_host: Option<String>,
    pub reachable: bool,
    pub current: Obtained<Link>,
    pub booted: Obtained<Link>,
    pub generations: Obtained<Vec<Generation>>,
    pub boot_parts: Obtained<Option<Vec<String>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    Pending,
    Problem,
    Unknown,
}

fn boot_required(observation: &Observation, nixos: &crate::machine::Nixos) -> bool {
    match &nixos.boot_parts {
        Some(parts) => !parts.is_empty(),
        None => nixos.booted.out != observation.current.out,
    }
}

impl MachineStatus {
    pub fn new(
        name: &str,
        machine: &Machine,
        observation: Result<&Observation, &Error>,
        differs: Option<Obtained<bool>>,
        position: impl FnOnce(&Observation) -> Position,
    ) -> Self {
        match observation {
            Ok(observation) => MachineStatus {
                error: None,
                booted: nixos(observation, |n| n.booted.clone()),
                profile: Obtained::Known(observed(observation.profile)),
                differs,
                failed_units: nixos(observation, |n| n.failed_units.clone()),
                position: Obtained::Known(computed(position(observation))),
                boot_required: nixos(observation, |n| boot_required(observation, n)),
                state: State::Unknown,
                name: name.to_string(),
                class: machine.class,
                target_host: machine.target_host.clone(),
                reachable: true,
                current: Obtained::Known(observed(observation.current.clone())),
                generations: Obtained::Known(observed(observation.generations.clone())),
                boot_parts: nixos(observation, |n| n.boot_parts.clone()),
            }
            .with_state(),
            Err(error) => MachineStatus {
                error: Some(error.clone()),
                current: Obtained::unknown(&error.code),
                booted: Obtained::unknown(&error.code),
                profile: Obtained::unknown(&error.code),
                differs,
                failed_units: Obtained::unknown(&error.code),
                position: Obtained::unknown(&error.code),
                boot_required: Obtained::unknown(&error.code),
                state: State::Problem,
                name: name.to_string(),
                class: machine.class,
                target_host: machine.target_host.clone(),
                reachable: error.code != "unreachable",
                generations: Obtained::unknown(&error.code),
                boot_parts: Obtained::unknown(&error.code),
            },
        }
    }

    fn with_state(mut self) -> Self {
        let failed = self
            .failed_units
            .known()
            .is_some_and(|units| !units.is_empty());
        let position = self.position.known();
        let off = position.is_some_and(|p| p.place == Place::NotOnRef);
        let unplaced = position
            .is_none_or(|p| matches!(p.place, Place::NotInCheckout | Place::Unknown { .. }));
        let behind = position
            .is_some_and(|p| p.dirty || matches!(p.place, Place::OnRef { behind } if behind > 0));
        let differs = matches!(&self.differs, Some(Obtained::Known(d)) if d.value);
        let reboot = self.boot_required.known() == Some(&true);
        self.state = match () {
            _ if failed || off => State::Problem,
            _ if unplaced => State::Unknown,
            _ if behind || differs || reboot => State::Pending,
            _ => State::Ok,
        };
        self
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
#[serde(rename_all = "camelCase")]
pub struct StatusResult {
    pub version: u8,
    pub observed_at: i64,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub to: Option<String>,
    pub machines: Vec<MachineStatus>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowResult {
    pub current: Evidenced<String>,
    pub booted: Obtained<String>,
    pub source: Evidenced<Option<String>>,
    pub profile: Evidenced<Option<u32>>,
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
            failed_units: nixos(observation, |n| n.failed_units.clone()),
            listeners: nixos(observation, |n| n.listeners.clone()),
        }
    }
}

#[derive(Serialize)]
pub struct MarkedGeneration {
    #[serde(flatten)]
    generation: Generation,
    current: bool,
    booted: Option<bool>,
}

#[derive(Serialize)]
pub struct Generations {
    generations: Evidenced<Vec<MarkedGeneration>>,
}

impl Generations {
    pub fn new(observation: Observation) -> Self {
        let current = observation.generation(&observation.current.out);
        let booted = observation
            .nixos
            .as_ref()
            .map(|n| observation.generation(&n.booted.out));
        let rows = observation
            .generations
            .into_iter()
            .map(|generation| MarkedGeneration {
                current: Some(generation.number) == current,
                booted: booted.map(|n| Some(generation.number) == n),
                generation,
            })
            .collect();
        Self {
            generations: observed(rows),
        }
    }

    fn table(&self) -> Table {
        let mut table = Table::new(
            &["generation", "system", "current", "booted"].map(|name| (name, Some(Observed))),
        );
        for entry in &self.generations.value {
            let mark = |active| if active { "yes" } else { "" }.into();
            table.row([
                entry.generation.number.to_string(),
                store_label(&entry.generation.link.out),
                mark(entry.current),
                entry.booted.map(mark).unwrap_or_default(),
            ]);
        }
        table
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

#[derive(Serialize)]
pub struct NamedMachine {
    pub name: String,
    #[serde(flatten)]
    pub machine: Machine,
}

#[derive(Serialize)]
pub struct Machines {
    pub machines: Vec<NamedMachine>,
}

#[derive(Serialize)]
pub struct NamedDiff {
    pub name: String,
    #[serde(flatten)]
    pub result: DiffResult,
}

#[derive(Serialize)]
pub struct FleetDiff {
    pub machines: Vec<NamedDiff>,
}

#[derive(Serialize)]
pub struct FleetPlan {
    pub flops: u8,
    pub mode: Mode,
    pub to: PlanTarget,
    pub machines: BTreeMap<String, MachinePlan>,
}

#[derive(Serialize)]
pub struct PlanTarget {
    #[serde(rename = "ref")]
    pub reference: String,
    pub rev: Option<String>,
}

#[derive(Serialize)]
pub struct MachinePlan {
    bound: BoundTarget,
    predict: Evidenced<Prediction>,
}

#[derive(Serialize)]
struct BoundTarget {
    target: String,
    #[serde(flatten)]
    machine: Bindings,
}

impl From<PlanResult> for MachinePlan {
    fn from(plan: PlanResult) -> Self {
        Self {
            bound: BoundTarget {
                target: plan.to.out,
                machine: plan.bound,
            },
            predict: plan.predict,
        }
    }
}

pub enum Report {
    FleetDiff(FleetDiff),
    FleetPlan(FleetPlan),
    Machines(Machines),
    Help,
    Version,
    Status(StatusResult),
    Show(ShowResult),
    Generations(Generations),
    Diff(Box<DiffResult>),
    Impact(ImpactResult),
    Plan(Box<PlanResult>),
}

impl Report {
    pub fn exit_code(&self) -> u8 {
        match self {
            Report::Machines(_) | Report::Help | Report::Version => 0,
            Report::Status(status) => {
                let codes = status.machines.iter().map(MachineStatus::exit_code);
                codes.max().unwrap_or(0)
            }
            Report::Show(_) | Report::Generations(_) => 0,
            Report::Diff(diff) => u8::from(!diff.same_modulo_source.value),
            Report::Impact(impact) => u8::from(impact.differs()),
            Report::FleetDiff(diff) => u8::from(
                diff.machines
                    .iter()
                    .any(|m| !m.result.same_modulo_source.value),
            ),
            Report::Plan(_) | Report::FleetPlan(_) => 0,
        }
    }

    pub fn text(&self, style: &Style) -> String {
        let mut out = vec![LEGEND.to_string()];
        match self {
            Report::Help => return crate::help::usage(),
            Report::Version => return format!("flops {}\n", env!("CARGO_PKG_VERSION")),
            Report::Machines(list) => {
                let mut table = Table::new(
                    &["name", "class", "system", "tags", "targetHost"]
                        .map(|name| (name, Some(Computed))),
                );
                for entry in &list.machines {
                    let machine = &entry.machine;
                    table.row([
                        entry.name.clone(),
                        match machine.class {
                            Class::Nixos => "nixos",
                            Class::Darwin => "darwin",
                        }
                        .into(),
                        machine.system.clone().unwrap_or_default(),
                        machine.tags.join(", "),
                        machine.target_host.clone().unwrap_or_default(),
                    ]);
                }
                return table.render(style);
            }
            Report::Status(status) => return status_text(status, style).render(style),
            Report::Show(show) => return show_text(show).render(style),
            Report::FleetDiff(diff) => {
                let observed = diff.machines.iter().any(|m| {
                    m.result.from.evidence == Observed || m.result.to.evidence == Observed
                });
                let system = if observed { Observed } else { Computed };
                let mut table =
                    Table::new(&[("machine", Some(system)), ("comparison", Some(Computed))]);
                for machine in &diff.machines {
                    table.row([
                        machine.name.clone(),
                        if machine.result.same_modulo_source.value {
                            "same"
                        } else {
                            "differs"
                        }
                        .into(),
                    ]);
                }
                return table.render(style);
            }
            Report::FleetPlan(plan) => {
                let mut table = Table::new(&[
                    ("machine", None),
                    ("would", Some(Observed)),
                    ("unit", Some(Observed)),
                ]);
                for (name, machine) in &plan.machines {
                    let predict = &machine.predict.value;
                    for (action, units) in [
                        ("stop", &predict.stop),
                        ("restart", &predict.restart),
                        ("reload", &predict.reload),
                        ("start", &predict.start),
                    ] {
                        for unit in units {
                            table.row([name.clone(), action.into(), unit.clone()]);
                        }
                    }
                }
                return table.render(style);
            }
            Report::Generations(history) => return history.table().render(style),
            Report::Diff(diff) => diff_text(diff, &mut out),
            Report::Impact(impact) => impact_text(impact, &mut out),
            Report::Plan(plan) => plan_text(plan, &mut out),
        }
        out.join("\n") + "\n"
    }
}

#[derive(Serialize)]
struct Failure<'a> {
    error: &'a Error,
}

pub fn json(report: Result<&Report, &Error>) -> String {
    fn text<T: Serialize>(value: T) -> String {
        serde_json::to_string(&value).expect("the result serializes") + "\n"
    }
    match report {
        Ok(Report::Help) => text(crate::help::HELP),
        Ok(Report::Version) => text(serde_json::json!({ "version": env!("CARGO_PKG_VERSION") })),
        Ok(Report::Machines(machines)) => text(machines),
        Ok(Report::Status(status)) => text(status),
        Ok(Report::Generations(history)) => text(history),
        Ok(Report::Show(show)) => text(show),
        Ok(Report::Diff(diff)) => text(diff),
        Ok(Report::Impact(impact)) => text(impact),
        Ok(Report::FleetDiff(diff)) => text(diff),
        Ok(Report::FleetPlan(plan)) => text(plan),
        Ok(Report::Plan(plan)) => text(plan),
        Err(error) => text(Failure { error }),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub color: bool,
    pub now: i64,
}

pub fn colored(terminal: bool, var: impl Fn(&str) -> Option<OsString>) -> bool {
    let set = |name| var(name).filter(|value| !value.is_empty());
    match (set("NO_COLOR"), set("CLICOLOR_FORCE")) {
        (Some(_), _) => false,
        (None, Some(force)) if force != "0" => true,
        _ => terminal,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    Bold,
    Dim,
    Green,
    Yellow,
    Red,
    Grey,
}

fn paint(style: &Style, tone: Tone, text: &str) -> String {
    let code = match tone {
        Tone::Plain => return text.to_string(),
        Tone::Bold => "1",
        Tone::Dim => "2",
        Tone::Green => "32",
        Tone::Yellow => "33",
        Tone::Red => "31",
        Tone::Grey => "90",
    };
    match style.color && !text.is_empty() {
        true => format!("\x1b[{code}m{text}\x1b[0m"),
        false => text.to_string(),
    }
}

fn short(rev: &str) -> &str {
    rev.get(..7).unwrap_or(rev)
}

fn age(style: &Style, committed: Option<i64>) -> Option<String> {
    let seconds = (style.now - committed?).max(0);
    Some(match seconds {
        s if s >= 86400 => format!("{}d", s / 86400),
        s if s >= 3600 => format!("{}h", s / 3600),
        s => format!("{}m", s / 60),
    })
}

fn label(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let name = base.get(33..).unwrap_or_default();
    let (class, rest) = match name.strip_prefix("darwin-system") {
        Some(rest) => ("darwin", rest),
        None => ("nixos", name.strip_prefix("nixos-system-").unwrap_or(name)),
    };
    let version = match class {
        "nixos" => rest.rsplit_once('-').map(|(_, v)| v).unwrap_or_default(),
        _ => rest.trim_start_matches('-'),
    };
    match version {
        "" => class.to_string(),
        version => format!("{class} {version}"),
    }
}

fn source_cell(style: &Style, machine: &MachineStatus) -> (String, Tone) {
    if let Some(error) = &machine.error {
        let reason = error.message.rsplit(": ").next().unwrap_or(&error.message);
        return (format!("unreachable: {reason}"), Tone::Red);
    }
    let Some(position) = machine.position.known() else {
        return ("unknown".into(), Tone::Grey);
    };
    let reference = position.reference.as_deref().unwrap_or("main");
    let reference = reference.strip_prefix("origin/").unwrap_or(reference);
    let commit = |words: Vec<String>| {
        let mut words = words;
        if let Some(rev) = &position.rev {
            words.push(short(rev).to_string());
        }
        words.extend(age(style, position.committed));
        words.join(" ")
    };
    let dirty = if position.dirty { "+dirty" } else { "" };
    match &position.place {
        Place::OnRef { behind: 0 } if !position.dirty => (reference.to_string(), Tone::Green),
        Place::OnRef { behind: 0 } => (commit(vec![format!("{reference}{dirty}")]), Tone::Yellow),
        Place::OnRef { behind } => (
            commit(vec![format!("{reference}~{behind}{dirty}")]),
            Tone::Yellow,
        ),
        Place::NotOnRef => (
            commit(vec![format!("not on {reference}{dirty}")]),
            Tone::Red,
        ),
        Place::NotInCheckout => (
            format!(
                "not in checkout {}",
                position.rev.as_deref().map(short).unwrap_or_default()
            ),
            Tone::Grey,
        ),
        Place::Unknown { .. } => match machine.current.known() {
            Some(current) => (
                format!("unknown \u{b7} {}", store_label(&current.out)),
                Tone::Grey,
            ),
            None => ("unknown".into(), Tone::Grey),
        },
    }
}

fn status_text(status: &StatusResult, style: &Style) -> Table {
    let mut headers = vec![
        ("", None),
        ("machine", None),
        ("source", Some(Computed)),
        ("boot", Some(Observed)),
        ("failed", Some(Observed)),
    ];
    if status.to.is_some() {
        headers.push(("comparison", Some(Computed)));
    }
    let mut table = Table::new(&headers);
    for machine in &status.machines {
        let (mark, tone) = match machine.state {
            State::Ok => ("\u{25cf}", Tone::Green),
            State::Pending => ("\u{25cf}", Tone::Yellow),
            State::Problem => ("\u{2717}", Tone::Red),
            State::Unknown => ("?", Tone::Grey),
        };
        let boot = match machine.boot_required.known() {
            Some(true) => ("required".to_string(), Tone::Yellow),
            Some(false) => ("ok".to_string(), Tone::Plain),
            None => (String::new(), Tone::Plain),
        };
        let failed = match machine.failed_units.known().map(Vec::as_slice) {
            Some([first, rest @ ..]) => {
                let more = match rest.len() {
                    0 => String::new(),
                    n => format!(" +{n}"),
                };
                (format!("{first}{more}"), Tone::Red)
            }
            _ => (String::new(), Tone::Plain),
        };
        let mut row = vec![
            (mark.to_string(), tone),
            (machine.name.clone(), Tone::Plain),
            source_cell(style, machine),
            boot,
            failed,
        ];
        match &machine.differs {
            Some(Obtained::Known(differs)) if differs.value => {
                row.push(("differs".into(), Tone::Yellow))
            }
            Some(Obtained::Known(_)) => row.push(("same".into(), Tone::Plain)),
            Some(Obtained::Unknown { .. }) => row.push(("unknown".into(), Tone::Grey)),
            None if status.to.is_some() => row.push((String::new(), Tone::Plain)),
            None => {}
        }
        table.rows.push(row);
    }
    table
}

struct Table {
    rows: Vec<Vec<(String, Tone)>>,
}

impl Table {
    fn new(columns: &[(&str, Option<Evidence>)]) -> Self {
        let mut evidence = columns.iter().filter_map(|(_, evidence)| *evidence);
        let mixed = evidence
            .next()
            .is_some_and(|first| evidence.any(|other| first != other));
        let header = columns
            .iter()
            .map(|(name, evidence)| {
                let title = match (mixed, evidence) {
                    (true, Some(Computed)) => format!("= {name}"),
                    (true, Some(Observed)) => format!("~ {name}"),
                    _ => name.to_string(),
                };
                (title, Tone::Bold)
            })
            .collect();
        Self { rows: vec![header] }
    }

    fn row<const N: usize>(&mut self, cells: [String; N]) {
        self.rows
            .push(cells.into_iter().map(|s| (s, Tone::Plain)).collect());
    }

    fn render(&self, style: &Style) -> String {
        let mut lines = Vec::new();
        table(style, &self.rows, &mut lines);
        lines.join("\n") + "\n"
    }
}

fn table(style: &Style, rows: &[Vec<(String, Tone)>], out: &mut Vec<String>) {
    let columns = rows.first().map_or(0, Vec::len);
    let widths: Vec<usize> = (0..columns)
        .map(|i| (rows.iter().map(|row| row[i].0.chars().count()).max()).unwrap_or(0))
        .collect();
    let rule = |left: &str, middle: &str, right: &str| {
        let segments: Vec<String> = widths.iter().map(|w| "\u{2500}".repeat(w + 2)).collect();
        paint(
            style,
            Tone::Dim,
            &format!("{left}{}{right}", segments.join(middle)),
        )
    };
    let bar = paint(style, Tone::Dim, "\u{2502}");
    out.push(rule("\u{256d}", "\u{252c}", "\u{256e}"));
    for (i, row) in rows.iter().enumerate() {
        let cells: Vec<String> = (row.iter().zip(&widths))
            .map(|((text, tone), width)| {
                let gap = " ".repeat(width - text.chars().count());
                format!(" {}{gap} ", paint(style, *tone, text))
            })
            .collect();
        out.push(format!("{bar}{}{bar}", cells.join(&bar)));
        if i == 0 {
            out.push(rule("\u{251c}", "\u{253c}", "\u{2524}"));
        }
    }
    out.push(rule("\u{2570}", "\u{2534}", "\u{256f}"));
}

fn store_label(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let Some((hash, name)) = base.split_once('-') else {
        return base.into();
    };
    let label = if name.starts_with("nixos-system-") || name.starts_with("darwin-system") {
        label(path)
    } else {
        name.to_owned()
    };
    format!("{label} {}", short(hash))
}

fn show_list<T>(
    table: &mut Table,
    field: &str,
    values: &Obtained<Vec<T>>,
    display: impl Fn(&T) -> String,
) {
    match values {
        Obtained::Known(entries) => {
            let mut entries = entries.value.iter().map(display);
            table.row([field.into(), entries.next().unwrap_or_default()]);
            for entry in entries {
                table.row([String::new(), entry]);
            }
        }
        Obtained::Unknown { reason, .. } => table.row([field.into(), reason.clone()]),
    }
}

fn show_text(show: &ShowResult) -> Table {
    let mut table = Table::new(&[("field", None), ("value", Some(Observed))]);
    let mut row = |field: &str, value: String| table.row([field.into(), value]);
    row("current", store_label(&show.current.value));
    row("booted", show.booted.display(|s| store_label(s)));
    row(
        "source",
        show.source
            .value
            .as_deref()
            .map(store_label)
            .unwrap_or_else(|| "none".into()),
    );
    row(
        "profile",
        show.profile
            .value
            .map(|n| n.to_string())
            .unwrap_or_else(|| "none".into()),
    );
    show_list(&mut table, "failed", &show.failed_units, String::clone);
    show_list(&mut table, "listen", &show.listeners, |listener| {
        format!("{}:{}", listener.address, listener.port)
    });
    table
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Link, Nixos};

    const NOW: i64 = 1_700_000_000 + 2 * 86400;

    fn path(hash: char, name: &str) -> String {
        format!("/nix/store/{}-{name}", hash.to_string().repeat(32))
    }

    fn link(out: &str, rev: Option<&str>) -> Link {
        Link {
            out: out.into(),
            source: None,
            revision: rev.map(String::from),
        }
    }

    fn nixos(name: &str, rev: Option<&str>, boot: &[&str], failed: &[&str]) -> Observation {
        let current = link(
            &path('b', &format!("nixos-system-{name}-26.11.20261127")),
            rev,
        );
        Observation {
            nixos: Some(Nixos {
                booted: current.clone(),
                boot_parts: Some(boot.iter().map(|p| p.to_string()).collect()),
                failed_units: failed.iter().map(|u| u.to_string()).collect(),
                listeners: vec![],
            }),
            current,
            profile: None,
            generations: vec![],
        }
    }

    fn at(rev: Option<&str>, place: Place) -> Position {
        Position {
            reference: Some("origin/main".into()),
            rev: rev.map(String::from),
            dirty: false,
            committed: rev.map(|_| 1_700_000_000),
            place,
        }
    }

    fn declared(class: Class) -> Machine {
        Machine {
            attr_path: vec![],
            system: None,
            tags: vec![],
            class,
            target_host: None,
        }
    }

    fn machine(name: &str, observation: &Observation, position: Position) -> MachineStatus {
        let class = match observation.nixos {
            Some(_) => Class::Nixos,
            None => Class::Darwin,
        };
        MachineStatus::new(name, &declared(class), Ok(observation), None, |_| position)
    }

    fn fleet() -> StatusResult {
        let (old, side) = ("3f9a1c2".repeat(6), "c41d9e0".repeat(6));
        let unknown = Place::Unknown {
            reason: "no-revision".into(),
        };
        let darwin = Observation {
            current: link(&path('d', "darwin-system-26.11.abc"), Some(&old)),
            profile: None,
            generations: vec![],
            nixos: None,
        };
        let gone = Error::unreachable(
            "root@gone.test: ssh: connect to host gone.test port 22: Operation timed out",
        );
        StatusResult {
            machines: vec![
                machine(
                    "web1",
                    &nixos("web1", Some(&old), &[], &[]),
                    at(Some(&old), Place::OnRef { behind: 0 }),
                ),
                machine(
                    "web2",
                    &nixos("web2", Some(&old), &["kernel"], &[]),
                    at(Some(&old), Place::OnRef { behind: 3 }),
                ),
                machine(
                    "web3",
                    &nixos(
                        "web3",
                        Some(&side),
                        &[],
                        &["nginx.service", "a.service", "b.service"],
                    ),
                    at(Some(&side), Place::NotOnRef),
                ),
                machine("web4", &nixos("web4", None, &[], &[]), at(None, unknown)),
                machine(
                    "laptop",
                    &darwin,
                    at(Some(&old), Place::OnRef { behind: 0 }),
                ),
                MachineStatus::new(
                    "gone",
                    &declared(Class::Nixos),
                    Err(&gone),
                    None,
                    |_| unreachable!(),
                ),
            ],
            version: 1,
            observed_at: NOW,
            reference: Some("origin/main".into()),
            to: None,
        }
    }

    #[test]
    fn status_draws_a_boxed_table_with_one_row_per_machine() {
        let style = Style {
            color: false,
            now: NOW,
        };
        let text = Report::Status(fleet()).text(&style);
        assert_eq!(
            text,
            "\
╭───┬─────────┬────────────────────────────────────────┬──────────┬──────────────────╮
│   │ machine │ = source                               │ ~ boot   │ ~ failed         │
├───┼─────────┼────────────────────────────────────────┼──────────┼──────────────────┤
│ ● │ web1    │ main                                   │ ok       │                  │
│ ● │ web2    │ main~3 3f9a1c2 2d                      │ required │                  │
│ ✗ │ web3    │ not on main c41d9e0 2d                 │ ok       │ nginx.service +2 │
│ ? │ web4    │ unknown · nixos 26.11.20261127 bbbbbbb │ ok       │                  │
│ ● │ laptop  │ main                                   │          │                  │
│ ✗ │ gone    │ unreachable: Operation timed out       │          │                  │
╰───┴─────────┴────────────────────────────────────────┴──────────┴──────────────────╯
"
        );
    }

    #[test]
    fn each_state_has_its_mark_and_color() {
        let style = Style {
            color: true,
            now: NOW,
        };
        let text = Report::Status(fleet()).text(&style);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[3].contains("\x1b[32m●\x1b[0m"), "{}", lines[3]);
        assert!(lines[4].contains("\x1b[33m●\x1b[0m"), "{}", lines[4]);
        assert!(lines[4].contains("\x1b[33mrequired\x1b[0m"), "{}", lines[4]);
        assert!(lines[5].contains("\x1b[31m✗\x1b[0m"), "{}", lines[5]);
        assert!(
            lines[5].contains("\x1b[31mnginx.service +2\x1b[0m"),
            "{}",
            lines[5]
        );
        assert!(lines[6].contains("\x1b[90m?\x1b[0m"), "{}", lines[6]);
        assert!(lines[0].starts_with("\x1b[2m╭"), "{}", lines[0]);
    }

    #[test]
    fn no_color_turns_off_a_terminal_and_clicolor_force_turns_on_a_pipe() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                let found = pairs.iter().find(|(key, _)| *key == name);
                found.map(|(_, value)| OsString::from(value))
            }
        };
        assert!(colored(true, env(&[])));
        assert!(colored(true, env(&[("NO_COLOR", "")])));
        assert!(!colored(true, env(&[("NO_COLOR", "1")])));
        assert!(!colored(false, env(&[])));
        assert!(colored(false, env(&[("CLICOLOR_FORCE", "1")])));
        assert!(!colored(false, env(&[("CLICOLOR_FORCE", "0")])));
        assert!(!colored(
            true,
            env(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")])
        ));
    }

    #[test]
    fn a_failed_unit_outranks_being_behind_and_unknown_outranks_a_reboot() {
        let failing = machine(
            "a",
            &nixos("a", None, &["kernel"], &["x.service"]),
            at(None, Place::OnRef { behind: 2 }),
        );
        assert_eq!(failing.state, State::Problem);
        let unplaced = machine(
            "b",
            &nixos("b", None, &["kernel"], &[]),
            at(None, Place::NotInCheckout),
        );
        assert_eq!(unplaced.state, State::Unknown);
    }

    #[test]
    fn a_dirty_tree_on_main_is_pending_and_off_main_is_a_problem() {
        let rev = "3f9a1c2".repeat(6);
        let dirty = |place| Position {
            dirty: true,
            ..at(Some(&rev), place)
        };
        let style = Style {
            color: false,
            now: NOW,
        };
        let on_main = machine(
            "a",
            &nixos("a", Some(&rev), &[], &[]),
            dirty(Place::OnRef { behind: 0 }),
        );
        assert_eq!(on_main.state, State::Pending);
        assert_eq!(source_cell(&style, &on_main).1, Tone::Yellow);
        let behind = machine(
            "b",
            &nixos("b", Some(&rev), &[], &[]),
            dirty(Place::OnRef { behind: 2 }),
        );
        assert_eq!(source_cell(&style, &behind).1, Tone::Yellow);
        let off = machine(
            "c",
            &nixos("c", Some(&rev), &[], &[]),
            dirty(Place::NotOnRef),
        );
        assert_eq!(off.state, State::Problem);
    }
}
