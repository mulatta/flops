pub use flops_protocol::{Bindings, Prediction};

use flops_protocol::{Event, Failure, Request};

use crate::inventory::Machine;
use crate::machine::{self, Connection, refusal};
use crate::output::Error;

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    pub bindings: Bindings,
    pub predict: Prediction,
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
    out: &str,
    current: &str,
    verbose: bool,
) -> Result<Reading, Error> {
    let failed = |message: String| Error::flops("tool-failed", format!("{name}: {message}"));
    if !crate::reference::in_store(out) {
        return Err(failed(format!("the target {out} is not a store path")));
    }
    let mut connection = Connection::open(
        machine,
        "/run/current-system/flops/worker plan",
        true,
        verbose,
    )?;
    connection.hello()?;
    connection.send(Request::PlanProbe)?;
    match connection.event()? {
        Event::PlanCurrent { current: observed } if observed == current => {}
        Event::PlanCurrent { .. } => return Err(refusal(Failure::BindingChanged)),
        Event::Refused { error } => return Err(refusal(error)),
        _ => return Err(failed("expected the current system path".into())),
    }
    machine::send(machine, out, verbose)?;
    connection.send(Request::Plan {
        target: out.into(),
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
