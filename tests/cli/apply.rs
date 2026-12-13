use std::collections::BTreeMap;
use std::fs;

use anyhow::ensure;
use quint_connect::{Driver, Result, State, Step, quint_run, switch};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{A, Repo, flake, machine, nixos, sections, trial};

#[derive(Deserialize)]
struct Snapshot {
    mode: String,
    route: Route,
    hosts: BTreeMap<String, Host>,
}

#[derive(Deserialize)]
struct Host {
    trial: String,
    decisions: Vec<Request>,
    result: String,
}

#[derive(Deserialize)]
struct Request {
    connection: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(from = "Snapshot")]
struct Observed {
    mode: String,
    trial: String,
    confirmed: bool,
    result: String,
}

impl From<Snapshot> for Observed {
    fn from(snapshot: Snapshot) -> Self {
        let host = &snapshot.hosts["alpha"];
        if host.result.is_empty() {
            return Self::default();
        }
        Self {
            mode: snapshot.mode,
            trial: if host.trial == "pass" && snapshot.route.link != "up" {
                "none".into()
            } else {
                host.trial.clone()
            },
            confirmed: host
                .decisions
                .first()
                .is_some_and(|q| q.connection == "new"),
            result: host.result.clone(),
        }
    }
}

#[derive(Deserialize)]
struct Route {
    before: String,
    after: String,
    link: String,
}

#[derive(Default)]
struct Apply {
    kind: String,
    moved: bool,
    case: &'static str,
    installed: bool,
    observed: Observed,
}

impl Apply {
    fn deploy(&mut self, repaired: bool) -> Result {
        let repo = Repo::new("replay");
        let address = if self.moved {
            "root@new.test"
        } else {
            "root@web1.test"
        };
        let current = flake(&[machine("web1", "web1", &[])]);
        let target = current.replace("root@web1.test", address);
        let rev = repo.commit(&[("flake.nix", &target)]);
        repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
        if self.moved {
            repo.commit(&[("flake.nix", &current)]);
        }
        let out = trial(&repo, &rev);
        let mut args = match self.kind.as_str() {
            "switch" => vec!["apply", "web1", "--to", &rev],
            "test" => vec!["apply", "web1", "--test", "--to", &rev],
            "rollback" => {
                let mut reply = nixos(A, "", A, "");
                reply.push(("generations", format!("1 {out} - {rev}\n2 {A}\n")));
                repo.reply("root@web1.test", &sections(&reply));
                vec!["rollback", "web1"]
            }
            kind => anyhow::bail!("unknown command {kind}"),
        };
        args.extend(["--confirm-timeout", "2"]);
        let result = if !repaired {
            "failed"
        } else if self.case != "ok" || !self.installed {
            "rolled-back"
        } else {
            "confirmed"
        };
        fs::write(repo.root.join("case"), self.case)?;
        fs::write(
            repo.root.join("end"),
            format!(
                "{}\n",
                json!({"type":"end","deploy":"test","result":result})
            ),
        )?;
        if self.case == "mismatch" {
            let mut event: Value = serde_json::from_str(&fs::read_to_string(
                repo.root.join("replies/trial-mismatch"),
            )?)?;
            event["result"] = json!(result);
            fs::write(repo.root.join("readings"), format!("{event}\n"))?;
        }
        let (code, value) = repo.json(&args);
        let row = &value["machines"][0];
        let request: Value = serde_json::from_slice(&fs::read(repo.root.join("request"))?)?;
        ensure!(
            request["timeout"] == 2 && request["bound"]["target"] == out,
            "{request}"
        );
        if self.kind == "rollback" {
            ensure!(request["generation"] == 1, "{request}");
        }
        let reached_confirmation = repo.recorded("ssh").lines().any(|line| {
            line.contains("ControlPath=none")
                && line.ends_with(&format!("{address} /run/flops/worker confirm"))
        });
        ensure!(
            reached_confirmation == (self.case != "mismatch"),
            "unexpected confirmation attempt for {address}: {}",
            repo.recorded("ssh")
        );
        let token = repo.root.join("confirmed");
        if token.exists() {
            ensure!(
                fs::read_to_string(&token)? == "fresh\n",
                "wrong confirmation token"
            );
        }
        self.observed = Observed {
            mode: request["mode"].as_str().unwrap().into(),
            trial: match row["verification"]["result"].as_str() {
                Some("match") => "pass",
                Some("mismatch") => "fail",
                None => "none",
                other => anyhow::bail!("unexpected verdict {other:?}"),
            }
            .into(),
            confirmed: token.exists(),
            result: match (code, row["result"].as_str()) {
                (0, Some("confirmed")) => "success",
                (1 | 75, Some(result)) => result,
                _ => anyhow::bail!("{args:?} exited {code}: {row}"),
            }
            .into(),
        };
        Ok(())
    }
}

impl Driver for Apply {
    type State = Observed;

    fn step(&mut self, step: &Step) -> Result {
        switch!(step {
            replayInit(kind, path: Route) => {
                ensure!(self.kind.is_empty() || !self.observed.result.is_empty(), "incomplete trace");
                *self = Self {
                    kind,
                    moved: path.before != path.after,
                    case: if path.link == "up" { "ok" } else { "lost" },
                    installed: true,
                    observed: Observed::default(),
                };
            },
            verifyTrial(status: String) => {
                if status == "fail" {
                    self.case = "mismatch";
                }
            },
            update(installed: bool?) => {
                if let Some(ok) = installed {
                    self.installed = ok;
                }
            },
            finish => self.deploy(true)?,
            recover(repaired: bool?) => {
                if repaired != Some(true) {
                    self.deploy(repaired.is_none())?;
                }
            },
            begin => {},
            prepare => {},
            activate => {},
            confirm => {},
            tick => {},
            decide => {},
        })
    }
}

impl State<Apply> for Observed {
    fn from_driver(driver: &Apply) -> Result<Self> {
        Ok(driver.observed.clone())
    }
}

#[quint_run(
    spec = "docs/spec/apply.qnt",
    init = "replayInit",
    step = "replay",
    seed = "38",
    max_samples = 32,
    max_steps = 12
)]
fn replay_apply() -> impl Driver {
    Apply::default()
}
