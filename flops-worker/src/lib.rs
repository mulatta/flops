use std::collections::{BTreeMap, BTreeSet};

pub use flops_protocol::Refusal;
use serde::{Deserialize, Serialize};

pub const RECORD_FORMAT: u32 = 1;
pub const UNMANAGED_BOOT_FORMAT: u32 = 2;
pub const RECORD_FORMATS: [u32; 2] = [RECORD_FORMAT, UNMANAGED_BOOT_FORMAT];

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SessionId(String);

impl From<String> for SessionId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl SessionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct StorePath(String);

impl StorePath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for StorePath {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Machine {
    pub lock: Option<SessionId>,
    pub sessions: BTreeMap<SessionId, Session>,
    pub recovery: Recovery,
    pub record: Option<TrialRecord>,
    pub trial_roots: BTreeSet<StorePath>,
    pub paths: Paths,
}

impl Machine {
    pub fn new(paths: Paths, sessions: impl IntoIterator<Item = (SessionId, Session)>) -> Self {
        Self {
            lock: None,
            sessions: sessions.into_iter().collect(),
            recovery: Recovery::Idle,
            record: None,
            trial_roots: BTreeSet::new(),
            paths,
        }
    }

    fn without_record(&self) -> Result<(), Refusal> {
        require(self.record.is_none(), Refusal::TrialPending)
    }

    fn unlocked(&self) -> Result<(), Refusal> {
        require(self.lock.is_none(), Refusal::LockHeld)
    }

    fn locked_by(&self, id: &SessionId) -> Result<(), Refusal> {
        require(self.lock.as_ref() == Some(id), Refusal::LockNotOwned)
    }

    fn clean_sessions(&mut self, effects: &mut Vec<Effect>) {
        for (id, session) in &mut self.sessions {
            if !session.alive {
                if session.phase.staged() {
                    effects.push(Effect::DropRoots(RootOwner::Prepare(id.clone())));
                }
                session.phase = Phase::Idle;
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Session {
    pub target: StorePath,
    pub phase: Phase,
    pub alive: bool,
}

impl Session {
    pub fn new(target: StorePath) -> Self {
        Self {
            target,
            phase: Phase::Idle,
            alive: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Phase {
    Idle,
    Planning,
    Preparing { staged: bool },
    Ready,
    Trial(Trial),
    Committed,
    Recovering,
}

impl Phase {
    fn staged(&self) -> bool {
        matches!(self, Self::Preparing { staged: true } | Self::Ready)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct Confirmation {
    pub fresh: bool,
    pub token: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Trial {
    Inactive,
    Active {
        token: String,
        verification: Option<Verification>,
    },
    Confirmed(Confirmation),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Recovery {
    Idle,
    Recovering,
    Stuck,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Paths {
    pub booted: StorePath,
    pub current: StorePath,
    pub profile: StorePath,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TrialRecord {
    pub format: u32,
    pub target: StorePath,
    pub previous: Paths,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    Observe,
    PlanStart(SessionId),
    PlanEnd(SessionId),
    SessionStart(SessionId),
    Realise(SessionId),
    Prepared(SessionId),
    Abort(SessionId),
    Go(SessionId),
    Activate {
        id: SessionId,
        token: String,
        target_present: bool,
    },
    VerifyTrial {
        id: SessionId,
        verdict: Verification,
    },
    Confirm {
        id: SessionId,
        request: Confirmation,
    },
    Timeout(SessionId),
    Commit(SessionId),
    Recover,
    RecoverFailed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RootOwner {
    Prepare(SessionId),
    Trial,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Effect {
    AcquireLock(SessionId),
    ReleaseLock,
    DryActivate(StorePath),
    RealiseRooted {
        id: SessionId,
        target: StorePath,
    },
    ReportReady(SessionId),
    TakeRoots {
        owner: RootOwner,
        paths: BTreeSet<StorePath>,
    },
    WriteRecord(TrialRecord),
    Switch(StorePath),
    PublishToken(String),
    ClearToken,
    SetProfile(StorePath),
    RemoveRecord,
    DropRoots(RootOwner),
}

fn require(condition: bool, refusal: Refusal) -> Result<(), Refusal> {
    if condition { Ok(()) } else { Err(refusal) }
}

pub fn step(state: &Machine, event: Event) -> Result<(Machine, Vec<Effect>), Refusal> {
    use Effect::*;
    use Event::*;

    let mut next = state.clone();
    let mut effects = Vec::new();
    let id = match &event {
        Observe => return Ok((next, effects)),
        Recover | RecoverFailed => return recover(next, event == RecoverFailed),
        PlanStart(id)
        | PlanEnd(id)
        | SessionStart(id)
        | Realise(id)
        | Prepared(id)
        | Abort(id)
        | Go(id)
        | Activate { id, .. }
        | VerifyTrial { id, .. }
        | Confirm { id, .. }
        | Timeout(id)
        | Commit(id) => id,
    };
    let session = state.sessions.get(id).ok_or(Refusal::UnknownSession)?;
    let mut updated = session.clone();

    match &event {
        PlanStart(_) => {
            state.without_record()?;
            require(!session.alive, Refusal::SessionAlive)?;
            state.unlocked()?;
            next.clean_sessions(&mut effects);
            next.lock = Some(id.clone());
            updated.alive = true;
            updated.phase = Phase::Planning;
            effects.extend([AcquireLock(id.clone()), DryActivate(session.target.clone())]);
        }
        PlanEnd(_) => {
            require(session.phase == Phase::Planning, Refusal::WrongPhase)?;
            require(session.alive, Refusal::SessionDead)?;
            next.lock = None;
            updated = Session::new(session.target.clone());
            effects.push(ReleaseLock);
        }
        SessionStart(_) => {
            require(!session.alive, Refusal::SessionAlive)?;
            next.clean_sessions(&mut effects);
            updated.alive = true;
            updated.phase = Phase::Preparing { staged: false };
        }
        Realise(_) => {
            let Phase::Preparing { staged } = session.phase else {
                return Err(Refusal::WrongPhase);
            };
            require(session.alive, Refusal::SessionDead)?;
            require(!staged, Refusal::AlreadyStaged)?;
            updated.phase = Phase::Preparing { staged: true };
            effects.push(RealiseRooted {
                id: id.clone(),
                target: session.target.clone(),
            });
        }
        Prepared(_) => {
            let Phase::Preparing { staged } = session.phase else {
                return Err(Refusal::WrongPhase);
            };
            require(session.alive, Refusal::SessionDead)?;
            require(staged, Refusal::TargetNotStaged)?;
            state.without_record()?;
            state.unlocked()?;
            next.lock = Some(id.clone());
            updated.phase = Phase::Ready;
            effects.extend([AcquireLock(id.clone()), ReportReady(id.clone())]);
        }
        Abort(_) => {
            require(session.alive, Refusal::SessionDead)?;
            require(
                matches!(session.phase, Phase::Preparing { .. } | Phase::Ready),
                Refusal::WrongPhase,
            )?;
            updated = Session::new(session.target.clone());
            if session.phase.staged() {
                effects.push(DropRoots(RootOwner::Prepare(id.clone())));
            }
            if state.lock.as_ref() == Some(id) {
                next.lock = None;
                effects.push(ReleaseLock);
            }
        }
        Go(_) => {
            state.locked_by(id)?;
            require(session.phase == Phase::Ready, Refusal::WrongPhase)?;
            state.without_record()?;
            let record = TrialRecord {
                format: RECORD_FORMAT,
                target: session.target.clone(),
                previous: state.paths.clone(),
            };
            next.trial_roots = [
                &record.target,
                &record.previous.booted,
                &record.previous.current,
                &record.previous.profile,
            ]
            .into_iter()
            .cloned()
            .collect();
            next.record = Some(record.clone());
            updated.phase = Phase::Trial(Trial::Inactive);
            effects.extend([
                WriteRecord(record),
                TakeRoots {
                    owner: RootOwner::Trial,
                    paths: next.trial_roots.clone(),
                },
                DropRoots(RootOwner::Prepare(id.clone())),
            ]);
        }
        Activate {
            token,
            target_present,
            ..
        } => {
            state.locked_by(id)?;
            let Phase::Trial(trial) = &session.phase else {
                return Err(Refusal::WrongPhase);
            };
            require(*trial == Trial::Inactive, Refusal::AlreadyActivated)?;
            require(state.record.is_some(), Refusal::NoRecoveryNeeded)?;
            require(*target_present, Refusal::TargetMissing)?;
            require(!token.is_empty(), Refusal::MissingActivationToken)?;
            next.paths.current = session.target.clone();
            effects.push(Switch(session.target.clone()));
            updated.phase = Phase::Trial(Trial::Active {
                token: token.clone(),
                verification: None,
            });
        }
        VerifyTrial { verdict, .. } => {
            state.locked_by(id)?;
            let Phase::Trial(trial) = &mut updated.phase else {
                return Err(Refusal::WrongPhase);
            };
            match trial {
                Trial::Inactive => return Err(Refusal::TrialNotActivated),
                Trial::Active {
                    token,
                    verification,
                } if verification.is_none() => {
                    *verification = Some(*verdict);
                    if *verdict == Verification::Passed {
                        effects.push(PublishToken(token.clone()));
                    }
                }
                _ => return Err(Refusal::AlreadyVerified),
            }
        }
        Confirm { request, .. } => {
            state.locked_by(id)?;
            let Phase::Trial(trial) = &session.phase else {
                return Err(Refusal::WrongPhase);
            };
            let token = match trial {
                Trial::Inactive => return Err(Refusal::TrialNotActivated),
                Trial::Confirmed(_) => return Err(Refusal::AlreadyConfirmed),
                Trial::Active {
                    token,
                    verification: Some(Verification::Passed),
                } => token,
                Trial::Active { .. } => return Err(Refusal::TrialNotVerified),
            };
            require(
                request.fresh && request.token == *token,
                Refusal::InvalidConfirmation,
            )?;
            updated.phase = Phase::Trial(Trial::Confirmed(request.clone()));
        }
        Timeout(_) => {
            state.locked_by(id)?;
            let Phase::Trial(trial) = &session.phase else {
                return Err(Refusal::WrongPhase);
            };
            require(
                !matches!(trial, Trial::Confirmed(_)),
                Refusal::AlreadyConfirmed,
            )?;
            next.lock = None;
            next.recovery = Recovery::Recovering;
            updated.alive = false;
            updated.phase = Phase::Recovering;
            effects.extend([ClearToken, ReleaseLock]);
        }
        Commit(_) => {
            state.locked_by(id)?;
            let Phase::Trial(trial) = &session.phase else {
                return Err(Refusal::WrongPhase);
            };
            let Trial::Confirmed(_) = trial else {
                return Err(Refusal::ConfirmationMissing);
            };
            let record = next.record.take().ok_or(Refusal::NoRecoveryNeeded)?;
            next.paths.profile = record.target;
            next.lock = None;
            next.trial_roots.clear();
            updated.alive = false;
            updated.phase = Phase::Committed;
            effects.extend([
                SetProfile(next.paths.profile.clone()),
                RemoveRecord,
                DropRoots(RootOwner::Trial),
                ClearToken,
                ReleaseLock,
            ]);
        }
        Observe | Recover | RecoverFailed => unreachable!(),
    }
    next.sessions.insert(id.clone(), updated);
    Ok((next, effects))
}

fn recover(mut next: Machine, failed: bool) -> Result<(Machine, Vec<Effect>), Refusal> {
    let record = next.record.as_ref().ok_or(Refusal::NoRecoveryNeeded)?;
    require(next.recovery != Recovery::Stuck, Refusal::RecoveryStuck)?;
    next.unlocked()?;
    if !RECORD_FORMATS.contains(&record.format) {
        require(!failed, Refusal::UnknownRecordFormat)?;
        next.recovery = Recovery::Stuck;
        return Ok((next, Vec::new()));
    }
    if failed {
        next.recovery = Recovery::Stuck;
        return Ok((next, Vec::new()));
    }
    next.paths.current.clone_from(&record.previous.current);
    next.paths.profile.clone_from(&record.previous.profile);
    next.record = None;
    next.trial_roots.clear();
    next.recovery = Recovery::Idle;
    for session in next.sessions.values_mut() {
        if matches!(session.phase, Phase::Trial(_) | Phase::Recovering) {
            *session = Session::new(session.target.clone());
        }
    }
    let effects = vec![
        Effect::Switch(next.paths.current.clone()),
        Effect::SetProfile(next.paths.profile.clone()),
        Effect::RemoveRecord,
        Effect::DropRoots(RootOwner::Trial),
    ];
    Ok((next, effects))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verification {
    Passed,
    Failed,
}
