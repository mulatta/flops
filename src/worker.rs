use std::collections::BTreeMap;
use std::process::Output;
use std::sync::Mutex;

use flops_protocol::{Event, Failure, PROTOCOL, TrialStatus};

use crate::inventory::{Class, Machine};
use crate::machine::{self, Connection, SSH_OPTIONS, refusal};
use crate::output::Error;

const REV: Option<&str> = option_env!("FLOPS_REV");
const SYSTEM: &str = "/run/current-system/flops/worker";
const RESOLVE: &str = r#"worker=$(readlink -f "$1") && test -f "$worker" && test -x "$worker" && printf "%s\n" "$worker""#;
const BUILD: &str = r#"if [ "$(id -u)" = 0 ]; then mkdir -p -m 700 /var/lib/flops && set -- --out-link "$2" "$1"; else set -- --no-link "$1"; fi; exec nix --extra-experimental-features "nix-command flakes" build --print-out-paths "$@""#;

static RESOLVED: Mutex<BTreeMap<String, Worker>> = Mutex::new(BTreeMap::new());

#[derive(Debug, Clone, PartialEq, Eq)]
enum Worker {
    System(String),
    Fallback(String),
}

impl Worker {
    fn command(&self, sub: &str) -> String {
        match self {
            Self::System(path) | Self::Fallback(path) => format!("exec '{path}' {sub}"),
        }
    }
}

pub fn installable() -> Option<String> {
    std::env::var("FLOPS_WORKER_FLAKE")
        .ok()
        .filter(|flake| !flake.is_empty())
        .or_else(|| REV.map(|rev| format!("github:mulatta/flops/{rev}")))
        .map(|flake| format!("{flake}#flops-worker"))
}

pub fn fallback(machine: &Machine) -> Option<String> {
    match RESOLVED.lock().unwrap().get(&machine.target_host)? {
        Worker::System(_) => None,
        Worker::Fallback(path) => Some(path.clone()),
    }
}

fn remember(machine: &Machine, worker: Worker) {
    RESOLVED
        .lock()
        .unwrap()
        .insert(machine.target_host.clone(), worker);
}

fn known(machine: &Machine) -> Option<Worker> {
    RESOLVED.lock().unwrap().get(&machine.target_host).cloned()
}

pub fn connect(
    machine: &Machine,
    sub: &str,
    fresh: bool,
    verbose: bool,
) -> Result<Connection, Error> {
    let worker = match known(machine) {
        Some(worker) => worker,
        None => resolve(machine, fresh, verbose)?.0,
    };
    let mut connection = Connection::open(machine, &worker.command(sub), fresh, verbose)?;
    connection.hello()?;
    Ok(connection)
}

pub fn observe(machine: &Machine, verbose: bool) -> Result<Event, Error> {
    match known(machine) {
        Some(_) => connect(machine, "observe", false, verbose)?.event(),
        None => resolve(machine, false, verbose)?.1,
    }
}

fn resolve(
    machine: &Machine,
    fresh: bool,
    verbose: bool,
) -> Result<(Worker, Result<Event, Error>), Error> {
    let failure = match current(machine, verbose)? {
        None => Failure::ProtocolMismatch,
        Some(worker) => match probe(machine, &worker, fresh, verbose) {
            Ok(mut connection) => match connection.event() {
                Ok(Event::Observed { observation })
                    if matches!(observation.trial, TrialStatus::UnknownFormat) =>
                {
                    Failure::UnknownRecordFormat
                }
                event => {
                    remember(machine, worker.clone());
                    return Ok((worker, event));
                }
            },
            Err(error) if error.code == "protocol-mismatch" => Failure::ProtocolMismatch,
            Err(error) => return Err(error),
        },
    };
    let path = build(machine, &failure, verbose)?;
    let worker = Worker::Fallback(path.clone());
    let mut connection = probe(machine, &worker, fresh, verbose).map_err(|error| {
        if error.code != "protocol-mismatch" {
            return error;
        }
        mismatch(
            &Failure::ProtocolMismatch,
            format!(
                "The worker built from {} reports another protocol.",
                installable().unwrap_or_default()
            ),
        )
    })?;
    note(machine, &failure, &path);
    remember(machine, worker.clone());
    Ok((worker, connection.event()))
}

fn current(machine: &Machine, verbose: bool) -> Result<Option<Worker>, Error> {
    let output = ssh(machine, &format!("sh -c '{RESOLVE}' sh {SYSTEM}"), verbose)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let path = stdout.trim_end();
    Ok((output.status.success() && stored(path)).then(|| Worker::System(path.to_owned())))
}

fn probe(
    machine: &Machine,
    worker: &Worker,
    fresh: bool,
    verbose: bool,
) -> Result<Connection, Error> {
    let mut connection = Connection::open(machine, &worker.command("observe"), fresh, verbose)?;
    connection.hello()?;
    Ok(connection)
}

fn stored(path: &str) -> bool {
    let Some(entry) = path.strip_prefix("/nix/store/") else {
        return false;
    };
    let hashed = entry
        .split('/')
        .next()
        .and_then(|name| name.split_once('-'));
    hashed.is_some_and(|(hash, name)| {
        hash.len() == 32
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
            && !name.is_empty()
    }) && entry.split('/').all(|component| {
        !matches!(component, "" | "." | "..")
            && component
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-._".contains(&b))
    })
}

fn mismatch(failure: &Failure, detail: String) -> Error {
    let mut error = refusal(failure.clone());
    error.message.push(' ');
    error.message.push_str(&detail);
    error
}

fn link() -> String {
    format!("/var/lib/flops/fallback-worker-{PROTOCOL}")
}

pub fn settle(machine: &Machine, verbose: bool) {
    let host = &machine.target_host;
    let link = link();
    let present = match ssh(machine, &format!("test -L {link}"), verbose) {
        Ok(output) => output.status.success(),
        Err(_) => fallback(machine).is_some(),
    };
    if !present {
        return;
    }
    let matched = current(machine, verbose).and_then(|worker| {
        let worker = worker.ok_or_else(|| refusal(Failure::ProtocolMismatch))?;
        probe(machine, &worker, false, verbose)?;
        Ok(worker)
    });
    let removed = matched.and_then(|worker| {
        let output = ssh(machine, &format!("rm -f {link}"), verbose)?;
        match output.status.success() {
            true => Ok(worker),
            false => Err(Error::flops(
                "tool-failed",
                String::from_utf8_lossy(&output.stderr).trim_end(),
            )),
        }
    });
    match removed {
        Ok(worker) => remember(machine, worker),
        Err(error) if error.code == "protocol-mismatch" => {
            let kept = fallback(machine)
                .map(|path| format!(", so the machine keeps {path}"))
                .unwrap_or_default();
            eprintln!(
                "flops: {host}: the new system has no worker of protocol {PROTOCOL}{kept}. Update the flops input in the flake lock to the revision of this flops."
            )
        }
        Err(error) => {
            eprintln!("flops: {host}: could not remove {link} ({error}).")
        }
    }
}

pub fn installed(machine: &Machine, generation: u32, verbose: bool) -> Result<bool, Error> {
    let worker = format!("/nix/var/nix/profiles/system-{generation}-link/flops/worker");
    let output = ssh(
        machine,
        &format!(r#"sh -c 'test -f "$1" && test -x "$1"' sh {worker}"#),
        verbose,
    )?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(Error::flops(
            "tool-failed",
            format!(
                "could not check {worker}: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        )),
    }
}

fn note(machine: &Machine, failure: &Failure, path: &str) {
    let installable = installable().unwrap_or_default();
    let reason = match failure {
        Failure::UnknownRecordFormat => {
            "the worker of the running system cannot read the trial record".to_owned()
        }
        _ => format!("the machine has no worker of protocol {PROTOCOL}"),
    };
    let switch = match machine.config.class {
        Class::Darwin => " Install the new module on the machine with `darwin-rebuild switch`.",
        Class::Nixos => "",
    };
    eprintln!(
        "flops: {}: {reason}, so flops built {installable} there and uses {path}.{switch}",
        machine.target_host
    );
}

fn build(machine: &Machine, failure: &Failure, verbose: bool) -> Result<String, Error> {
    let installable = installable().ok_or_else(|| {
        mismatch(
            failure,
            "This flops was built without a revision, so it cannot build its worker on the machine. Install flops from its flake, or set FLOPS_WORKER_FLAKE.".into(),
        )
    })?;
    if installable.contains('\'') {
        return Err(Error::usage(format!(
            "FLOPS_WORKER_FLAKE cannot contain a single quote: {installable}"
        )));
    }
    let output = ssh(
        machine,
        &format!("sh -c '{BUILD}' sh '{installable}' {}", link()),
        verbose,
    )?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let out = stdout.lines().last().unwrap_or_default().trim();
    if !output.status.success() || !stored(out) {
        return Err(mismatch(
            failure,
            format!(
                "Building {installable} on the machine failed: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        ));
    }
    Ok(format!("{out}/bin/flops-worker"))
}

fn ssh(machine: &Machine, command: &str, verbose: bool) -> Result<Output, Error> {
    let mut words = vec!["ssh"];
    words.extend(SSH_OPTIONS);
    words.extend(["--", &machine.target_host, command]);
    let output = machine::run(&words, None, &[], verbose)?;
    match output.status.code() {
        Some(255) => Err(Error::unreachable("SSH disconnected from the target")),
        _ => Ok(output),
    }
}
