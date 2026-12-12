mod apply;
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
mod verify;

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;

use cli::{Command, Target};
use compare::{Model, Verdict};
use eval::{Flake, Iets, Source};
use inventory::{Class, Configuration, Inventory, Machine};
use machine::{Observation, Query};
use output::{
    DiffResult, Difference, Error, Evidence, MachineDiff, MachinePlan, MachineStatus, PlanResult,
    PlanTarget, Report, Revision, ShowResult, StatusResult, SystemRef, computed, observed,
};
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
    let iets = Iets::new(args.impure, args.verbose, args.eval_batch);
    let result = match &args.command {
        Command::Help => Ok(Report::Help),
        Command::Version => Ok(Report::Version),
        Command::Machines => Flake::open(&args.flake).and_then(|flake| {
            let inventory = iets.targets(&flake)?;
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
                let inventory = iets.targets(&flake)?;
                let host = target.one(&inventory)?;
                let observation = machine::observe(
                    &host,
                    &inventory.machines[&host],
                    if matches!(args.command, Command::Show { .. }) {
                        Query::Model
                    } else {
                        Query::State
                    },
                    iets.verbose,
                )?;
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
        Command::Deploy {
            target,
            action,
            timeout,
        } => Flake::open(&args.flake)
            .and_then(|flake| apply::run(&flake, &iets, target, action, timeout.get())),
        Command::Plan { target, to } => {
            Flake::open(&args.flake).and_then(|flake| plan(&flake, &iets, target, to))
        }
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

fn path(machine: &Configuration, rest: &[&str]) -> Vec<String> {
    let rest = rest.iter().map(|s| s.to_string());
    machine.attr_path.iter().cloned().chain(rest).collect()
}

enum ModelSource {
    Flake(String),
    File(Arc<Model>),
}

struct System {
    installable: String,
    model: ModelSource,
    revision: Revision,
    out: String,
    generation: Option<u32>,
    evidence: Evidence,
}

enum Side {
    Tree(Source, Inventory<Configuration>),
    Store(Stored),
    OnMachine(Ref),
}

impl Side {
    fn new(flake: &Flake, iets: &Iets, reference: &Ref) -> Result<Side, Error> {
        match reference {
            Ref::Rev(_) | Ref::PullRequest(_) => {
                let source = flake.resolve(reference)?;
                let inventory = iets.inventory(&source)?;
                Ok(Side::Tree(source, inventory))
            }
            Ref::StorePath(path) => Ok(Side::Store(Stored::resolve(
                flake,
                iets,
                reference,
                resolve::in_store(path)?,
                None,
            )?)),
            other => Ok(Side::OnMachine(other.clone())),
        }
    }

    fn system(
        &self,
        flake: &Flake,
        iets: &Iets,
        host: &str,
        local: &Machine,
        observation: Option<&Observation>,
        query: Query,
    ) -> Result<System, Error> {
        match self {
            Side::Tree(source, inventory) => {
                let machine = inventory.machines.get(host).ok_or_else(|| {
                    let reference = &source.reference;
                    Error::usage(format!(
                        "the inventory at {reference} declares no machine '{host}'"
                    ))
                })?;
                System::evaluate(iets, source, machine)
            }
            Side::Store(stored) => stored.system(iets, host, local),
            Side::OnMachine(reference) => {
                let observation = observation.expect("a machine reference needs an observation");
                let observed = resolve::on_machine(host, observation, reference)?;
                let resolve = |observed| {
                    Stored::resolve(flake, iets, reference, observed, Some(local))?
                        .system(iets, host, local)
                };
                if let Query::Diff = query
                    && observed.link.out == observation.current.out
                    && let Some(built) = &observation.model
                {
                    let installable = match &built.drv {
                        Some(drv) if std::path::Path::new(drv).is_file() => drv.clone(),
                        _ => resolve(observed.clone())?.installable,
                    };
                    return Ok(System::built(
                        reference,
                        observed,
                        installable,
                        built.model.clone(),
                    ));
                }
                resolve(observed)
            }
        }
    }
}

struct Stored {
    source: Source,
    inventory: Option<Inventory<Configuration>>,
    observed: resolve::Observed,
}

impl Stored {
    fn resolve(
        flake: &Flake,
        iets: &Iets,
        reference: &Ref,
        observed: resolve::Observed,
        remote: Option<&Machine>,
    ) -> Result<Self, Error> {
        let source = match resolve::origin(reference, &observed.link, |rev| flake.has_commit(rev))?
        {
            resolve::Origin::Commit(rev) => flake.at_commit(reference, rev)?,
            resolve::Origin::Link(path) => {
                if let Some(machine) = remote {
                    machine::fetch(machine, path, iets.verbose)?;
                }
                Source::tree(reference.clone(), path)
            }
        };
        let inventory = iets.historical_inventory(&source)?;
        Ok(Self {
            source,
            inventory,
            observed,
        })
    }

    fn system(&self, iets: &Iets, host: &str, local: &Machine) -> Result<System, Error> {
        let machine = self
            .inventory
            .as_ref()
            .and_then(|inventory| inventory.machines.get(host))
            .unwrap_or(&local.config);
        let system = System::evaluate(iets, &self.source, machine)?;
        resolve::accept(&self.source.reference, &self.observed.link, &system.out)?;
        Ok(System {
            generation: self.observed.generation,
            evidence: self.observed.evidence,
            ..system
        })
    }
}

impl System {
    fn built(
        reference: &Ref,
        observed: resolve::Observed,
        installable: String,
        model: Arc<Model>,
    ) -> System {
        let rev = observed.link.revision;
        System {
            installable,
            model: ModelSource::File(model),
            revision: Revision {
                reference: reference.to_string(),
                dirty: rev.as_ref().is_some_and(|r| r.ends_with("-dirty")),
                rev: rev.map(|r| r.trim_end_matches("-dirty").into()),
            },
            out: observed.link.out,
            generation: observed.generation,
            evidence: observed.evidence,
        }
    }

    fn evaluate(iets: &Iets, source: &Source, machine: &Configuration) -> Result<System, Error> {
        let toplevel =
            source.installable(&path(machine, &["config", "system", "build", "toplevel"]));
        let out = iets.eval(&format!("{toplevel}.outPath"))?;
        let model = source.installable(&path(machine, &["config", "flops", "model"]));
        Ok(System {
            installable: toplevel,
            model: ModelSource::Flake(model),
            revision: Revision::from(source),
            out,
            generation: None,
            evidence: Evidence::Computed,
        })
    }

    fn model(&self, iets: &Iets) -> Result<Arc<Model>, Error> {
        match &self.model {
            ModelSource::Flake(model) => iets.eval(model).map(Arc::new),
            ModelSource::File(model) => Ok(model.clone()),
        }
    }

    fn reference(self, drv: String) -> SystemRef {
        SystemRef {
            revision: self.revision,
            drv,
            out: self.out,
            generation: self.generation,
            evidence: self.evidence,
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
    let start = Side::new(flake, iets, from)?;
    let end = if from == to {
        &start
    } else {
        &Side::new(flake, iets, to)?
    };
    let mut machines = Vec::new();
    if let (Side::Tree(a, old), Side::Tree(b, new)) = (&start, end) {
        let names = target.resolve(&[old, new])?;
        let (left, right): (Vec<_>, Vec<_>) = names
            .iter()
            .filter_map(|name| old.machines.get(name).zip(new.machines.get(name)))
            .map(|(a, b)| (a.attr_path.as_slice(), b.attr_path.as_slice()))
            .unzip();
        iets.batch(a, &left);
        iets.batch(b, &right);
        for name in names {
            let difference = match (old.machines.get(&name), new.machines.get(&name)) {
                (None, _) => Difference::Added,
                (_, None) => Difference::Removed,
                (Some(left), Some(right)) => compare_systems(
                    iets,
                    System::evaluate(iets, a, left)?,
                    System::evaluate(iets, b, right)?,
                )?,
            };
            machines.push(MachineDiff { name, difference });
        }
    } else {
        let inventory = iets.targets(flake)?;
        for name in target.resolve(&[&inventory])? {
            let machine = &inventory.machines[&name];
            let observation = (matches!(start, Side::OnMachine(_))
                || matches!(end, Side::OnMachine(_)))
            .then(|| machine::observe(&name, machine, Query::Diff, iets.verbose))
            .transpose()?;
            let to = end.system(
                flake,
                iets,
                &name,
                machine,
                observation.as_ref(),
                Query::Diff,
            )?;
            let from = start.system(
                flake,
                iets,
                &name,
                machine,
                observation.as_ref(),
                Query::Diff,
            )?;
            let difference = compare_systems(iets, from, to)?;
            machines.push(MachineDiff { name, difference });
        }
    }
    Ok(Report::Diff(DiffResult { machines }))
}

fn compare_systems(iets: &Iets, from: System, to: System) -> Result<Difference, Error> {
    let drv = iets.diff(&from.installable, &to.installable)?;
    Ok(match compare::verdict(&drv) {
        Verdict::Different(reasons) => Difference::Changed {
            reasons: computed(reasons),
            model: Box::new(computed(compare::model(
                from.model(iets)?.as_ref(),
                to.model(iets)?.as_ref(),
            ))),
            from: from.reference(drv.a),
            to: to.reference(drv.b),
        },
        _ => Difference::Same {
            from: from.reference(drv.a),
            to: to.reference(drv.b),
        },
    })
}

fn status(flake: &Flake, iets: &Iets, target: &Target) -> Result<Report, Error> {
    let inventory = iets.targets(flake)?;
    let names = target.resolve(&[&inventory])?;
    let checkout = flake.checkout();
    let reference = position::reference(checkout);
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
                let read =
                    scope.spawn(move || machine::observe(name, machine, Query::State, verbose));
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

fn plan(flake: &Flake, iets: &Iets, target: &Target, to: &Ref) -> Result<Report, Error> {
    let inventory = iets.targets(flake)?;
    let names = target.resolve(&[&inventory])?;
    if let Some(name) = names
        .iter()
        .find(|name| inventory.machines[*name].config.class == Class::Darwin)
    {
        return Err(Error::flops(
            "unsupported-platform",
            format!("{name} is a darwin machine, and flops plans NixOS machines only"),
        ));
    }
    let side = Side::new(flake, iets, to)?;
    let revision = match &side {
        Side::Tree(source, _) => source.rev.clone(),
        Side::Store(_) | Side::OnMachine(_) => None,
    };
    let mut targets = Vec::new();
    for name in names {
        let machine = &inventory.machines[&name];
        let observation = machine::observe(&name, machine, Query::Model, iets.verbose)?;
        let out = side
            .system(
                flake,
                iets,
                &name,
                machine,
                Some(&observation),
                Query::Model,
            )?
            .out;
        targets.push((name, machine, out, observation.current.out));
    }
    let mut machines = std::collections::BTreeMap::new();
    for (name, machine, out, current) in targets {
        let reading = plan::read(&name, machine, &out, &current, iets.verbose)?;
        machines.insert(
            name,
            MachinePlan {
                bound: reading.bindings,
                predict: observed(reading.predict),
            },
        );
    }
    Ok(Report::Plan(PlanResult {
        to: PlanTarget {
            reference: to.to_string(),
            rev: revision,
        },
        machines,
    }))
}
