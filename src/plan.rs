pub use flops_protocol::{Bindings, Prediction};

use flops_protocol::{Closure, ClosureStatus, Event, Failure, Request};
use serde::Serialize;

use crate::System;
use crate::eval::Iets;

use crate::inventory::Machine;
use crate::machine::{self, Connection, refusal};
use crate::output::Error;

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    pub bindings: Bindings,
    pub predict: Prediction,
    pub preparation: Option<Preparation>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "source", rename_all = "kebab-case")]
pub enum Preparation {
    Present,
    Cache,
    BuildHost { host: String, derivations: usize },
    Target { derivations: usize },
}

impl Preparation {
    pub fn text(&self) -> String {
        match self {
            Self::Present => "already on target".into(),
            Self::Cache => "from cache".into(),
            Self::BuildHost { host, derivations } => {
                format!("build on {host} ({derivations} derivations)")
            }
            Self::Target { derivations } => format!("build on target ({derivations} derivations)"),
        }
    }
}

fn inspect(worker: &mut Connection, closure: Closure) -> Result<ClosureStatus, Error> {
    worker.send(Request::InspectClosure(closure))?;
    match worker.event()? {
        Event::ClosureStatus { status } => Ok(status),
        Event::Refused { error } => Err(refusal(error)),
        _ => Err(Error::flops("tool-failed", "expected a closure status")),
    }
}

fn choose(
    worker: &mut Connection,
    machine: &Machine,
    system: &System,
    iets: &Iets,
    root_on_builder: bool,
) -> Result<(Preparation, Option<String>), Error> {
    let target = system.out.clone();
    let build_host = machine.build_host();
    match inspect(
        worker,
        Closure {
            target: target.clone(),
            derivation: None,
        },
    )? {
        ClosureStatus::Present => return Ok((Preparation::Present, None)),
        ClosureStatus::Substitute => return Ok((Preparation::Cache, None)),
        ClosureStatus::Missing => {}
        ClosureStatus::Build { .. } => {
            return Err(Error::flops(
                "tool-failed",
                "expected the status of an output path",
            ));
        }
    }
    let drv: String = iets.eval(&format!("{}.drvPath", system.installable))?;
    machine::copy_derivation(&machine.target_host, &drv, iets.verbose)?;
    let status = inspect(
        worker,
        Closure {
            target,
            derivation: Some(drv.clone()),
        },
    )?;
    match status {
        ClosureStatus::Present => Ok((Preparation::Present, None)),
        ClosureStatus::Substitute => Ok((Preparation::Cache, Some(drv))),
        ClosureStatus::Build { derivations } if build_host == machine.target_host => {
            Ok((Preparation::Target { derivations }, Some(drv)))
        }
        ClosureStatus::Build { derivations } => {
            machine::build_and_relay(machine, &drv, &system.out, iets.verbose, root_on_builder)?;
            Ok((
                Preparation::BuildHost {
                    host: build_host.into(),
                    derivations,
                },
                None,
            ))
        }
        ClosureStatus::Missing => Err(Error::flops(
            "tool-failed",
            "the target cannot realise the copied derivation",
        )),
    }
}

pub fn stage(
    worker: &mut Connection,
    machine: &Machine,
    system: &System,
    iets: &Iets,
) -> Result<(), Error> {
    for _ in 0..2 {
        let (_, derivation) = choose(worker, machine, system, iets, true)?;
        worker.send(Request::Stage(Closure {
            target: system.out.clone(),
            derivation,
        }))?;
        match worker.event()? {
            Event::Staged => return Ok(()),
            Event::ClosureStatus {
                status: ClosureStatus::Missing,
            } => {}
            Event::Refused { error } => return Err(refusal(error)),
            _ => return Err(Error::flops("tool-failed", "expected a staged closure")),
        }
    }
    Err(Error::flops(
        "tool-failed",
        "the closure disappeared before the target could root it",
    ))
}

pub fn host_key(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .filter_map(|line| {
            (line.strip_prefix("debug1: Server host key: "))
                .or_else(|| line.strip_prefix("debug1: Server host certificate: "))
        })
        .filter_map(|line| line.split_whitespace().find(|w| w.starts_with("SHA256:")))
        .next_back()
        .map(|word| word.trim_end_matches(',').to_string())
}

pub fn read(
    name: &str,
    machine: &Machine,
    system: &System,
    inspect_source: bool,
    current: &str,
    iets: &Iets,
) -> Result<Reading, Error> {
    let out = &system.out;
    let failed = |message: String| Error::flops("tool-failed", format!("{name}: {message}"));
    if !crate::reference::in_store(out) {
        return Err(failed(format!("the target {out} is not a store path")));
    }
    let mut connection = Connection::open(
        machine,
        "/run/current-system/flops/worker plan",
        true,
        iets.verbose,
    )?;
    connection.hello()?;
    connection.send(Request::PlanProbe)?;
    match connection.event()? {
        Event::PlanCurrent { current: observed } if observed == current => {}
        Event::PlanCurrent { .. } => return Err(refusal(Failure::BindingChanged)),
        Event::Refused { error } => return Err(refusal(error)),
        _ => return Err(failed("expected the current system path".into())),
    }
    let (preparation, derivation) = if inspect_source {
        let (source, drv) = choose(&mut connection, machine, system, iets, false)?;
        (Some(source), drv)
    } else {
        (None, None)
    };
    connection.send(Request::Plan {
        closure: Closure {
            target: out.clone(),
            derivation,
        },
        current: current.into(),
    })?;
    let (current, profile, predict) = match connection.event()? {
        Event::Planned {
            current,
            profile,
            prediction,
        } => (current, profile, prediction),
        Event::Refused { error } => return Err(refusal(error)),
        _ => return Err(failed("expected a plan".into())),
    };
    let host_key = connection.host_key.take().ok_or_else(|| {
        failed(format!(
            "ssh -v reported no host key fingerprint for {}",
            machine.target_host
        ))
    })?;
    Ok(Reading {
        bindings: Bindings {
            target: out.into(),
            host_key,
            current,
            profile,
        },
        predict,
        preparation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn the_host_key_is_the_one_ssh_verified() {
        let key = |stderr: &str| host_key(stderr);
        assert_eq!(
            key(&format!(
                "debug1: kex: algorithm: x\ndebug1: Server host key: ssh-ed25519 {KEY}\n"
            )),
            Some(KEY.into())
        );
        assert_eq!(
            key(&format!(
                "debug1: Server host certificate: ssh-ed25519-cert-v01@openssh.com {KEY}, serial 0 ID \"web1\" CA ssh-ed25519 SHA256:BBBB valid forever\n"
            )),
            Some(KEY.into())
        );
        assert_eq!(key("debug1: Connecting to web1 port 22.\n"), None);
        let jump = "debug1: Server host key: ssh-ed25519 SHA256:JUMP\n";
        assert_eq!(
            key(&format!(
                "{jump}debug1: Server host key: ssh-ed25519 {KEY}\n"
            )),
            Some(KEY.into())
        );
    }
}
