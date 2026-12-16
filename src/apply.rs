use flops_protocol::{Event, Failure, Mode, Request, ResultKind, Verdict, Verification};
use serde::Serialize;
use std::sync::mpsc;

use crate::cli::{Action, Target};
use crate::compare::Model;
use crate::eval::{Flake, Iets, Source};
use crate::inventory::{Class, Inventory, Machine};
use crate::machine::{self, Connection, refusal};
use crate::output::{Error, Report};
use crate::plan;
use crate::reference::Ref;
use crate::{Stored, System, resolve};

#[derive(Serialize)]
pub struct Deployment {
    pub machines: Vec<Outcome>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub name: String,
    pub result: String,
    pub deploy: Option<String>,
    pub generation: Option<u32>,
    pub reboot_required: Option<bool>,
    pub error: Option<Error>,
    pub verification: Option<Verification>,
}

impl Deployment {
    pub fn exit_code(&self) -> u8 {
        self.machines
            .iter()
            .filter_map(|m| m.error.as_ref())
            .map(Error::exit_code)
            .max()
            .unwrap_or(0)
    }
}

enum Destination {
    Revision {
        source: Source,
        inventory: Inventory<Machine>,
        test: bool,
    },
    Store(Stored),
    OnMachine(Ref),
    Rollback,
}

impl Destination {
    fn check(&self, name: &str, current: &Machine) -> Result<(), Error> {
        let target = match self {
            Self::Revision {
                source, inventory, ..
            } => inventory.machines.get(name).ok_or_else(|| {
                Error::usage(format!("{} declares no machine '{name}'", source.reference))
            })?,
            _ => current,
        };
        if current.config.class != Class::Nixos || target.config.class != Class::Nixos {
            return Err(Error::flops(
                "unsupported-platform",
                format!("{name}: apply requires NixOS"),
            ));
        }
        Ok(())
    }
}

pub fn run(
    flake: &Flake,
    iets: &Iets,
    selection: &Target,
    action: &Action,
    timeout: u32,
) -> Result<Report, Error> {
    let current = iets.targets(flake)?;
    let requested = &match action {
        Action::Revision {
            to: to @ Ref::StorePath(path),
            test: true,
            ..
        } => Destination::Store(Stored::resolve(
            flake,
            iets,
            to,
            resolve::in_store(path)?,
            None,
        )?),
        Action::Revision {
            to: to @ Ref::Generation(_),
            test: true,
            ..
        } => Destination::OnMachine(to.clone()),
        Action::Revision { to, test, .. } => {
            let source = flake.deployment(to, *test)?;
            let inventory = iets.inventory(&source)?;
            Destination::Revision {
                source,
                inventory,
                test: *test,
            }
        }
        Action::Rollback => Destination::Rollback,
    };
    let allow = match action {
        Action::Revision {
            allow_state_version_change,
            ..
        } => *allow_state_version_change,
        Action::Rollback => true,
    };
    let names = selection.resolve(&[&current])?;
    let machines = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        let mut gates = Vec::new();
        let (prepared, results) = mpsc::channel();
        for name in names {
            let machine = &current.machines[&name];
            let check = requested.check(&name, machine);
            if !matches!(selection, Target::All) {
                check.clone()?;
            }
            let worker = iets.worker();
            let prepared = prepared.clone();
            let (gate, decision) = mpsc::channel();
            gates.push(gate);
            jobs.push(scope.spawn(move || {
                let mut row = Outcome {
                    name,
                    result: "failed".into(),
                    ..Default::default()
                };
                let ready = check.and_then(|()| {
                    prepare(
                        &row.name, machine, flake, &worker, requested, timeout, allow,
                    )
                });
                let _ = prepared.send(ready.is_ok());
                drop(prepared);
                row.error = ready
                    .and_then(|ready| {
                        if decision.recv().is_err() {
                            return Err(Error::flops(
                                "preparation-aborted",
                                "Another machine failed to prepare",
                            ));
                        }
                        deploy(&mut row, ready, worker.verbose)
                    })
                    .err();
                row
            }));
        }
        drop(prepared);
        if (0..gates.len()).all(|_| results.recv() == Ok(true)) {
            for gate in gates {
                let _ = gate.send(());
            }
        } else {
            drop(gates);
        }
        Ok::<_, Error>(
            jobs.into_iter()
                .map(|job| job.join().expect("a deployment does not panic"))
                .collect(),
        )
    })?;
    Ok(Report::Apply(Deployment { machines }))
}

fn failed(message: impl ToString) -> Error {
    Error::flops("tool-failed", message.to_string())
}

const CONFIRM: &str = "/run/flops/worker confirm";

impl Stored {
    fn deployment(
        &self,
        iets: &Iets,
        name: &str,
        machine: &Machine,
        test: bool,
    ) -> Result<(System, Machine, bool), Error> {
        let target = if self.inventory.is_some() {
            iets.inventory::<Machine>(&self.source)?
                .machines
                .remove(name)
                .ok_or_else(|| {
                    Error::usage(format!(
                        "{} declares no machine '{name}'",
                        self.source.reference
                    ))
                })?
        } else {
            machine.clone()
        };
        if target.config.class != Class::Nixos {
            return Err(Error::flops(
                "unsupported-platform",
                format!("{name}: apply requires NixOS"),
            ));
        }
        Ok((self.system(iets, name, machine)?, target, test))
    }
}

struct Prepared {
    worker: Connection,
    machine: Machine,
    target: Machine,
    bindings: flops_protocol::Bindings,
    test: bool,
}

fn prepare(
    name: &str,
    machine: &Machine,
    flake: &Flake,
    iets: &Iets,
    requested: &Destination,
    timeout: u32,
    allow: bool,
) -> Result<Prepared, Error> {
    let verbose = iets.verbose;
    let mut worker = crate::worker::connect(machine, "session", true, verbose)?;
    match worker.event()? {
        Event::Available => {}
        Event::Refused { error } => return Err(refusal(error)),
        Event::End {
            result,
            reason: Some(Failure::Interrupted),
            errors,
            ..
        } => {
            let message = if result == ResultKind::RolledBack {
                format!("{name}: recovered an interrupted trial. To deploy, rerun the command.")
            } else {
                format!("{name}: failed to recover an interrupted trial.")
            };
            return Err(with_recovery_errors(failed(message), result, errors));
        }
        _ => return Err(failed(format!("{name}: target was not ready"))),
    }
    let state = machine::observe(name, machine, verbose)?;
    let (system, target, test) = match requested {
        Destination::Revision {
            source,
            inventory,
            test,
        } => {
            let target = &inventory.machines[name];
            (
                System::evaluate(iets, source, &target.config)?,
                target.clone(),
                *test,
            )
        }
        Destination::Store(stored) => stored.deployment(iets, name, machine, true)?,
        Destination::OnMachine(_) | Destination::Rollback => {
            let (reference, test) = if let Destination::OnMachine(reference) = requested {
                (reference.clone(), true)
            } else {
                let previous = state
                    .generations
                    .iter()
                    .rev()
                    .find(|g| state.profile.is_some_and(|n| g.number < n))
                    .ok_or_else(|| Error::usage(format!("{name} has no previous generation")))?;
                let number = previous.number;
                if !crate::worker::installed(machine, number, verbose)? {
                    return Err(Error::flops(
                        "unmanaged-generation",
                        format!(
                            "{name}: generation {number} has no flops worker, so flops cannot keep its boot record or recover it. Roll back on the machine with `nix-env -p /nix/var/nix/profiles/system --switch-generation {number}` and `/nix/var/nix/profiles/system/bin/switch-to-configuration switch`, or with `nixos-rebuild switch --rollback`."
                        ),
                    ));
                }
                (Ref::Generation(previous.number), false)
            };
            let observed = resolve::on_machine(name, &state, &reference)?;
            let stored = Stored::resolve(flake, iets, &reference, observed, Some(machine))?;
            stored.deployment(iets, name, machine, test)?
        }
    };
    if let Some(running) = &state.model {
        state_version_guard(&running.model, &*system.model(iets)?, allow)?;
    }
    plan::stage(&mut worker, machine, &system, iets)?;
    let reading = plan::read(name, machine, &system, false, &state.current.out, iets)?;
    if worker.host_key.as_ref() != Some(&reading.bindings.host_key) {
        return Err(Error::flops(
            "binding-changed",
            "SSH host key changed during prediction",
        ));
    }
    eprintln!(
        "{name}: {} -> {}
{}",
        state.current.out,
        system.out,
        serde_json::to_string(&reading.predict).unwrap()
    );
    worker.send(Request::Prepare {
        bound: reading.bindings.clone(),
        mode: if test { Mode::Test } else { Mode::Switch },
        generation: system.generation,
        timeout,
        predict: reading.predict.clone(),
    })?;
    match worker.event()? {
        Event::Ready => {}
        Event::Refused { error } => return Err(refusal(error)),
        _ => return Err(failed(format!("{name}: target was not ready"))),
    }
    Ok(Prepared {
        worker,
        machine: machine.clone(),
        target,
        bindings: reading.bindings,
        test,
    })
}

fn state_version_guard(running: &Model, target: &Model, allow: bool) -> Result<(), Error> {
    match (&running.state_version, &target.state_version) {
        (Some(from), Some(to)) if from != to && !allow => Err(Error::usage(format!(
            "system.stateVersion changes from {from} to {to}. Read the nixpkgs release notes for every service on the machine, then pass --allow-state-version-change"
        ))),
        _ => Ok(()),
    }
}

fn deploy(
    row: &mut Outcome,
    Prepared {
        mut worker,
        machine,
        target,
        bindings,
        test,
    }: Prepared,
    verbose: bool,
) -> Result<(), Error> {
    let name = &row.name;
    worker.send(Request::Go)?;
    let mut result = worker.event()?;
    let mut verification = Ok(());
    if let Event::Waiting {
        token,
        verification: check,
    } = result
    {
        if check.result != Verdict::Match {
            return Err(failed(
                "target requested confirmation before trial verification passed",
            ));
        }
        row.verification = Some(check);
        verification = confirm(&target, &bindings, &token, verbose);
        if verification.is_err() {
            row.verification = None;
        }
        result = match worker.event() {
            Err(error) if verification.is_ok() => {
                row.result = "unknown".into();
                return Err(Error::flops(
                    "deployment-unknown",
                    format!(
                        "No result after sending confirmation. Run `flops show {name}` to see what is running. {error}"
                    ),
                ));
            }
            event => event?,
        };
    }
    match result {
        Event::End {
            deploy,
            result,
            generation,
            reboot_required,
            reason,
            verification: verdict,
            errors,
        } => {
            if result == ResultKind::Confirmed
                && row
                    .verification
                    .as_ref()
                    .is_none_or(|check| check.result != Verdict::Match)
            {
                verification?;
                return Err(failed("target confirmed before trial verification"));
            }
            if verification.is_ok() && verdict.is_some() {
                row.verification = verdict;
            }
            row.deploy = Some(deploy);
            row.result = result.as_str().into();
            row.generation = generation;
            row.reboot_required = reboot_required.map(|v| {
                v || row
                    .verification
                    .as_ref()
                    .is_some_and(|check| check.reboot_required)
            });
            if result == ResultKind::Confirmed {
                if verification.is_ok() && !test {
                    crate::worker::settle(&machine, verbose);
                }
                return verification;
            }
            let error = verification.err().unwrap_or_else(|| {
                Error::flops(
                    "deployment-failed",
                    reason
                        .map(|reason| reason.to_string())
                        .unwrap_or_else(|| row.result.clone()),
                )
            });
            Err(with_recovery_errors(error, result, errors))
        }
        Event::Refused { error } => Err(refusal(error)),
        _ => Err(failed("missing deployment result")),
    }
}

fn with_recovery_errors(mut error: Error, result: ResultKind, errors: Vec<Failure>) -> Error {
    if result == ResultKind::Failed {
        error.message.push_str(
            "\nFix the cause on the target and rerun the command. flops retries recovery first.\n\
             Or remove /var/lib/flops/pending on the target before you repair it by hand.\n\
             After the repair, you can remove the GC roots under /var/lib/flops/roots.",
        );
    }
    if !errors.is_empty() {
        error.message.push_str("\nRecovery errors\n");
        for failure in errors {
            error.message.push_str(&format!("{failure}\n"));
        }
    }
    error
}

fn confirm(
    target: &Machine,
    bound: &flops_protocol::Bindings,
    token: &str,
    verbose: bool,
) -> Result<(), Error> {
    let mut ssh = Connection::open(target, CONFIRM, true, verbose)?;
    ssh.hello()?;
    let Event::Challenge { token: remote } = ssh.event()? else {
        return Err(refusal(Failure::InvalidConfirmation));
    };
    if ssh.host_key.as_ref() != Some(&bound.host_key) || remote != token {
        return Err(Error::flops(
            "binding-changed",
            "trial host key or token changed",
        ));
    }
    ssh.send(Request::Confirm {
        token: token.into(),
    })?;
    match ssh.event() {
        Ok(Event::Accepted) | Err(_) => Ok(()),
        Ok(Event::Refused { error }) => Err(refusal(error)),
        Ok(_) => Err(failed("unexpected confirmation acknowledgement")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(running: Option<&str>, target: Option<&str>, allow: bool) -> Result<(), Error> {
        let model = |state_version: Option<&str>| Model {
            state_version: state_version.map(String::from),
            ..Model::default()
        };
        state_version_guard(&model(running), &model(target), allow)
    }

    #[test]
    fn a_changed_state_version_is_a_usage_error_without_the_flag() {
        let error = guard(Some("25.05"), Some("26.05"), false).unwrap_err();
        assert_eq!((error.code.as_str(), error.exit_code()), ("usage", 2));
        assert!(error.message.contains("--allow-state-version-change"));
    }

    #[test]
    fn the_flag_allows_a_changed_state_version() {
        assert!(guard(Some("25.05"), Some("26.05"), true).is_ok());
    }

    #[test]
    fn an_equal_state_version_passes() {
        assert!(guard(Some("25.05"), Some("25.05"), false).is_ok());
    }

    #[test]
    fn a_side_without_a_state_version_passes() {
        assert!(guard(None, Some("26.05"), false).is_ok());
        assert!(guard(Some("25.05"), None, false).is_ok());
    }
}
