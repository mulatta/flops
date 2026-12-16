use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;

use serde::{Deserialize, Serialize};

use Evidence::{Computed, Observed};

use crate::compare::{Both, Condition, ModelDiff};
use crate::eval::Source as System;
use crate::inventory::{Class, Machine};
use crate::listener::Listener;
use crate::machine::{Generation, Link, Observation};
use crate::plan::{Bindings, Prediction};
use crate::position::{Place, Position};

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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failures: Vec<AssertionFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AssertionFailure {
    pub name: String,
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
            failures: Vec::new(),
        }
    }

    pub fn inventory_assertion(failures: Vec<AssertionFailure>) -> Self {
        let mut message = String::from("inventory assertions failed");
        for failure in &failures {
            message.push_str(&format!("\n{}: {}", failure.name, failure.message));
        }
        Self {
            failures,
            ..Self::flops("inventory-assertion", message)
        }
    }

    pub fn unreachable(message: impl Into<String>) -> Self {
        Self {
            code: "unreachable".into(),
            source: Source::Ssh,
            message: message.into(),
            failures: Vec::new(),
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self.code.as_str() {
            "deployment-unknown" => 76,
            "unreachable" => 75,
            "binding-changed" | "locked" => 3,
            "deployment-failed" => 1,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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
            dirty: false,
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

#[derive(Serialize)]
pub struct DiffResult {
    pub machines: Vec<MachineDiff>,
}

#[derive(Serialize)]
pub struct MachineDiff {
    pub name: String,
    #[serde(flatten)]
    pub difference: Difference,
}

#[derive(Serialize)]
#[serde(tag = "change", rename_all = "lowercase")]
pub enum Difference {
    Added,
    Removed,
    Same {
        from: SystemRef,
        to: SystemRef,
    },
    Changed {
        from: SystemRef,
        to: SystemRef,
        reasons: Evidenced<Vec<Condition>>,
        model: Box<Evidenced<ModelDiff>>,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineStatus {
    pub name: String,
    pub error: Option<Error>,
    pub profile: Obtained<Option<u32>>,
    pub failed_units: Obtained<Vec<String>>,
    pub position: Obtained<Position>,
    pub boot_required: Obtained<bool>,
    pub state: State,
    pub class: Class,
    pub target_host: String,
    pub reachable: bool,
    pub current: Obtained<Link>,
    pub booted: Obtained<Link>,
    pub generations: Obtained<Vec<Generation>>,
    pub boot_parts: Obtained<Option<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<flops_protocol::Verification>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    Pending,
    Problem,
    Unknown,
}

pub fn boot_required(observation: &Observation, nixos: &crate::machine::Nixos) -> bool {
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
        position: impl FnOnce(&Observation) -> Position,
    ) -> Self {
        match observation {
            Ok(observation) => MachineStatus {
                error: None,
                verification: observation.verification.clone(),
                worker: observation.worker.clone(),
                booted: nixos(observation, |n| n.booted.clone()),
                profile: Obtained::Known(observed(observation.profile)),
                failed_units: Obtained::Known(observed(observation.failed_units.clone())),
                position: Obtained::Known(computed(position(observation))),
                boot_required: nixos(observation, |n| boot_required(observation, n)),
                state: State::Unknown,
                name: name.to_string(),
                class: machine.config.class,
                target_host: machine.target_host.clone(),
                reachable: true,
                current: Obtained::Known(observed(observation.current.clone())),
                generations: Obtained::Known(observed(observation.generations.clone())),
                boot_parts: nixos(observation, |n| n.boot_parts.clone()),
            }
            .with_state(),
            Err(error) => MachineStatus {
                error: Some(error.clone()),
                verification: None,
                worker: None,
                current: Obtained::unknown(&error.code),
                booted: Obtained::unknown(&error.code),
                profile: Obtained::unknown(&error.code),
                failed_units: Obtained::unknown(&error.code),
                position: Obtained::unknown(&error.code),
                boot_required: Obtained::unknown(&error.code),
                state: State::Problem,
                name: name.to_string(),
                class: machine.config.class,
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
        let reboot = self.boot_required.known() == Some(&true);
        self.state = match () {
            _ if failed || off => State::Problem,
            _ if unplaced => State::Unknown,
            _ if behind || reboot => State::Pending,
            _ => State::Ok,
        };
        self
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResult {
    pub version: u8,
    pub observed_at: i64,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub machines: Vec<MachineStatus>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowResult {
    pub current: Evidenced<String>,
    pub booted: Obtained<String>,
    pub revision: Evidenced<Option<String>>,
    pub source: Evidenced<Option<String>>,
    pub profile: Evidenced<Option<u32>>,
    pub failed_units: Evidenced<Vec<String>>,
    pub listeners: Evidenced<Vec<Listener>>,
    #[serde(skip)]
    ports: Option<flops_protocol::PortCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

impl ShowResult {
    pub fn new(observation: &Observation) -> Self {
        ShowResult {
            current: observed(observation.current.out.clone()),
            booted: nixos(observation, |n| n.booted.out.clone()),
            revision: observed(observation.current.revision.clone()),
            source: observed(observation.current.source.clone()),
            profile: observed(observation.profile),
            failed_units: observed(observation.failed_units.clone()),
            listeners: observed(observation.listeners.clone()),
            ports: observation.verification.as_ref().map(|v| v.ports.clone()),
            worker: observation.worker.clone(),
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

#[derive(Serialize)]
pub struct PlanTarget {
    #[serde(rename = "ref")]
    pub reference: String,
    pub rev: Option<String>,
}

#[derive(Serialize)]
pub struct MachinePlan {
    pub preparation: crate::plan::Preparation,
    pub bound: Bindings,
    pub predict: Evidenced<Prediction>,
}

#[derive(Serialize)]
pub struct PlanResult {
    pub to: PlanTarget,
    pub machines: BTreeMap<String, MachinePlan>,
}

#[derive(Serialize)]
pub struct NamedMachine {
    pub name: String,
    #[serde(rename = "buildHost")]
    pub build_host: String,
    #[serde(flatten)]
    pub machine: Machine,
}

#[derive(Serialize)]
pub struct Machines {
    pub machines: Vec<NamedMachine>,
}

pub enum Report {
    Machines(Machines),
    Help,
    Version,
    Status(StatusResult),
    Show(Box<ShowResult>),
    Generations(Generations),
    Diff(DiffResult),
    Plan(PlanResult),
    Apply(crate::apply::Deployment),
}

impl Report {
    pub fn exit_code(&self) -> u8 {
        match self {
            Report::Machines(_) | Report::Help | Report::Version => 0,
            Report::Status(status) => status
                .machines
                .iter()
                .filter_map(|machine| machine.error.as_ref())
                .map(Error::exit_code)
                .max()
                .unwrap_or(0),
            Report::Show(_) | Report::Generations(_) => 0,
            Report::Diff(diff) => u8::from(
                diff.machines
                    .iter()
                    .any(|m| !matches!(m.difference, Difference::Same { .. })),
            ),
            Report::Plan(_) => 0,
            Report::Apply(deploy) => deploy.exit_code(),
        }
    }

    pub fn text(&self, style: &Style) -> String {
        match self {
            Report::Help => return crate::help::usage(),
            Report::Version => return format!("flops {}\n", env!("CARGO_PKG_VERSION")),
            Report::Machines(list) => {
                let mut table = Table::new(
                    &["name", "class", "system", "tags", "targetHost", "buildHost"]
                        .map(|name| (name, Some(Computed))),
                );
                for entry in &list.machines {
                    let machine = &entry.machine;
                    table.row([
                        entry.name.clone(),
                        match machine.config.class {
                            Class::Nixos => "nixos",
                            Class::Darwin => "darwin",
                        }
                        .into(),
                        machine.config.system.clone().unwrap_or_default(),
                        machine.config.tags.join(", "),
                        machine.target_host.clone(),
                        entry.build_host.clone(),
                    ]);
                }
                table
            }
            Report::Status(status) => status_text(status, style),
            Report::Show(show) => show_text(show),
            Report::Generations(history) => history.table(),
            Report::Diff(diff) => diff_text(diff),
            Report::Plan(plan) => plan_text(plan),
            Report::Apply(deploy) => {
                let mut table = Table::new(&[
                    ("machine", None),
                    ("result", Some(Observed)),
                    ("reboot", Some(Observed)),
                    ("detail", None),
                ]);
                for row in &deploy.machines {
                    table.row([
                        row.name.clone(),
                        row.result.clone(),
                        row.reboot_required
                            .map(|v| v.to_string())
                            .unwrap_or_default(),
                        row.error
                            .as_ref()
                            .map(ToString::to_string)
                            .unwrap_or_default(),
                    ]);
                }
                table
            }
        }
        .render(style)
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
        Ok(Report::Version) => {
            let mut version = serde_json::json!({ "version": env!("CARGO_PKG_VERSION") });
            if let Some(worker) = crate::worker::installable() {
                version["worker"] = worker.into();
            }
            text(version)
        }
        Ok(Report::Machines(machines)) => text(machines),
        Ok(Report::Status(status)) => text(status),
        Ok(Report::Generations(history)) => text(history),
        Ok(Report::Show(show)) => text(show),
        Ok(Report::Diff(diff)) => text(diff),
        Ok(Report::Plan(plan)) => text(plan),
        Ok(Report::Apply(deploy)) => text(deploy),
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

fn verdict_text(verification: Option<&flops_protocol::Verification>) -> &'static str {
    match verification.map(|check| check.result) {
        Some(flops_protocol::Verdict::Match) => "match",
        Some(flops_protocol::Verdict::Mismatch) => "mismatch",
        _ => "unknown",
    }
}

fn source_cell(style: &Style, machine: &MachineStatus) -> (String, Tone) {
    if let Some(error) = &machine.error {
        if error.code == "protocol-mismatch" {
            let message = error
                .message
                .split_once(": ")
                .map_or(error.message.as_str(), |(_, message)| message);
            return (message.into(), Tone::Red);
        }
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
    let mut table = Table::new(&[
        ("", None),
        ("machine", None),
        ("source", Some(Computed)),
        ("boot", Some(Observed)),
        ("failed", Some(Observed)),
    ]);
    let show_verification = status
        .machines
        .iter()
        .any(|machine| machine.verification.is_some());
    if show_verification {
        table.rows[0].push(("~ verification".into(), Tone::Bold));
    }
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
        if show_verification {
            row.push((
                verdict_text(machine.verification.as_ref()).into(),
                Tone::Plain,
            ));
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

fn show_ports(listeners: &[Listener]) -> String {
    let mut ports = BTreeMap::new();
    for listener in listeners {
        let open = ports
            .entry((listener.protocol, listener.port))
            .or_insert(false);
        *open |= !listener.is_loopback();
    }

    let open = ports.values().filter(|&&open| open).count();
    match (open, ports.len() - open) {
        (0, 0) => "none".into(),
        (open, 0) => format!("{open} open"),
        (0, local) => format!("{local} local"),
        (open, local) => format!("{open} open, {local} local"),
    }
}

fn show_text(show: &ShowResult) -> Table {
    let mut table = Table::new(&[("field", None), ("value", Some(Observed))]);
    let mut current = store_label(&show.current.value);
    if let Some(revision) = &show.revision.value {
        let (commit, suffix) = revision.split_at(revision.find('-').unwrap_or(revision.len()));
        current.push_str(&format!(" rev {}{suffix}", short(commit)));
    }
    table.row(["current".into(), current]);
    if let Some(booted) = show
        .booted
        .known()
        .filter(|path| *path != &show.current.value)
    {
        table.row(["booted".into(), store_label(booted)]);
    }
    if let Some(profile) = show.profile.value {
        table.row(["profile".into(), profile.to_string()]);
    }
    for (index, unit) in show.failed_units.value.iter().enumerate() {
        let key = if index == 0 { "failed" } else { "" };
        table.row([key.into(), unit.clone()]);
    }
    let mut ports = show_ports(&show.listeners.value);
    if let Some(check) = &show.ports
        && check.result != flops_protocol::Verdict::Unknown
    {
        ports.push_str(&format!(", {}", check.summary()));
    }
    table.row(["ports".into(), ports]);
    table
}

fn reason(condition: &Condition) -> &'static str {
    match condition {
        Condition::InputDerivations => "input derivations differ",
        Condition::SourceSwap => "the input sources differ by more than one source",
        Condition::OtherParts => "the name, builder, arguments, or outputs differ",
        Condition::LinkLine => "the environment differs outside the source link line",
    }
}

fn diff_text(diff: &DiffResult) -> Table {
    let observed = diff
        .machines
        .iter()
        .any(|machine| match &machine.difference {
            Difference::Same { from, to } | Difference::Changed { from, to, .. } => {
                from.evidence == Observed || to.evidence == Observed
            }
            Difference::Added | Difference::Removed => false,
        });
    let system = if observed { Observed } else { Computed };
    let mut table = Table::new(&[
        ("machine", Some(system)),
        ("kind", Some(Computed)),
        ("change", Some(Computed)),
        ("item", Some(Computed)),
    ]);
    for machine in &diff.machines {
        let mut row = |kind: &str, change: &str, item: &str| {
            table.row([
                machine.name.clone(),
                kind.into(),
                change.into(),
                item.into(),
            ]);
        };
        match &machine.difference {
            Difference::Added => row("machine", "added", ""),
            Difference::Removed => row("machine", "removed", ""),
            Difference::Same { .. } => row("system", "same", ""),
            Difference::Changed { reasons, model, .. } => {
                row(
                    "system",
                    "changed",
                    &reasons
                        .value
                        .iter()
                        .map(reason)
                        .collect::<Vec<_>>()
                        .join(", "),
                );
                let model = &model.value;
                if let Some(Both { from, to }) = &model.state_version {
                    let side =
                        |value: &Option<String>| value.as_deref().unwrap_or("none").to_owned();
                    row(
                        "state version",
                        "changed",
                        &format!("{} to {}", side(from), side(to)),
                    );
                }
                let firewall = &model.firewall;
                if firewall.enable.from != firewall.enable.to {
                    row(
                        "firewall",
                        if firewall.enable.to {
                            "enabled"
                        } else {
                            "disabled"
                        },
                        "",
                    );
                }
                for (kind, change, items) in [
                    ("unit", "changed", &model.units.changed),
                    ("unit", "added", &model.units.added),
                    ("unit", "removed", &model.units.removed),
                    ("firewall", "opens", &firewall.opens),
                    ("firewall", "closes", &firewall.closes),
                    ("firewall", "unmodeled", &firewall.unmodeled),
                    ("vhost", "added", &model.vhosts.added),
                    ("vhost", "removed", &model.vhosts.removed),
                    ("state directory", "added", &model.state_dirs.added),
                    ("state directory", "removed", &model.state_dirs.removed),
                ] {
                    for item in items {
                        row(kind, change, item);
                    }
                }
            }
        }
    }
    table
}

fn plan_text(plan: &PlanResult) -> Table {
    let mut table = Table::new(&[
        ("machine", None),
        ("would", Some(Observed)),
        ("unit", Some(Observed)),
        ("preparation", None),
    ]);
    for (name, machine) in &plan.machines {
        table.row([
            name.clone(),
            String::new(),
            String::new(),
            machine.preparation.text(),
        ]);
        let prediction = &machine.predict.value;
        for (action, units) in [
            ("stop", &prediction.stop),
            ("restart", &prediction.restart),
            ("reload", &prediction.reload),
            ("start", &prediction.start),
        ] {
            for unit in units {
                table.row([name.clone(), action.into(), unit.clone(), String::new()]);
            }
        }
    }
    table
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
            model: None,
            verification: None,
            worker: None,
            nixos: Some(Nixos {
                booted: current.clone(),
                boot_parts: Some(boot.iter().map(|p| p.to_string()).collect()),
            }),
            failed_units: failed.iter().map(|u| u.to_string()).collect(),
            listeners: vec![],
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
            config: crate::inventory::Configuration {
                attr_path: vec![],
                system: None,
                tags: vec![],
                class,
            },
            target_host: "root@web1".into(),
            build_host: None,
        }
    }

    fn machine(name: &str, observation: &Observation, position: Position) -> MachineStatus {
        let class = match observation.nixos {
            Some(_) => Class::Nixos,
            None => Class::Darwin,
        };
        MachineStatus::new(name, &declared(class), Ok(observation), |_| position)
    }

    fn inventory() -> StatusResult {
        let (old, side) = ("3f9a1c2".repeat(6), "c41d9e0".repeat(6));
        let unknown = Place::Unknown {
            reason: "no-revision".into(),
        };
        let darwin = Observation {
            model: None,
            verification: None,
            worker: None,
            current: link(&path('d', "darwin-system-26.11.abc"), Some(&old)),
            profile: None,
            generations: vec![],
            nixos: None,
            failed_units: vec![],
            listeners: vec![],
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
                    |_| unreachable!(),
                ),
            ],
            version: 1,
            observed_at: NOW,
            reference: Some("origin/main".into()),
        }
    }

    #[test]
    fn status_draws_a_boxed_table_with_one_row_per_machine() {
        let style = Style {
            color: false,
            now: NOW,
        };
        let text = Report::Status(inventory()).text(&style);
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
        let text = Report::Status(inventory()).text(&style);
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
