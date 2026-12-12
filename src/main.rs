mod cli;
mod compare;
mod eval;
mod help;
mod inventory;
mod listener;

mod machine;
mod output;
mod plan;
mod position;
mod reference;
mod resolve;

use std::io::Write;
use std::process::ExitCode;

use cli::{Command, Target};
use compare::{Model, Verdict};
use eval::{Flake, Iets, Source};
use inventory::{Class, Inventory, Machine};
use machine::Observation;
use output::{
    DiffResult, Difference, Error, Evidence, MachineDiff, MachinePlan, MachineStatus, PlanResult,
    PlanTarget, Report, Revision, ShowResult, StatusResult, SystemRef, computed, observed,
};
use plan::Mode;
use reference::Ref;

fn main() -> ExitCode {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(rejected) => {
            let error = rejected.error;
            if rejected.json {
                return print(&output::json(Err(&error)), error.exit_code());
            }
            eprint!("flops: {error}\n\n{}", help::usage());
            return ExitCode::from(error.exit_code());
        }
    };
    let iets = Iets {
        impure: args.impure,
        verbose: args.verbose,
        batch: std::cell::Cell::new(args.eval_batch),
        evaluated: Default::default(),
        drvs: Default::default(),
    };
    let result = match &args.command {
        Command::Help => Ok(Report::Help),
        Command::Version => Ok(Report::Version),
        Command::Machines => Flake::open(&args.flake).and_then(|flake| {
            let inventory = inventory(&iets, &flake.resolve(&Ref::WorkTree)?)?;
            Ok(Report::Machines(output::Machines {
                machines: inventory
                    .machines
                    .into_iter()
                    .map(|(name, machine)| output::NamedMachine { name, machine })
                    .collect(),
            }))
        }),
        Command::Status { target } => {
            Flake::open(&args.flake).and_then(|flake| status(&flake, &iets, target))
        }
        Command::Show { target } | Command::Generations { target } => Flake::open(&args.flake)
            .and_then(|flake| {
                let inventory = inventory(&iets, &flake.resolve(&Ref::WorkTree)?)?;
                let host = target.one(&inventory)?;
                let observation =
                    machine::observe(&host, &inventory.machines[&host], iets.verbose)?;
                Ok(match args.command {
                    Command::Generations { .. } => {
                        Report::Generations(output::Generations::new(observation))
                    }
                    _ => Report::Show(ShowResult::new(&observation)),
                })
            }),
        Command::Diff { target, from, to } => {
            Flake::open(&args.flake).and_then(|flake| diff(&flake, &iets, target, from, to))
        }
        Command::Plan {
            target,
            to,
            mode,
            output,
        } => Flake::open(&args.flake)
            .and_then(|flake| plan(&flake, &iets, target, to, *mode, output.as_deref())),
    };
    let (text, code) = match (&result, args.json) {
        (Ok(report), true) => (output::json(Ok(report)), report.exit_code()),
        (Ok(report), false) => (report.text(&style()), report.exit_code()),
        (Err(error), true) => (output::json(Err(error)), error.exit_code()),
        (Err(error), false) => {
            eprintln!("flops: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    print(&text, code)
}

fn print(text: &str, code: u8) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::from(code),
        Err(e) => {
            let error = Error::flops("tool-failed", format!("cannot write stdout: {e}"));
            eprintln!("flops: {error}");
            ExitCode::from(error.exit_code())
        }
    }
}

fn style() -> output::Style {
    use std::io::IsTerminal;
    output::Style {
        color: output::colored(std::io::stdout().is_terminal(), |name| {
            std::env::var_os(name)
        }),
        now: now(),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn path(machine: &Machine, rest: &[&str]) -> Vec<String> {
    let rest = rest.iter().map(|s| s.to_string());
    machine.attr_path.iter().cloned().chain(rest).collect()
}

fn toplevel(source: &Source, machine: &Machine) -> String {
    source.installable(&path(machine, &["config", "system", "build", "toplevel"]))
}

fn model(iets: &Iets, source: &Source, machine: &Machine) -> Result<Model, Error> {
    iets.eval(&source.installable(&path(machine, &["config", "flops", "model"])))
}

struct System {
    source: Source,
    machine: Machine,
    out: String,
    generation: Option<u32>,
    evidence: Evidence,
}

fn inventory(iets: &Iets, source: &Source) -> Result<Inventory, Error> {
    iets.eval(&source.installable(&["flops".into(), "data".into()]))
}

fn declared(iets: &Iets, source: &Source, host: &str) -> Result<Machine, Error> {
    let mut inventory = inventory(iets, source)?;
    inventory.machines.remove(host).ok_or_else(|| {
        let reference = &source.reference;
        Error::usage(format!(
            "the inventory at {reference} declares no machine '{host}'"
        ))
    })
}

struct Host<'a> {
    machine: &'a Machine,
    observation: Option<&'a Observation>,
}

enum Side {
    Tree(Source),
    Path(Ref),
}

impl Side {
    fn new(flake: &Flake, reference: &Ref) -> Result<Side, Error> {
        match reference {
            Ref::Rev(_) | Ref::WorkTree => Ok(Side::Tree(flake.resolve(reference)?)),
            path => Ok(Side::Path(path.clone())),
        }
    }

    fn on_machine(&self) -> bool {
        matches!(
            self,
            Side::Path(Ref::Current | Ref::Booted | Ref::Generation(_))
        )
    }
}

fn system(
    flake: &Flake,
    iets: &Iets,
    host: &str,
    side: &Side,
    local: Option<&Host<'_>>,
) -> Result<System, Error> {
    let (reference, observed, remote) = match (side, local) {
        (Side::Tree(source), _) => {
            let source = source.clone();
            let machine = declared(iets, &source, host)?;
            let out = iets.eval(&source.installable(&path(
                &machine,
                &["config", "system", "build", "toplevel", "outPath"],
            )))?;
            return Ok(System {
                source,
                machine,
                out,
                generation: None,
                evidence: Evidence::Computed,
            });
        }
        (Side::Path(reference @ Ref::StorePath(path)), _) => {
            (reference, resolve::in_store(path)?, None)
        }
        (
            Side::Path(reference),
            Some(Host {
                machine,
                observation: Some(observation),
            }),
        ) => (
            reference,
            resolve::on_machine(host, observation, reference)?,
            Some(machine),
        ),
        (Side::Path(_), _) => unreachable!("a machine reference is read before it is resolved"),
    };
    let source = match resolve::origin(reference, &observed.link, |rev| flake.has_commit(rev))? {
        resolve::Origin::Commit(rev) => flake.at_commit(reference, rev)?,
        resolve::Origin::Link(path) => {
            if let Some(machine) = remote {
                machine::fetch(machine, path, iets.verbose)?;
            }
            Source::tree(reference.clone(), path)
        }
    };
    let machine = match (declared(iets, &source, host), local) {
        (Ok(machine), _) => machine,
        (Err(_), Some(local)) => local.machine.clone(),
        (Err(error), None) => return Err(error),
    };
    let out: String = iets.eval(&source.installable(&path(
        &machine,
        &["config", "system", "build", "toplevel", "outPath"],
    )))?;
    resolve::accept(reference, &observed.link, &out)?;
    Ok(System {
        source,
        machine,
        out,
        generation: observed.generation,
        evidence: observed.evidence,
    })
}

impl From<(&System, &str)> for SystemRef {
    fn from((system, drv): (&System, &str)) -> Self {
        SystemRef {
            revision: Revision::from(&system.source),
            drv: drv.to_string(),
            out: system.out.clone(),
            generation: system.generation,
            evidence: system.evidence,
        }
    }
}

fn diff(
    flake: &Flake,
    iets: &Iets,
    target: &Target,
    from: &Ref,
    to: &Ref,
) -> Result<Report, Error> {
    let from = Side::new(flake, from)?;
    let to = Side::new(flake, to)?;
    let mut machines = Vec::new();
    if let (Side::Tree(a), Side::Tree(b)) = (&from, &to) {
        let (old, new) = (inventory(iets, a)?, inventory(iets, b)?);
        let names = target.resolve(&[&old, &new])?;
        let (left, right): (Vec<_>, Vec<_>) = names
            .iter()
            .filter_map(|name| old.machines.get(name).zip(new.machines.get(name)))
            .map(|(a, b)| (a.attr_path.as_slice(), b.attr_path.as_slice()))
            .unzip();
        iets.batch(a, &left);
        iets.batch(b, &right);
        for name in names {
            let difference = match (
                old.machines.contains_key(&name),
                new.machines.contains_key(&name),
            ) {
                (false, true) => Difference::Added,
                (true, false) => Difference::Removed,
                _ => compare_systems(
                    iets,
                    system(flake, iets, &name, &from, None)?,
                    system(flake, iets, &name, &to, None)?,
                )?,
            };
            machines.push(MachineDiff { name, difference });
        }
    } else {
        let inventory = inventory(iets, &flake.resolve(&Ref::WorkTree)?)?;
        for name in target.resolve(&[&inventory])? {
            let machine = &inventory.machines[&name];
            let observation = (from.on_machine() || to.on_machine())
                .then(|| machine::observe(&name, machine, iets.verbose))
                .transpose()?;
            let local = Host {
                machine,
                observation: observation.as_ref(),
            };
            let to = system(flake, iets, &name, &to, Some(&local))?;
            let from = system(flake, iets, &name, &from, Some(&local))?;
            let difference = compare_systems(iets, from, to)?;
            machines.push(MachineDiff { name, difference });
        }
    }
    Ok(Report::Diff(DiffResult { machines }))
}

fn compare_systems(iets: &Iets, from: System, to: System) -> Result<Difference, Error> {
    let drv = iets.diff(
        &toplevel(&from.source, &from.machine),
        &toplevel(&to.source, &to.machine),
    )?;
    let (start, end) = (
        SystemRef::from((&from, drv.a.as_str())),
        SystemRef::from((&to, drv.b.as_str())),
    );
    Ok(match compare::verdict(&drv) {
        Verdict::Different(reasons) => Difference::Changed {
            from: start,
            to: end,
            reasons: computed(reasons),
            model: Box::new(computed(compare::model(
                &model(iets, &from.source, &from.machine)?,
                &model(iets, &to.source, &to.machine)?,
            ))),
        },
        _ => Difference::Same {
            from: start,
            to: end,
        },
    })
}

fn status(flake: &Flake, iets: &Iets, target: &Target) -> Result<Report, Error> {
    let inventory = inventory(iets, &flake.resolve(&Ref::WorkTree)?)?;
    let names = target.resolve(&[&inventory])?;
    let checkout = flake.checkout();
    let reference = checkout.and_then(position::reference);
    let position = |observation: &Observation| {
        position::position(
            checkout,
            reference.as_deref(),
            observation.current.revision.as_deref(),
        )
    };
    let verbose = iets.verbose;
    let machines = std::thread::scope(|scope| {
        let reads: Vec<_> = names
            .iter()
            .map(|name| {
                let machine = &inventory.machines[name];
                let read = scope.spawn(move || machine::observe(name, machine, verbose));
                (name, machine, read)
            })
            .collect();
        reads
            .into_iter()
            .map(|(name, machine, read)| {
                let observation = read.join().expect("a read does not panic");
                MachineStatus::new(name, machine, observation.as_ref(), position)
            })
            .collect()
    });
    Ok(Report::Status(StatusResult {
        version: 1,
        observed_at: now(),
        reference,
        machines,
    }))
}

fn plan(
    flake: &Flake,
    iets: &Iets,
    target: &Target,
    to: &Ref,
    mode: Mode,
    file: Option<&std::path::Path>,
) -> Result<Report, Error> {
    let inventory = inventory(iets, &flake.resolve(&Ref::WorkTree)?)?;
    let names = target.resolve(&[&inventory])?;
    if let Some(name) = names
        .iter()
        .find(|name| inventory.machines[*name].class == Class::Darwin)
    {
        return Err(Error::flops(
            "unsupported-platform",
            format!("{name} is a darwin machine, and flops plans NixOS machines only"),
        ));
    }
    let side = Side::new(flake, to)?;
    let revision = match &side {
        Side::Tree(source) => source.rev.clone(),
        Side::Path(_) => None,
    };
    let mut machines = std::collections::BTreeMap::new();
    for name in names {
        let machine = &inventory.machines[&name];
        let observation = machine::observe(&name, machine, iets.verbose)?;
        let local = Host {
            machine,
            observation: Some(&observation),
        };
        let out = system(flake, iets, &name, &side, Some(&local))?.out;
        let reading = plan::read(&name, machine, &out, &observation.current.out, iets.verbose)?;
        machines.insert(
            name,
            MachinePlan {
                bound: reading.bindings,
                predict: observed(reading.predict),
            },
        );
    }
    let result = PlanResult {
        flops: 1,
        mode,
        to: PlanTarget {
            reference: to.to_string(),
            rev: revision,
        },
        machines,
    };
    if let Some(file) = file {
        save_plan(file, &result).map_err(|e| {
            Error::flops(
                "tool-failed",
                format!("cannot write {}: {e}", file.display()),
            )
        })?;
    }
    Ok(Report::Plan(result))
}

fn save_plan(file: &std::path::Path, plan: &PlanResult) -> std::io::Result<()> {
    let mut partial = file.as_os_str().to_owned();
    partial.push(format!(".{}.partial", std::process::id()));
    let mut output = std::fs::File::create_new(&partial)?;
    let text = serde_json::to_string_pretty(plan).expect("a plan serializes") + "\n";
    let result = output
        .write_all(text.as_bytes())
        .and_then(|()| std::fs::rename(&partial, file));
    if result.is_err() {
        let _ = std::fs::remove_file(partial);
    }
    result
}
