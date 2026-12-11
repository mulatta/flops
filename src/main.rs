mod cli;
mod compare;
mod eval;
mod fleet;
mod help;

fn fleet(iets: &Iets, source: &Source) -> Result<Fleet, Error> {
    iets.eval(&source.installable(&["flops".into(), "data".into()]))
}
mod machine;
mod output;
mod plan;

fn plan(
    flake: &Flake,
    iets: &Iets,
    host: &str,
    to: &Side,
    mode: Mode,
) -> Result<PlanResult, Error> {
    let machine = declared(iets, &flake.resolve(&Ref::WorkTree)?, host)?;
    if machine.class == Class::Darwin {
        return Err(Error::flops(
            "unsupported-platform",
            format!("{host} is a darwin machine, and flops plans NixOS machines only"),
        ));
    }
    let observation = machine::observe(host, &machine, iets.verbose)?;
    let local = Host {
        machine: machine.clone(),
        observation: Some(observation.clone()),
    };
    let target = system(flake, iets, host, to, Some(&local))?;
    let drv: String = iets.eval(&target.source.installable(&path(
        &target.machine,
        &["config", "system", "build", "toplevel", "drvPath"],
    )))?;
    let (same_modulo_source, model) =
        match system(flake, iets, host, &Side::Path(Ref::Current), Some(&local)) {
            Ok(current) => {
                let diff = iets.diff(
                    &toplevel(&current.source, &current.machine),
                    &toplevel(&target.source, &target.machine),
                )?;
                let model = compare::model(
                    &model(iets, &current.source, &current.machine)?,
                    &model(iets, &target.source, &target.machine)?,
                );
                (
                    Obtained::Known(computed(compare::verdict(&diff).same_modulo_source())),
                    Obtained::Known(computed(model)),
                )
            }
            Err(error) if error.code == "unresolved" => {
                eprintln!("flops: {host}: {error}");
                (
                    Obtained::unknown(&error.code),
                    Obtained::unknown(&error.code),
                )
            }
            Err(error) => return Err(error),
        };
    let generation = resolve::on_machine(host, &observation, &Ref::Current)?.generation;
    machine::send(&machine, &target.out, iets.verbose)?;
    let reading = plan::read(
        host,
        &machine,
        &target.out,
        &observation.current.out,
        iets.verbose,
    )?;
    let result = PlanResult {
        flops: 1,
        host: host.to_string(),
        mode,
        from: Current {
            reference: "current",
            out: observation.current.out,
            generation,
            evidence: Evidence::Observed,
        },
        to: SystemRef::from((&target, drv.as_str())),
        bound: reading.bindings,
        same_modulo_source,
        predict: observed(reading.predict),
        model,
    };
    Ok(result)
}

fn save_plan(file: Option<&std::path::Path>, result: &impl serde::Serialize) -> Result<(), Error> {
    if let Some(file) = file {
        let text = serde_json::to_string_pretty(result).expect("a plan serializes") + "\n";
        let mut partial = file.as_os_str().to_owned();
        partial.push(".partial");
        std::fs::write(&partial, text)
            .and_then(|()| std::fs::rename(&partial, file))
            .map_err(|e| {
                Error::flops(
                    "tool-failed",
                    format!("cannot write {}: {e}", file.display()),
                )
            })?;
    }
    Ok(())
}
mod position;
mod reference;
mod resolve;

use std::io::Write;
use std::process::ExitCode;

use cli::{Command, Target};
use compare::{Model, Verdict};
use eval::{Flake, Iets, Source};
use fleet::{Class, Fleet, Machine};
use machine::Observation;
use output::{
    Current, DiffResult, Error, Evidence, ImpactResult, MachineStatus, Obtained, PlanResult,
    Report, Revision, ShowResult, StatusResult, SystemRef, computed, observed,
};
use plan::Mode;
use reference::{Ref, Selector};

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
            let fleet = fleet(&iets, &flake.resolve(&Ref::WorkTree)?)?;
            Ok(Report::Machines(output::Machines {
                machines: fleet
                    .machines
                    .into_iter()
                    .map(|(name, machine)| output::NamedMachine { name, machine })
                    .collect(),
            }))
        }),
        Command::Status { target, to } => {
            Flake::open(&args.flake).and_then(|flake| status(&flake, &iets, target, to.as_ref()))
        }
        Command::Show { target } | Command::Generations { target } => Flake::open(&args.flake)
            .and_then(|flake| {
                let fleet = fleet(&iets, &flake.resolve(&Ref::WorkTree)?)?;
                let host = target.one(&fleet)?;
                let observation = machine::observe(&host, &fleet.machines[&host], iets.verbose)?;
                Ok(match args.command {
                    Command::Generations { .. } => {
                        Report::Generations(output::Generations::new(observation))
                    }
                    _ => Report::Show(ShowResult::new(&observation)),
                })
            }),
        Command::Diff { target, from, to } => Flake::open(&args.flake).and_then(|flake| {
            let fleet = fleet(&iets, &flake.resolve(&Ref::WorkTree)?)?;
            let from = Side::new(&flake, from)?;
            let to = Side::new(&flake, to)?;
            if matches!(target, Target::All) {
                let mut machines = Vec::new();
                for name in target.resolve(&[&fleet])? {
                    let result = diff(&flake, &iets, &name, &from, &to)?;
                    machines.push(output::NamedDiff { name, result });
                }
                Ok(Report::FleetDiff(output::FleetDiff { machines }))
            } else {
                Ok(Report::Diff(Box::new(diff(
                    &flake,
                    &iets,
                    &target.one(&fleet)?,
                    &from,
                    &to,
                )?)))
            }
        }),
        Command::Impact {
            selectors,
            from,
            to,
        } => Flake::open(&args.flake).and_then(|flake| impact(&flake, &iets, selectors, from, to)),
        Command::Plan {
            target,
            to,
            mode,
            output,
        } => Flake::open(&args.flake).and_then(|flake| {
            let fleet = fleet(&iets, &flake.resolve(&Ref::WorkTree)?)?;
            let side = Side::new(&flake, to)?;
            if matches!(target, Target::All) {
                let mut machines = std::collections::BTreeMap::new();
                for name in target.resolve(&[&fleet])? {
                    let result = plan(&flake, &iets, &name, &side, *mode)?;
                    machines.insert(name, output::MachinePlan::from(result));
                }
                let result = output::FleetPlan {
                    flops: 1,
                    mode: *mode,
                    to: output::PlanTarget {
                        reference: to.to_string(),
                        rev: match side {
                            Side::Tree(source) => source.rev,
                            Side::Path(_) => None,
                        },
                    },
                    machines,
                };
                save_plan(output.as_deref(), &result)?;
                Ok(Report::FleetPlan(result))
            } else {
                let result = plan(&flake, &iets, &target.one(&fleet)?, &side, *mode)?;
                save_plan(output.as_deref(), &result)?;
                Ok(Report::Plan(Box::new(result)))
            }
        }),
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

fn declared(iets: &Iets, source: &Source, host: &str) -> Result<Machine, Error> {
    let mut fleet = fleet(iets, source)?;
    fleet.machines.remove(host).ok_or_else(|| {
        let reference = &source.reference;
        Error::usage(format!(
            "the fleet at {reference} declares no machine '{host}'"
        ))
    })
}

struct Host {
    machine: Machine,
    observation: Option<Observation>,
}

fn read(flake: &Flake, iets: &Iets, host: &str, observe: bool) -> Result<Host, Error> {
    let machine = declared(iets, &flake.resolve(&Ref::WorkTree)?, host)?;
    let observation = match observe {
        true => Some(machine::observe(host, &machine, iets.verbose)?),
        false => None,
    };
    Ok(Host {
        machine,
        observation,
    })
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
    local: Option<&Host>,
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
    host: &str,
    from: &Side,
    to: &Side,
) -> Result<DiffResult, Error> {
    let local = match (from, to) {
        (Side::Tree(_), Side::Tree(_)) => None,
        _ => Some(read(
            flake,
            iets,
            host,
            from.on_machine() || to.on_machine(),
        )?),
    };
    let from = system(flake, iets, host, from, local.as_ref())?;
    let to = system(flake, iets, host, to, local.as_ref())?;
    let drv = iets.diff(
        &toplevel(&from.source, &from.machine),
        &toplevel(&to.source, &to.machine),
    )?;
    let result = DiffResult::new(
        SystemRef::from((&from, drv.a.as_str())),
        SystemRef::from((&to, drv.b.as_str())),
        compare::verdict(&drv),
        compare::model(
            &model(iets, &from.source, &from.machine)?,
            &model(iets, &to.source, &to.machine)?,
        ),
    );
    Ok(result)
}

fn status(flake: &Flake, iets: &Iets, target: &Target, to: Option<&Ref>) -> Result<Report, Error> {
    let fleet = fleet(iets, &flake.resolve(&Ref::WorkTree)?)?;
    let names = target.resolve(&[&fleet])?;
    let checkout = flake.checkout();
    let reference = checkout.and_then(position::reference);
    let side = to.map(|to| Side::new(flake, to)).transpose()?;
    let verbose = iets.verbose;
    let observations: Vec<(&String, Result<Observation, Error>)> = std::thread::scope(|scope| {
        let reads: Vec<_> = names
            .iter()
            .map(|name| {
                let machine = &fleet.machines[name];
                (
                    name,
                    scope.spawn(move || machine::observe(name, machine, verbose)),
                )
            })
            .collect();
        reads
            .into_iter()
            .map(|(name, read)| (name, read.join().expect("a read does not panic")))
            .collect()
    });
    if let Some(Side::Tree(source)) = &side
        && observations
            .iter()
            .any(|(_, observation)| observation.is_ok())
        && let Ok(to) = crate::fleet(iets, source)
    {
        let paths: Vec<&[String]> = observations
            .iter()
            .filter(|(_, observation)| observation.is_ok())
            .filter_map(|(name, _)| to.machines.get(*name))
            .map(|machine| machine.attr_path.as_slice())
            .collect();
        iets.batch(source, &paths, false);
    }
    let machines = observations
        .into_iter()
        .map(|(name, observation)| {
            let differs = match (&side, &observation) {
                (Some(side), Ok(observation)) => {
                    let local = Host {
                        machine: fleet.machines[name].clone(),
                        observation: Some(observation.clone()),
                    };
                    Some(
                        match differs(flake, iets, name, side, &local, observation) {
                            Ok(differs) => Obtained::Known(computed(differs)),
                            Err(error) => {
                                eprintln!("flops: {name}: {error}");
                                Obtained::unknown(&error.code)
                            }
                        },
                    )
                }
                (Some(_), Err(error)) => Some(Obtained::unknown(&error.code)),
                (None, _) => None,
            };
            MachineStatus::new(
                name,
                &fleet.machines[name],
                observation.as_ref(),
                differs,
                |observation| {
                    position::position(
                        checkout,
                        reference.as_deref(),
                        observation.current.revision.as_deref(),
                    )
                },
            )
        })
        .collect();
    Ok(Report::Status(StatusResult {
        version: 1,
        observed_at: now(),
        reference,
        to: to.map(Ref::to_string),
        machines,
    }))
}

fn differs(
    flake: &Flake,
    iets: &Iets,
    host: &str,
    to: &Side,
    local: &Host,
    observation: &Observation,
) -> Result<bool, Error> {
    let to = system(flake, iets, host, to, Some(local))?;
    if observation.current.out == to.out {
        return Ok(false);
    }
    let current = system(flake, iets, host, &Side::Path(Ref::Current), Some(local))?;
    let drv = iets.diff(
        &toplevel(&current.source, &current.machine),
        &toplevel(&to.source, &to.machine),
    )?;
    Ok(!compare::verdict(&drv).same_modulo_source())
}

fn impact(
    flake: &Flake,
    iets: &Iets,
    selectors: &[Selector],
    from: &Ref,
    to: &Ref,
) -> Result<Report, Error> {
    let (from, to) = (flake.resolve(from)?, flake.resolve(to)?);
    let (old, new) = (fleet(iets, &from)?, fleet(iets, &to)?);
    let selected = fleet::select(&[&old, &new], selectors)?;
    let (a, b): (Vec<&[String]>, Vec<&[String]>) = selected
        .iter()
        .filter_map(|name| old.machines.get(name).zip(new.machines.get(name)))
        .map(|(a, b)| (a.attr_path.as_slice(), b.attr_path.as_slice()))
        .unzip();
    iets.batch(&from, &a, true);
    iets.batch(&to, &b, true);
    let result = compare::impact(&old, &new, &selected, |_, a, b| {
        let drv = iets.diff(&toplevel(&from, a), &toplevel(&to, b))?;
        match compare::verdict(&drv) {
            Verdict::Different(_) => Ok(Some(compare::units(
                &model(iets, &from, a)?,
                &model(iets, &to, b)?,
            ))),
            _ => Ok(None),
        }
    })?;
    Ok(Report::Impact(ImpactResult {
        from: Revision::from(&from),
        to: Revision::from(&to),
        changed: computed(result.changed.keys().cloned().collect()),
        added: computed(result.added),
        removed: computed(result.removed),
        units: computed(result.changed),
    }))
}
