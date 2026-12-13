use std::io::{BufRead, BufReader, PipeReader, Write};
use std::process::{Child, Command, Stdio};

use flops_protocol::{Event, Failure, Mode, PROTOCOL, Readings, Request, ResultKind};
use serde::Serialize;

use crate::cli::{Action, Target};
use crate::eval::{Flake, Iets, Source};
use crate::inventory::{Class, Inventory, Machine};
use crate::machine::{self, Query};
use crate::output::{Error, Report};
use crate::plan;
use crate::reference::Ref;
use crate::verify::{self, Verdict, Verification};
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
        } => Destination::OnMachine(to.clone()),
        Action::Revision { to, test } => {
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
    let names = selection.resolve(&[&current])?;
    let machines = std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for name in names {
            let machine = &current.machines[&name];
            let check = requested.check(&name, machine);
            if !matches!(selection, Target::All) {
                check.clone()?;
            }
            let worker = iets.worker();
            jobs.push(scope.spawn(move || {
                let mut row = Outcome {
                    name,
                    result: "failed".into(),
                    ..Default::default()
                };
                row.error = check
                    .and_then(|()| deploy(&mut row, machine, flake, &worker, requested, timeout))
                    .err();
                row
            }));
        }
        Ok::<_, Error>(
            jobs.into_iter()
                .map(|job| job.join().expect("a deployment does not panic"))
                .collect(),
        )
    })?;
    Ok(Report::Apply(Deployment { machines }))
}

const SESSION: &str = "/run/current-system/flops/worker session";
const CONFIRM: &str = "/run/flops/worker confirm";

fn refusal(error: Failure) -> Error {
    let code = match error {
        Failure::Locked => "locked",
        Failure::BindingChanged | Failure::InvalidConfirmation => "binding-changed",
        Failure::ProtocolMismatch => "protocol-mismatch",
        _ => "tool-failed",
    };
    Error::flops(code, error.to_string())
}

fn failed(message: impl ToString) -> Error {
    Error::flops("tool-failed", message.to_string())
}

struct Connection {
    child: Child,
    output: BufReader<PipeReader>,
    host_key: Option<String>,
}

impl Connection {
    fn open(machine: &Machine, command: &str, verbose: bool) -> Result<Self, Error> {
        let (reader, writer) = std::io::pipe().map_err(failed)?;
        let mut ssh = Command::new("ssh");
        ssh.args(["-v", "-o", "ControlPath=none"])
            .args(machine::SSH_OPTIONS)
            .args(["--", &machine.target_host, command]);
        if verbose {
            eprintln!("+ {ssh:?}");
        }
        let child = ssh
            .stdin(Stdio::piped())
            .stdout(writer.try_clone().map_err(failed)?)
            .stderr(writer)
            .spawn()
            .map_err(failed)?;
        Ok(Self {
            child,
            output: BufReader::new(reader),
            host_key: None,
        })
    }

    fn send(&mut self, request: Request) -> Result<(), Error> {
        let message = serde_json::to_string(&request).map_err(failed)?;
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").map_err(failed)
    }

    fn hello(&mut self) -> Result<(), Error> {
        match self.event() {
            Ok(Event::Hello { protocol: PROTOCOL }) => Ok(()),
            Err(error) if error.code == "unreachable" => Err(error),
            _ => Err(refusal(Failure::ProtocolMismatch)),
        }
    }

    fn next(&mut self) -> Result<String, Error> {
        let mut line = String::new();
        loop {
            line.clear();
            if self.output.read_line(&mut line).map_err(failed)? == 0 {
                let status = self.child.wait().map_err(failed)?;
                return Err(if status.code() == Some(255) {
                    Error::unreachable("SSH disconnected during deployment")
                } else {
                    failed(format!("deployment session ended early ({status})"))
                });
            }
            if !line.starts_with("debug1: ") {
                return Ok(line);
            }
            if let Some(key) = plan::host_key(&line) {
                self.host_key = Some(key);
            }
        }
    }

    fn event(&mut self) -> Result<Event, Error> {
        let mut messages = String::new();
        loop {
            let line = self.next().map_err(|mut e| {
                if !messages.is_empty() {
                    e.message.push_str(&format!(": {}", messages.trim_end()));
                }
                e
            })?;
            if line.starts_with('{') {
                return serde_json::from_str(&line).map_err(failed);
            }
            messages.push_str(&line);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.child.stdin.take();
        let _ = std::io::copy(&mut self.output, &mut std::io::sink());
        let _ = self.child.wait();
    }
}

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

fn deploy(
    row: &mut Outcome,
    machine: &Machine,
    flake: &Flake,
    iets: &Iets,
    requested: &Destination,
    timeout: u32,
) -> Result<(), Error> {
    let verbose = iets.verbose;
    let name = &row.name;
    let mut worker = Connection::open(machine, SESSION, verbose)?;
    worker.hello()?;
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
    let state = machine::observe(name, machine, Query::Model, verbose)?;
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
                (Ref::Generation(previous.number), false)
            };
            let observed = resolve::on_machine(name, &state, &reference)?;
            let stored = Stored::resolve(flake, iets, &reference, observed, Some(machine))?;
            stored.deployment(iets, name, machine, test)?
        }
    };
    let reading = plan::read(name, machine, &system.out, &state.current.out, verbose)?;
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
    worker.send(Request::Go)?;
    let mut result = worker.event()?;
    let mut verification = Ok(());
    if let Event::Waiting {
        token,
        before,
        after,
    } = result
    {
        verification =
            confirm(&target, &reading, &token, &before, &after, verbose).and_then(|check| {
                let passed = check.result == Verdict::Match;
                row.verification = Some(check);
                if passed {
                    Ok(())
                } else {
                    Err(Error::flops(
                        "deployment-failed",
                        "trial verification failed",
                    ))
                }
            });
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
    reading: &plan::Reading,
    token: &str,
    before: &Readings,
    after: &Readings,
    verbose: bool,
) -> Result<Verification, Error> {
    let bound = &reading.bindings;
    let mut ssh = Connection::open(target, CONFIRM, verbose)?;
    ssh.hello()?;
    let Event::Challenge {
        token: remote,
        observation,
    } = ssh.event()?
    else {
        return Err(refusal(Failure::InvalidConfirmation));
    };
    if ssh.host_key.as_ref() != Some(&bound.host_key) || remote != token {
        return Err(Error::flops(
            "binding-changed",
            "trial host key or token changed",
        ));
    }
    let observed = machine::trial(observation).map_err(failed)?;
    let check = verify::check(&observed, &bound.target, &reading.predict, before, after);
    if check.result == Verdict::Match {
        ssh.send(Request::Confirm {
            token: token.into(),
        })?;
        match ssh.event() {
            Ok(Event::Accepted) | Err(_) => {}
            Ok(Event::Refused { error }) => return Err(refusal(error)),
            Ok(_) => return Err(failed("unexpected confirmation acknowledgement")),
        }
    }
    Ok(check)
}
