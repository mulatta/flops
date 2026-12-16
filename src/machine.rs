use std::io::{BufRead, BufReader, PipeReader, Write};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;

use flops_protocol::{Closure, Event, Failure, PROTOCOL, Request, Verification};
pub use flops_protocol::{Generation, Link, Nixos};

use crate::compare::Model;
use crate::inventory::{Class, Machine};
use crate::listener::Listener;
use crate::output::Error;
use crate::plan;

#[derive(Debug, Clone)]
pub struct Built {
    pub model: Arc<Model>,
    pub drv: Option<String>,
}

#[derive(Debug)]
pub struct Observation {
    pub current: Link,
    pub model: Option<Built>,
    pub profile: Option<u32>,
    pub generations: Vec<Generation>,
    pub nixos: Option<Nixos>,
    pub failed_units: Vec<String>,
    pub listeners: Vec<Listener>,
    pub verification: Option<Verification>,
    pub worker: Option<String>,
}

impl Observation {
    pub fn generation(&self, path: &str) -> Option<u32> {
        self.generations
            .iter()
            .rev()
            .find(|g| g.link.out == path)
            .map(|g| g.number)
    }
}

pub const SSH_OPTIONS: [&str; 8] = [
    "-o",
    "BatchMode=yes",
    "-o",
    "ConnectTimeout=3",
    "-o",
    "ServerAliveInterval=10",
    "-o",
    "ServerAliveCountMax=3",
];

#[derive(Clone, Copy)]
pub enum Query {
    Model,
    Diff,
}

pub fn observe(name: &str, machine: &Machine, verbose: bool) -> Result<Observation, Error> {
    let read = || {
        let mut connection = crate::worker::connect(machine, "observe", false, verbose)?;
        let mut observation = match connection.event()? {
            Event::Observed { observation } => observation,
            Event::Refused { error } => return Err(refusal(error)),
            _ => return Err(failed("expected a machine observation")),
        };
        let deriver = observation.deriver.take();
        let model = observation
            .model
            .as_deref()
            .map(|json| {
                serde_json::from_str(json)
                    .map(|model| Built {
                        model: Arc::new(model),
                        drv: deriver,
                    })
                    .map_err(|e| failed(format!("current flops/model.json: {e}")))
            })
            .transpose()?;
        Ok(Observation {
            current: observation.current,
            model,
            profile: observation.profile,
            generations: observation.generations,
            nixos: observation.booted,
            failed_units: observation.failed_units,
            listeners: observation
                .listeners
                .into_iter()
                .map(Listener::from)
                .collect(),
            verification: observation.verification,
            worker: crate::worker::fallback(machine),
        })
    };
    read().map_err(|mut error| {
        if error.code == "protocol-mismatch" && machine.config.class == Class::Darwin {
            error.message = error.message.replacen(
                &Failure::ProtocolMismatch.to_string(),
                "The worker protocol does not match this CLI. Install the new module on the machine with `darwin-rebuild switch`.",
                1,
            );
        }
        error.message = format!("{name}: {}", error.message);
        error
    })
}

pub fn refusal(error: Failure) -> Error {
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

pub struct Connection {
    child: Child,
    output: BufReader<PipeReader>,
    pub host_key: Option<String>,
}

impl Connection {
    pub fn open(
        machine: &Machine,
        command: &str,
        fresh: bool,
        verbose: bool,
    ) -> Result<Self, Error> {
        let (reader, writer) = std::io::pipe().map_err(failed)?;
        let mut ssh = Command::new("ssh");
        if fresh {
            ssh.args(["-v", "-o", "ControlPath=none"]);
        }
        ssh.args(SSH_OPTIONS)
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

    pub fn send(&mut self, request: Request) -> Result<(), Error> {
        let message = serde_json::to_string(&request).map_err(failed)?;
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").map_err(failed)
    }

    pub fn hello(&mut self) -> Result<(), Error> {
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
                    Error::unreachable("SSH disconnected from the target")
                } else {
                    failed(format!("worker connection ended early ({status})"))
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

    pub fn event(&mut self) -> Result<Event, Error> {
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

pub fn store_url(host: &str) -> Result<String, Error> {
    let plain = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "@.-_:[]".contains(c));
    match plain && !host.is_empty() && !host.starts_with('-') {
        true => Ok(format!("ssh-ng://{host}")),
        false => Err(Error::usage(format!(
            "Cannot use SSH destination '{host}' in an ssh-ng:// store URL. Expected a plain [user@]host."
        ))),
    }
}

pub fn fetch(machine: &Machine, path: &str, verbose: bool) -> Result<(), Error> {
    if !std::path::Path::new(path).exists() {
        copy(&machine.target_host, "--from", path, verbose)?;
    }
    Ok(())
}

pub fn copy_derivation(host: &str, drv: &str, verbose: bool) -> Result<(), Error> {
    let store = store_url(host)?;
    preparation_command(
        &[
            "copy",
            "--derivation",
            "--no-check-sigs",
            "--to",
            &store,
            "--",
            drv,
        ],
        verbose,
    )
}

pub fn build_and_relay(
    machine: &Machine,
    drv: &str,
    out: &str,
    verbose: bool,
    root_on_builder: bool,
) -> Result<(), Error> {
    let build_host = machine.build_host();
    let from = store_url(build_host)?;
    let to = store_url(&machine.target_host)?;
    let installable = format!("{drv}^out");
    let relay = || {
        preparation_command(
            &[
                "copy",
                "--no-check-sigs",
                "--from",
                &from,
                "--to",
                &to,
                "--",
                out,
            ],
            verbose,
        )
    };
    let build = || {
        copy_derivation(build_host, drv, verbose)?;
        preparation_command(
            &["build", "--store", &from, "--no-link", "--", &installable],
            verbose,
        )?;
        relay()
    };
    let failure = match build().or_else(|_| build()) {
        Ok(()) => return Ok(()),
        Err(error) if !root_on_builder => return Err(error),
        Err(error) => error,
    };

    let mut builder = machine.clone();
    builder.target_host = build_host.into();
    let mut worker =
        crate::worker::connect(&builder, "build", false, verbose).map_err(|fallback| {
            Error::flops(
                "tool-failed",
                format!("{failure}. The build host worker could not start ({fallback})."),
            )
        })?;
    copy_derivation(build_host, drv, verbose)?;
    worker.send(Request::Stage(Closure {
        target: out.into(),
        derivation: Some(drv.into()),
    }))?;
    match worker.event()? {
        Event::Staged => relay(),
        Event::Refused { error } => Err(refusal(error)),
        _ => Err(Error::flops(
            "tool-failed",
            "expected a rooted closure on the build host",
        )),
    }
}

fn preparation_command(args: &[&str], verbose: bool) -> Result<(), Error> {
    let mut words = vec!["nix", "--extra-experimental-features", "nix-command"];
    words.extend_from_slice(args);
    let options = SSH_OPTIONS.join(" ");
    let output = run(&words, Some(("NIX_SSHOPTS", &options)), &[], verbose)?;
    if output.status.success() {
        Ok(())
    } else {
        Err(Error::flops(
            "tool-failed",
            format!(
                "nix {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        ))
    }
}

fn copy(host: &str, direction: &str, path: &str, verbose: bool) -> Result<(), Error> {
    let store = store_url(host)?;
    let mut words = vec![
        "nix",
        "--extra-experimental-features",
        "nix-command",
        "copy",
        direction,
        &store,
    ];
    if direction == "--to" {
        words.push("--no-check-sigs");
    }
    words.extend(["--", path]);
    let options = SSH_OPTIONS.join(" ");
    let output = run(&words, Some(("NIX_SSHOPTS", &options)), &[], verbose)?;
    match output.status.success() {
        true => Ok(()),
        false => Err(Error::flops(
            "tool-failed",
            format!(
                "nix copy {direction} {store} {path} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        )),
    }
}

pub fn run(
    words: &[&str],
    env: Option<(&str, &str)>,
    stdin: &[u8],
    verbose: bool,
) -> Result<Output, Error> {
    if verbose {
        let env = env.map(|(k, v)| format!("{k}='{v}' ")).unwrap_or_default();
        eprintln!("+ {env}{}", words.join(" "));
    }
    let failed = |e: std::io::Error| Error::flops("tool-failed", format!("{}: {e}", words[0]));
    let mut child = Command::new(words[0])
        .args(&words[1..])
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let mut input = child.stdin.take().expect("stdin is piped");
    match input.write_all(stdin) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => return Err(failed(e)),
        _ => drop(input),
    }
    child.wait_with_output().map_err(failed)
}

pub fn revision(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    let commit = line.strip_suffix("-dirty").unwrap_or(line);
    (!commit.is_empty() && commit.chars().all(|c| c.is_ascii_hexdigit())).then(|| line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn a_revision_is_a_commit_with_an_optional_dirty_suffix() {
        assert_eq!(revision(&format!("{R}\n")).as_deref(), Some(R));
        let dirty = format!("{R}-dirty");
        assert_eq!(revision(&format!("{dirty}\n")), Some(dirty));
        assert_eq!(revision(""), None);
        assert_eq!(revision("not a commit\n"), None);
        assert_eq!(revision("{\"rev\":1}"), None);
    }

    #[test]
    fn the_connection_gives_up_after_three_seconds() {
        assert!(SSH_OPTIONS.contains(&"ConnectTimeout=3"));
    }

    #[test]
    fn a_target_host_cannot_change_the_store_url() {
        assert_eq!(
            store_url("root@web1.example").unwrap(),
            "ssh-ng://root@web1.example"
        );
        for host in [
            "root@web1/x",
            "web1?remote-store=x",
            "web1#x",
            "-oProxyCommand=x",
            "a b",
            "",
        ] {
            assert_eq!(store_url(host).unwrap_err().code, "usage", "{host}");
        }
    }
}
