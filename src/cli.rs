use std::num::NonZeroU32;
use std::path::PathBuf;

use lexopt::prelude::*;

use crate::output::Error;
use crate::reference::{Ref, Selector};

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub flake: PathBuf,
    pub impure: bool,
    pub eval_batch: usize,
    pub json: bool,
    pub verbose: bool,
    pub command: Command,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Here,
    Hosts(Vec<Selector>),
    All,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Machines,
    Status {
        target: Target,
    },
    Show {
        target: Target,
    },
    Generations {
        target: Target,
    },
    Diff {
        target: Target,
        from: Ref,
        to: Ref,
    },
    Plan {
        target: Target,
        to: Ref,
    },
    Deploy {
        target: Target,
        action: Action,
        timeout: NonZeroU32,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Revision {
        to: Ref,
        test: bool,
        allow_state_version_change: bool,
    },
    Rollback,
}

#[derive(Debug)]
pub struct Rejected {
    pub json: bool,
    pub error: Error,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, Rejected> {
    let args: Vec<String> = args.into_iter().collect();
    parse_args(args.clone()).map_err(|error| Rejected {
        json: args
            .iter()
            .take_while(|a| *a != "--")
            .any(|a| a == "--json"),
        error,
    })
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, Error> {
    let usage = |e: lexopt::Error| Error::usage(e.to_string());
    let mut parser = lexopt::Parser::from_iter(std::iter::once("flops".to_string()).chain(args));
    let mut flake = PathBuf::from(".");
    let (mut impure, mut json, mut verbose) = (false, false, false);
    let mut all = false;
    let mut test = false;
    let mut allow_state_version_change = false;
    let mut timeout = None;
    let mut eval_batch = 6;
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
            Long("all") => all = true,
            Long("test") => test = true,
            Long("allow-state-version-change") => allow_state_version_change = true,
            Long("confirm-timeout") => {
                timeout = Some(
                    parser
                        .value()
                        .map_err(usage)?
                        .parse::<NonZeroU32>()
                        .map_err(|_| {
                            Error::usage("--confirm-timeout requires a positive number of seconds")
                        })?,
                );
            }
            Long("json") => json = true,
            Long("impure") => impure = true,
            Long("eval-batch") => {
                let text = parser.value().map_err(usage)?.string().map_err(usage)?;
                eval_batch = text.parse().map_err(|_| {
                    Error::usage(format!(
                        "--eval-batch takes a non-negative integer, not '{text}'"
                    ))
                })?;
            }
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
    let selectors = || -> Result<Vec<Selector>, Error> {
        positionals
            .iter()
            .map(|s| {
                s.parse()
                    .map_err(|e: crate::reference::ParseError| Error::usage(e.0))
            })
            .collect()
    };
    if timeout.is_some() && !matches!(command.as_deref(), Some("apply" | "rollback")) {
        return Err(Error::usage(
            "--confirm-timeout applies to apply and rollback",
        ));
    }
    let timeout = timeout.unwrap_or(NonZeroU32::new(60).unwrap());
    if test && command.as_deref() != Some("apply") {
        return Err(Error::usage("--test applies to apply"));
    }
    if allow_state_version_change && command.as_deref() != Some("apply") {
        return Err(Error::usage(
            "--allow-state-version-change applies to apply",
        ));
    }
    if from.is_some() && command.as_deref() != Some("diff") {
        return Err(Error::usage("--from applies to diff"));
    }
    if all
        && !matches!(
            command.as_deref(),
            Some("status" | "diff" | "plan" | "apply")
        )
    {
        return Err(Error::usage(
            "--all applies to status, diff, plan and apply",
        ));
    }
    let target = || match (all, positionals.is_empty()) {
        (true, false) => Err(Error::usage("choose either HOST or --all")),
        (true, true) => Ok(Target::All),
        (false, true) => Ok(Target::Here),
        (false, false) => Ok(Target::Hosts(selectors()?)),
    };
    let head = || Ref::Rev("HEAD".into());
    let command = match command.as_deref() {
        None | Some("help") => Command::Help,
        Some("version") => Command::Version,
        Some("machines") if positionals.is_empty() => Command::Machines,
        Some("machines") => return Err(Error::usage("machines takes no HOST")),
        Some("diff") => Command::Diff {
            target: target()?,
            from: from.unwrap_or(Ref::Live),
            to: to.unwrap_or_else(head),
        },
        Some("status") if to.is_some() => {
            return Err(Error::usage(
                "status does not take --to. Use diff --to REF to compare systems",
            ));
        }
        Some("status") => Command::Status { target: target()? },
        Some("generations") if positionals.len() <= 1 => Command::Generations { target: target()? },
        Some("generations") => return Err(Error::usage("generations takes one HOST")),
        Some("show") => match &positionals[..] {
            [] | [_] => Command::Show { target: target()? },
            _ => return Err(Error::usage("show takes one HOST")),
        },
        Some("plan") => Command::Plan {
            target: target()?,
            to: to.unwrap_or_else(head),
        },
        Some("rollback") => {
            if positionals.len() != 1 || to.is_some() || positionals[0].starts_with('@') {
                return Err(Error::usage("rollback takes one HOST"));
            }
            Command::Deploy {
                target: target()?,
                action: Action::Rollback,
                timeout,
            }
        }
        Some("apply") => {
            if !all && (positionals.len() != 1 || positionals[0].starts_with('@')) {
                return Err(Error::usage("apply requires HOST or --all"));
            }
            Command::Deploy {
                target: target()?,
                action: Action::Revision {
                    to: to.unwrap_or_else(head),
                    test,
                    allow_state_version_change,
                },
                timeout,
            }
        }
        Some(name) => return Err(Error::usage(format!("unknown command '{name}'"))),
    };
    Ok(Args {
        flake,
        impure,
        eval_batch,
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
    fn every_command_the_parser_takes_is_in_the_help() {
        let lines = [
            "help",
            "version",
            "machines",
            "status",
            "show web1",
            "generations web1",
            "diff web1 --to main",
            "plan web1 --to main",
            "apply web1",
            "rollback web1",
        ];
        for line in lines {
            assert!(args(line).is_ok(), "{line}");
        }
        let names: Vec<&str> = lines.map(|line| line.split(' ').next().unwrap()).to_vec();
        let listed: Vec<&str> = crate::help::COMMANDS.iter().map(|c| c.name).collect();
        assert_eq!(names, listed);
    }

    #[test]
    fn diff_takes_selectors_and_both_references() {
        let parsed = args("--json diff web1 @server --from gen:2 --to #12").unwrap();
        assert!(parsed.json);
        assert_eq!(
            parsed.command,
            Command::Diff {
                target: Target::Hosts(vec![
                    Selector::Machine("web1".into()),
                    Selector::Tag("server".into())
                ]),
                from: Ref::Generation(2),
                to: Ref::PullRequest(12),
            }
        );
    }

    #[test]
    fn eval_batch_defaults_to_six_and_takes_a_count() {
        assert_eq!(args("diff").unwrap().eval_batch, 6);
        assert_eq!(args("--eval-batch 3 diff").unwrap().eval_batch, 3);
        assert_eq!(args("--eval-batch 0 diff").unwrap().eval_batch, 0);
        let error = args("--eval-batch x diff").unwrap_err().error;
        assert_eq!(error.code, "usage");
        assert!(error.message.contains("--eval-batch"), "{}", error.message);
        let rejected = args("--json --eval-batch x diff --from a --to b").unwrap_err();
        assert!(rejected.json);
    }

    #[test]
    fn status_takes_selectors() {
        assert_eq!(
            args("status").unwrap().command,
            Command::Status {
                target: Target::Here,
            }
        );
        assert_eq!(
            args("status @server").unwrap().command,
            Command::Status {
                target: Target::Hosts(vec![Selector::Tag("server".into())]),
            }
        );
    }

    #[test]
    fn diff_defaults_to_the_running_system_and_head() {
        let parsed = args("diff web1").unwrap();
        assert_eq!(
            parsed.command,
            Command::Diff {
                target: Target::Hosts(vec![Selector::Machine("web1".into())]),
                from: Ref::Live,
                to: Ref::Rev("HEAD".into()),
            }
        );
    }

    #[test]
    fn diff_plan_and_apply_default_to_head() {
        for cmd in [
            "diff --from main",
            "plan web1",
            "apply web1",
            "apply web1 --test",
        ] {
            assert_eq!(
                args(cmd).unwrap().command,
                args(&format!("{cmd} --to HEAD")).unwrap().command
            );
        }
    }

    #[test]
    fn apply_takes_the_state_version_flag() {
        let allowed = |line: &str| match args(line).unwrap().command {
            Command::Deploy {
                action:
                    Action::Revision {
                        allow_state_version_change,
                        ..
                    },
                ..
            } => allow_state_version_change,
            other => panic!("{other:?}"),
        };
        assert!(!allowed("apply web1"));
        assert!(allowed("apply web1 --allow-state-version-change"));
        assert!(allowed("apply --all --test --allow-state-version-change"));
    }

    #[test]
    fn a_confirmation_timeout_only_applies_to_deployments() {
        for line in [
            "apply alpha --confirm-timeout 12",
            "rollback alpha --confirm-timeout 7",
        ] {
            assert!(args(line).is_ok(), "{line}");
        }
        for line in [
            "plan alpha --confirm-timeout 2",
            "apply alpha --confirm-timeout 0",
            "rollback alpha --confirm-timeout -1",
        ] {
            assert_eq!(args(line).unwrap_err().error.code, "usage");
        }
    }

    #[test]
    fn missing_or_malformed_arguments_are_usage_errors() {
        for line in [
            "diff --from",
            "diff --all web1 --to main",
            "diff web1 --to gen:x",
            "diff @ --from a --to b",
            "frobnicate",
            "plan web1 --test",
            "plan web1 --boot",
            "plan web1 -o output",
            "plan web1 --all --to main",
            "plan web1 --to main --boot --test",
            "plan web1 --to main -o",
            "apply",
            "apply alpha beta",
            "apply alpha --all",
            "apply alpha --boot",
            "apply @all",
            "verify web1",
            "log web1",
            "rollback alpha --to main",
            "rollback @all",
            "rollback alpha --allow-state-version-change",
            "plan web1 --allow-state-version-change",
            "diff web1 --allow-state-version-change",
            "show --all",
            "status web1 --all",
            "status --to main",
            "--to main status",
            "show a b",
            "status @",
            "--bogus",
            "--color always status",
            "--color=never status",
            "status --color auto",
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
    fn a_rejected_command_line_keeps_json() {
        let rejected = args("--json diff web1 --to").unwrap_err();
        assert_eq!(
            (rejected.json, rejected.error.code.as_str()),
            (true, "usage")
        );
        let rejected = args("plan -o web1.plan web1 --json --boot --test --to main").unwrap_err();
        assert!(rejected.json);
        let rejected = args("diff --to main --bogus -- --json").unwrap_err();
        assert!(!rejected.json);
    }
}
