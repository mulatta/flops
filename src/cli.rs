use std::path::PathBuf;

use lexopt::prelude::*;

use crate::output::Error;
use crate::reference::{Ref, Selector};

pub const USAGE: &str = "\
usage: flops [--flake PATH] [--json] [-v] COMMAND [ARGS]

commands:
  status [SELECTOR...] [--to REF]       one line per machine, read over SSH
  show HOST                             the full state of one machine
  diff HOST [--from REF] --to REF       the model difference between two systems
  impact [SELECTOR...] --from REF --to REF
                                        the machines whose system changes

options:
  --flake PATH  the flake that declares the fleet (default: .)
  --json        print JSON on stdout
  -v            print each iets, ssh, and nix command before it runs
";

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub flake: PathBuf,
    pub json: bool,
    pub verbose: bool,
    pub command: Command,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Status {
        selectors: Vec<Selector>,
        to: Option<Ref>,
    },
    Show {
        host: String,
    },
    Diff {
        host: String,
        from: Ref,
        to: Ref,
    },
    Impact {
        selectors: Vec<Selector>,
        from: Ref,
        to: Ref,
    },
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Command::Help => "help",
            Command::Version => "version",
            Command::Status { .. } => "status",
            Command::Show { .. } => "show",
            Command::Diff { .. } => "diff",
            Command::Impact { .. } => "impact",
        }
    }
}

const PLANNED: &[&str] = &["plan", "apply", "rollback", "verify", "log"];

#[derive(Debug)]
pub struct Rejected {
    pub json: bool,
    pub command: String,
    pub error: Error,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, Rejected> {
    let args: Vec<String> = args.into_iter().collect();
    parse_args(args.clone()).map_err(|error| {
        let mut words = args.iter().take_while(|a| *a != "--");
        let (mut json, mut command) = (false, None);
        while let Some(word) = words.next() {
            match word.as_str() {
                "--json" => json = true,
                "--flake" | "--from" | "--to" => {
                    words.next();
                }
                w if !w.starts_with('-') => {
                    command.get_or_insert_with(|| w.to_string());
                }
                _ => {}
            }
        }
        Rejected {
            json,
            command: command.unwrap_or_default(),
            error,
        }
    })
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, Error> {
    let usage = |e: lexopt::Error| Error::usage(e.to_string());
    let mut parser = lexopt::Parser::from_iter(std::iter::once("flops".to_string()).chain(args));
    let mut flake = PathBuf::from(".");
    let (mut json, mut verbose) = (false, false);
    let mut command: Option<String> = None;
    let mut positionals: Vec<String> = Vec::new();
    let (mut from, mut to): (Option<Ref>, Option<Ref>) = (None, None);
    let reference = |parser: &mut lexopt::Parser| -> Result<Ref, Error> {
        let text = parser.value().map_err(usage)?.string().map_err(usage)?;
        text.parse()
            .map_err(|e: crate::reference::ParseError| Error::usage(e.0))
    };
    while let Some(arg) = parser.next().map_err(usage)? {
        match arg {
            Long("flake") => flake = parser.value().map_err(usage)?.into(),
            Long("json") => json = true,
            Short('v') => verbose = true,
            Short('h') | Long("help") => command = Some("help".into()),
            Long("version") => command = Some("version".into()),
            Long("from") => from = Some(reference(&mut parser)?),
            Long("to") => to = Some(reference(&mut parser)?),
            Value(value) => {
                let value = value.string().map_err(usage)?;
                match command {
                    None => command = Some(value),
                    Some(_) => positionals.push(value),
                }
            }
            other => return Err(usage(other.unexpected())),
        }
    }
    let required = || to.clone().ok_or_else(|| Error::usage("--to is required"));
    let selectors = || -> Result<Vec<Selector>, Error> {
        positionals
            .iter()
            .map(|s| {
                s.parse()
                    .map_err(|e: crate::reference::ParseError| Error::usage(e.0))
            })
            .collect()
    };
    let command = match command.as_deref() {
        None | Some("help") => Command::Help,
        Some("version") => Command::Version,
        Some("diff") => match &positionals[..] {
            [host] => Command::Diff {
                host: host.clone(),
                from: from.clone().unwrap_or(Ref::Current),
                to: required()?,
            },
            _ => return Err(Error::usage("diff takes one HOST")),
        },
        Some("status") => Command::Status {
            selectors: selectors()?,
            to: to.clone(),
        },
        Some("show") => match &positionals[..] {
            [host] => Command::Show { host: host.clone() },
            _ => return Err(Error::usage("show takes one HOST")),
        },
        Some("impact") => {
            let from = from
                .clone()
                .ok_or_else(|| Error::usage("--from is required"))?;
            let to = required()?;
            for reference in [&from, &to] {
                if !matches!(reference, Ref::Rev(_) | Ref::WorkTree) {
                    return Err(Error::usage(format!(
                        "impact compares git revisions and wt, and '{reference}' is neither"
                    )));
                }
            }
            Command::Impact {
                selectors: selectors()?,
                from,
                to,
            }
        }
        Some(name) if PLANNED.contains(&name) => {
            return Err(Error::usage(format!("flops {name} is not implemented yet")));
        }
        Some(name) => return Err(Error::usage(format!("unknown command '{name}'"))),
    };
    Ok(Args {
        flake,
        json,
        verbose,
        command,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Result<Args, Rejected> {
        parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn impact_takes_selectors_and_both_references() {
        let parsed = args("--json impact web1 @server --from main --to wt").unwrap();
        assert!(parsed.json);
        assert_eq!(
            parsed.command,
            Command::Impact {
                selectors: vec![
                    Selector::Machine("web1".into()),
                    Selector::Tag("server".into())
                ],
                from: Ref::Rev("main".into()),
                to: Ref::WorkTree,
            }
        );
    }

    #[test]
    fn status_takes_selectors_and_an_optional_reference() {
        assert_eq!(
            args("status").unwrap().command,
            Command::Status {
                selectors: vec![],
                to: None
            }
        );
        assert_eq!(
            args("status @server --to main").unwrap().command,
            Command::Status {
                selectors: vec![Selector::Tag("server".into())],
                to: Some(Ref::Rev("main".into())),
            }
        );
    }

    #[test]
    fn diff_compares_from_current_without_from() {
        let parsed = args("diff web1 --to HEAD").unwrap();
        assert_eq!(
            parsed.command,
            Command::Diff {
                host: "web1".into(),
                from: Ref::Current,
                to: Ref::Rev("HEAD".into()),
            }
        );
    }

    #[test]
    fn missing_or_malformed_arguments_are_usage_errors() {
        for line in [
            "impact --to main",
            "impact --from main",
            "diff --to main",
            "diff a b --to main",
            "diff web1 --to gen:x",
            "impact @ --from a --to b",
            "frobnicate",
            "plan web1",
            "show",
            "show a b",
            "impact --from /nix/store/00000000000000000000000000000000-a --to main",
            "impact --from main --to current",
            "status @",
            "--bogus",
        ] {
            let error = args(line).unwrap_err().error;
            assert_eq!(
                (error.code.as_str(), error.exit_code()),
                ("usage", 2),
                "{line}"
            );
        }
    }

    #[test]
    fn a_rejected_command_line_keeps_json_and_the_command() {
        let rejected = args("--json diff web1").unwrap_err();
        assert_eq!(
            (
                rejected.json,
                rejected.command.as_str(),
                rejected.error.code.as_str()
            ),
            (true, "diff", "usage")
        );
        let rejected = args("--flake diff --to main --bogus").unwrap_err();
        assert_eq!((rejected.json, rejected.command.as_str()), (false, ""));
    }
}
