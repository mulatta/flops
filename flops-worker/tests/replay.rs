use std::collections::{BTreeMap, BTreeSet};

use flops_worker::{
    Confirmation, Effect, Event, Machine, Paths, Phase, Recovery, Refusal, RootOwner, Session,
    SessionId, StorePath, Trial, TrialRecord, Verification, step,
};
use quint_connect::{Config, Driver, Result, State, Step, quint_run};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "tag")]
enum ModelPhase {
    Idle,
    Planning,
    Preparing,
    Ready,
    Trial,
    Committed,
    Recovering,
    Stuck,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "tag")]
enum ModelVerdict {
    Unchecked,
    Passed,
    Failed,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ModelSession {
    phase: ModelPhase,
    alive: bool,
    staged: bool,
    prepare_roots: BTreeSet<StorePath>,
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ModelMachine {
    lock: String,
    sessions: BTreeMap<String, ModelSession>,
    recovery: ModelPhase,
    record: TrialRecord,
    trial_roots: BTreeSet<StorePath>,
    token: String,
    verdict: ModelVerdict,
    confirmation: Confirmation,
    committed_with_token: bool,
    interpreted_format: u32,
    store: BTreeSet<StorePath>,
    paths: Paths,
}

fn original() -> Paths {
    Paths {
        booted: "B".to_owned().into(),
        current: "C".to_owned().into(),
        profile: "P".to_owned().into(),
    }
}

fn initial() -> Machine {
    Machine::new(
        original(),
        [("one", "T1"), ("two", "T2")]
            .map(|(id, target)| (id.to_owned().into(), Session::new(target.to_owned().into()))),
    )
}

struct Replay {
    machine: Machine,
    default_id: Option<&'static str>,
    store: BTreeSet<StorePath>,
    committed_with_token: bool,
    interpreted_format: u32,
}

impl Replay {
    fn new(default_id: Option<&'static str>) -> Self {
        Self {
            machine: initial(),
            default_id,
            store: ["B", "C", "P", "T1", "T2"]
                .map(|path| StorePath::from(path.to_owned()))
                .into(),
            committed_with_token: true,
            interpreted_format: 0,
        }
    }

    fn apply(&mut self, event: Event) -> Result {
        let (machine, effects) = step(&self.machine, event.clone())?;
        for effect in effects {
            if let Effect::RealiseRooted { target, .. } = effect {
                self.store.insert(target);
            }
        }
        match event {
            Event::Commit(id) => {
                self.committed_with_token = matches!(
                    &self.machine.sessions[&id].phase,
                    Phase::Trial(Trial::Confirmed(request)) if request.fresh && request.token == "current"
                );
            }
            Event::Recover | Event::RecoverFailed => {
                let format = self.machine.record.as_ref().unwrap().format;
                if matches!(format, 1 | 2) {
                    self.interpreted_format = format;
                }
            }
            _ => {}
        }
        self.machine = machine;
        Ok(())
    }

    fn id(&self, id: Option<String>) -> Result<SessionId> {
        id.or_else(|| self.default_id.map(String::from))
            .map(SessionId::from)
            .ok_or_else(|| std::io::Error::other("Missing session pick.").into())
    }

    fn crash(&mut self, id: &SessionId) {
        self.machine.sessions.get_mut(id).unwrap().alive = false;
        if self.machine.lock.as_ref() == Some(id) {
            self.machine.lock = None;
            if let Phase::Trial(trial) = &mut self.machine.sessions.get_mut(id).unwrap().phase {
                *trial = Trial::Inactive;
            }
        }
    }

    fn reboot(&mut self) {
        self.machine.lock = None;
        self.machine.sessions = initial().sessions;
        self.machine.recovery = Recovery::Idle;
        self.machine.paths.booted = self.machine.paths.profile.clone();
        self.machine.paths.current = self.machine.paths.profile.clone();
    }
}

impl Driver for Replay {
    type State = ModelMachine;

    fn config() -> Config {
        Config {
            state: &["workerFixed::worker::machine"],
            ..Config::default()
        }
    }

    fn step(&mut self, transition: &Step) -> Result {
        let id = || self.id(pick(transition, "id")?);
        let event = match transition.action_taken.as_str() {
            "replayInit" => {
                *self = Self::new(self.default_id);
                return Ok(());
            }
            "recordInit" => {
                *self = Self::new(self.default_id);
                self.machine.record = Some(TrialRecord {
                    format: required_pick(transition, "format")?,
                    target: "T1".to_owned().into(),
                    previous: original(),
                });
                self.machine.trial_roots = ["T1".to_owned().into(), "C".to_owned().into()].into();
                return Ok(());
            }
            "gc" => {
                let path: StorePath = required_pick(transition, "path")?;
                assert!(self.store.remove(&path));
                return Ok(());
            }
            "crash" => {
                self.crash(&id()?);
                return Ok(());
            }
            "reboot" => {
                self.reboot();
                return Ok(());
            }
            "observe" => Event::Observe,
            "planStart" => Event::PlanStart(id()?),
            "planEnd" => Event::PlanEnd(id()?),
            "sessionStart" => Event::SessionStart(id()?),
            "realise" => Event::Realise(id()?),
            "prepared" => Event::Prepared(id()?),
            "abort" => Event::Abort(id()?),
            "go" => Event::Go(id()?),
            "activate" => Event::Activate {
                id: id()?,
                token: "current".into(),
                target_present: self
                    .machine
                    .record
                    .as_ref()
                    .is_some_and(|record| self.store.contains(&record.target)),
            },
            "verifyTrial" => Event::VerifyTrial {
                id: id()?,
                verdict: match required_pick(transition, "verdict")? {
                    ModelVerdict::Passed => Verification::Passed,
                    ModelVerdict::Failed => Verification::Failed,
                    ModelVerdict::Unchecked => {
                        return Err(
                            std::io::Error::other("Quint picked an unchecked verdict.").into()
                        );
                    }
                },
            },
            "confirm" => Event::Confirm {
                id: id()?,
                request: pick(transition, "request")?.unwrap_or_else(|| Confirmation {
                    fresh: true,
                    token: "current".into(),
                }),
            },
            "timeout" => Event::Timeout(id()?),
            "commit" => Event::Commit(id()?),
            "recover" => Event::Recover,
            "recoverFailed" => Event::RecoverFailed,
            action => {
                let message = format!("Unknown Quint action {action}.");
                return Err(std::io::Error::other(message).into());
            }
        };
        self.apply(event)
    }
}

fn pick<T: serde::de::DeserializeOwned>(step: &Step, name: &str) -> Result<Option<T>> {
    Ok(step
        .nondet_picks
        .get(name)
        .cloned()
        .map(T::deserialize)
        .transpose()?)
}

fn required_pick<T: serde::de::DeserializeOwned>(step: &Step, name: &str) -> Result<T> {
    pick(step, name)?
        .ok_or_else(|| std::io::Error::other(format!("Missing Quint pick {name}.")).into())
}

impl State<Replay> for ModelMachine {
    fn from_driver(driver: &Replay) -> Result<Self> {
        let m = &driver.machine;
        let mut token = String::new();
        let mut verdict = ModelVerdict::Unchecked;
        let mut confirmation = Confirmation {
            fresh: false,
            token: String::new(),
        };
        let sessions = m
            .sessions
            .iter()
            .map(|(id, s)| {
                let (phase, staged) = match &s.phase {
                    Phase::Idle => (ModelPhase::Idle, false),
                    Phase::Planning => (ModelPhase::Planning, false),
                    Phase::Preparing { staged } => (ModelPhase::Preparing, *staged),
                    Phase::Ready => (ModelPhase::Ready, true),
                    Phase::Trial(trial) => {
                        match trial {
                            Trial::Inactive => {}
                            Trial::Active {
                                token: current,
                                verification,
                            } => {
                                token.clone_from(current);
                                verdict = match verification {
                                    None => ModelVerdict::Unchecked,
                                    Some(Verification::Passed) => ModelVerdict::Passed,
                                    Some(Verification::Failed) => ModelVerdict::Failed,
                                };
                            }
                            Trial::Confirmed(request) => {
                                token.clone_from(&request.token);
                                verdict = ModelVerdict::Passed;
                                confirmation = request.clone();
                            }
                        }
                        (ModelPhase::Trial, false)
                    }
                    Phase::Committed => (ModelPhase::Committed, false),
                    Phase::Recovering => (ModelPhase::Recovering, false),
                };
                let prepare_roots = if staged {
                    [s.target.clone()].into()
                } else {
                    BTreeSet::new()
                };
                (
                    id.as_str().to_owned(),
                    ModelSession {
                        phase,
                        alive: s.alive,
                        staged,
                        prepare_roots,
                    },
                )
            })
            .collect();
        Ok(Self {
            lock: m.lock.as_ref().map_or("", SessionId::as_str).to_owned(),
            sessions,
            recovery: match m.recovery {
                Recovery::Idle => ModelPhase::Idle,
                Recovery::Recovering => ModelPhase::Recovering,
                Recovery::Stuck => ModelPhase::Stuck,
            },
            record: m.record.clone().unwrap_or_else(|| TrialRecord {
                format: 0,
                target: String::new().into(),
                previous: original(),
            }),
            trial_roots: m.trial_roots.clone(),
            token,
            verdict,
            confirmation,
            committed_with_token: driver.committed_with_token,
            interpreted_format: driver.interpreted_format,
            store: driver.store.clone(),
            paths: m.paths.clone(),
        })
    }
}

#[quint_run(
    spec = "../docs/spec/worker.qnt",
    main = "workerFixed",
    init = "replayInit",
    step = "replay",
    seed = "38",
    max_samples = 32,
    max_steps = 12
)]
fn replay_trial() -> impl Driver {
    Replay::new(Some("one"))
}

#[quint_run(
    spec = "../docs/spec/worker.qnt",
    main = "workerFixed",
    seed = "38",
    max_samples = 96,
    max_steps = 64
)]
fn replay_full_relation() -> impl Driver {
    Replay::new(None)
}

#[quint_run(
    spec = "../docs/spec/worker.qnt",
    main = "workerFixed",
    init = "replayInit",
    step = "replayOverlap",
    seed = "38",
    max_samples = 128,
    max_steps = 80
)]
fn replay_overlapping_sessions() -> impl Driver {
    Replay::new(None)
}

#[quint_run(
    spec = "../docs/spec/worker.qnt",
    main = "workerFixed",
    step = "replayPlan",
    seed = "38",
    max_samples = 1,
    max_steps = 4
)]
fn replay_plan() -> impl Driver {
    Replay::new(Some("one"))
}

#[test]
fn trial_effects_keep_paths_rooted_until_profile_update() -> Result {
    use flops_worker::RootOwner;

    let mut machine = initial();
    let id = SessionId::from("one".to_owned());
    let target = StorePath::from("T1".to_owned());
    for event in [
        Event::SessionStart(id.clone()),
        Event::Realise(id.clone()),
        Event::Prepared(id.clone()),
    ] {
        (machine, _) = step(&machine, event)?;
    }
    let (trial, effects) = step(&machine, Event::Go(id.clone()))?;
    assert_eq!(
        effects,
        [
            Effect::WriteRecord(TrialRecord {
                format: 1,
                target: target.clone(),
                previous: original()
            }),
            Effect::TakeRoots {
                owner: RootOwner::Trial,
                paths: [
                    "B".to_owned().into(),
                    "C".to_owned().into(),
                    "P".to_owned().into(),
                    target.clone()
                ]
                .into()
            },
            Effect::DropRoots(RootOwner::Prepare(id.clone())),
        ]
    );
    let (trial, _) = step(
        &trial,
        Event::Activate {
            id: id.clone(),
            token: "current".into(),
            target_present: true,
        },
    )?;
    let request = Confirmation {
        fresh: true,
        token: "stale".into(),
    };
    assert_eq!(
        step(
            &trial,
            Event::Confirm {
                id: id.clone(),
                request: request.clone()
            }
        ),
        Err(Refusal::TrialNotVerified)
    );
    let (trial, _) = step(
        &trial,
        Event::VerifyTrial {
            id: id.clone(),
            verdict: Verification::Passed,
        },
    )?;
    assert_eq!(
        step(
            &trial,
            Event::Confirm {
                id: id.clone(),
                request
            }
        ),
        Err(Refusal::InvalidConfirmation)
    );
    let (trial, _) = step(
        &trial,
        Event::Confirm {
            id: id.clone(),
            request: Confirmation {
                fresh: true,
                token: "current".into(),
            },
        },
    )?;
    assert_eq!(
        step(&trial, Event::Timeout(id.clone())),
        Err(Refusal::AlreadyConfirmed)
    );
    let (_, effects) = step(&trial, Event::Commit(id))?;
    assert!(effects.starts_with(&[
        Effect::SetProfile(target),
        Effect::RemoveRecord,
        Effect::DropRoots(RootOwner::Trial)
    ]));
    Ok(())
}

#[test]
fn activation_requires_observed_target_presence() -> Result {
    let mut machine = initial();
    let id = SessionId::from("one".to_owned());
    for event in [
        Event::SessionStart(id.clone()),
        Event::Realise(id.clone()),
        Event::Prepared(id.clone()),
        Event::Go(id.clone()),
    ] {
        (machine, _) = step(&machine, event)?;
    }
    assert_eq!(
        step(
            &machine,
            Event::Activate {
                id: id.clone(),
                token: "current".into(),
                target_present: false,
            },
        ),
        Err(Refusal::TargetMissing),
    );
    assert!(
        step(
            &machine,
            Event::Activate {
                id,
                token: "current".into(),
                target_present: true,
            },
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn fleet_no_barrier_counterexample_aborts_prepared_roots() -> Result {
    let id = SessionId::from("one".to_owned());
    let mut alpha = initial();
    let mut beta = initial();
    (alpha, _) = step(&alpha, Event::SessionStart(id.clone()))?;
    (beta, _) = step(&beta, Event::SessionStart(id.clone()))?;
    (alpha, _) = step(&alpha, Event::Realise(id.clone()))?;
    (alpha, _) = step(&alpha, Event::Prepared(id.clone()))?;

    assert_eq!(alpha.sessions[&id].phase, Phase::Ready);
    assert_eq!(beta.sessions[&id].phase, Phase::Preparing { staged: false });
    let (beta, failed) = step(&beta, Event::Abort(id.clone()))?;
    let (alpha, aborted) = step(&alpha, Event::Abort(id.clone()))?;
    assert!(failed.is_empty());
    assert_eq!(
        aborted,
        [
            Effect::DropRoots(RootOwner::Prepare(id.clone())),
            Effect::ReleaseLock
        ]
    );
    for machine in [alpha, beta] {
        assert_eq!(machine.sessions[&id].phase, Phase::Idle);
        assert_eq!(machine.paths, original());
        assert!(machine.record.is_none());
    }
    Ok(())
}
