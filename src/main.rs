mod cli;
mod compare;
mod eval;
mod fleet;
mod output;
mod reference;

use std::io::Write;
use std::process::ExitCode;

use cli::Command;
use compare::{Model, Verdict};
use eval::{Flake, Iets, Source};
use fleet::{Fleet, Machine};
use output::{DiffResult, Error, Evidence, ImpactResult, Report, Revision, SystemRef, computed};
use reference::{Ref, Selector};

fn main() -> ExitCode {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(rejected) => {
            let error = rejected.error;
            if rejected.json {
                let text = output::json(&rejected.command, Err(&error));
                let _ = std::io::stdout().write_all(text.as_bytes());
            } else {
                eprint!("flops: {error}\n\n{}", cli::USAGE);
            }
            return ExitCode::from(error.exit_code());
        }
    };
    let iets = Iets {
        verbose: args.verbose,
    };
    let result = match &args.command {
        Command::Help => {
            print!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Command::Version => {
            println!("flops {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Command::Diff { host, from, to } => {
            Flake::open(&args.flake).and_then(|flake| diff(&flake, &iets, host, from, to))
        }
        Command::Impact {
            selectors,
            from,
            to,
        } => Flake::open(&args.flake).and_then(|flake| impact(&flake, &iets, selectors, from, to)),
    };
    let (text, code) = match (&result, args.json) {
        (Ok(report), true) => (
            output::json(args.command.name(), Ok(report)),
            report.exit_code(),
        ),
        (Ok(report), false) => (report.text(), report.exit_code()),
        (Err(error), true) => (
            output::json(args.command.name(), Err(error)),
            error.exit_code(),
        ),
        (Err(error), false) => {
            eprintln!("flops: {error}");
            return ExitCode::from(error.exit_code());
        }
    };
    let _ = std::io::stdout().write_all(text.as_bytes());
    ExitCode::from(code)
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

fn fleet(iets: &Iets, source: &Source) -> Result<Fleet, Error> {
    iets.eval(&source.installable(&["flops".into(), "data".into()]))
}

fn diff(flake: &Flake, iets: &Iets, host: &str, from: &Ref, to: &Ref) -> Result<Report, Error> {
    let (from, to) = (flake.resolve(from)?, flake.resolve(to)?);
    let machine = |source: &Source| -> Result<Machine, Error> {
        let mut fleet = fleet(iets, source)?;
        fleet.machines.remove(host).ok_or_else(|| {
            let reference = &source.reference;
            Error::usage(format!(
                "the fleet at {reference} declares no machine '{host}'"
            ))
        })
    };
    let (a, b) = (machine(&from)?, machine(&to)?);
    let drv = iets.diff(&toplevel(&from, &a), &toplevel(&to, &b))?;
    let system = |source: &Source, machine: &Machine, drv: &str| -> Result<SystemRef, Error> {
        let out = path(
            machine,
            &["config", "system", "build", "toplevel", "outPath"],
        );
        Ok(SystemRef {
            revision: Revision::from(source),
            drv: Some(drv.to_string()),
            out: iets.eval(&source.installable(&out))?,
            generation: None,
            evidence: Evidence::Computed,
        })
    };
    let result = DiffResult::new(
        system(&from, &a, &drv.a)?,
        system(&to, &b, &drv.b)?,
        compare::verdict(&drv),
        compare::model(&model(iets, &from, &a)?, &model(iets, &to, &b)?),
    );
    Ok(Report::Diff(Box::new(result)))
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
