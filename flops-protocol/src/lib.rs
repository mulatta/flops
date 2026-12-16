use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bindings {
    pub target: String,
    pub host_key: String,
    pub current: String,
    pub profile: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Prediction {
    pub stop: Vec<String>,
    pub restart: Vec<String>,
    pub reload: Vec<String>,
    pub start: Vec<String>,
    pub other: Vec<String>,
}

pub type Readings = BTreeMap<String, Unit>;

#[derive(Debug, Deserialize, Serialize)]
pub struct Unit {
    pub invocation: Option<String>,
    pub reload: Option<String>,
    pub start: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Link {
    pub out: String,
    pub source: Option<String>,
    pub revision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Generation {
    pub number: u32,
    #[serde(flatten)]
    pub link: Link,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Nixos {
    pub booted: Link,
    pub boot_parts: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Tcp,
    Udp,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Owner {
    pub name: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Listener {
    pub protocol: Protocol,
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    pub port: u16,
    pub owners: Option<Vec<Owner>>,
}

#[derive(Debug, Copy, PartialEq, Eq, PartialOrd, Ord, Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Match,
    Unknown,
    Mismatch,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PortCheck {
    pub result: Verdict,
    pub ok: usize,
    pub missing: Vec<String>,
    pub unexpected: Vec<String>,
}

impl PortCheck {
    pub fn summary(&self) -> String {
        if self.result == Verdict::Unknown {
            return "unknown".into();
        }
        let n = self
            .missing
            .iter()
            .chain(&self.unexpected)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let suffix = if n == 1 { "" } else { "s" };
        format!("{} ok, {n} problem{suffix}", self.ok)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub current: String,
    pub reboot_required: bool,
    pub failed_units: Vec<String>,
    pub ports: PortCheck,
    pub restarts: BTreeMap<String, Verdict>,
    pub reloads: BTreeMap<String, Verdict>,
    pub result: Verdict,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub current: Link,
    pub booted: Option<Nixos>,
    pub profile: Option<u32>,
    pub generations: Vec<Generation>,
    pub boot_entry: Option<String>,
    pub trial: TrialStatus,
    pub failed_units: Vec<String>,
    pub listeners: Vec<Listener>,
    pub model: Option<String>,
    pub deriver: Option<String>,
    pub verification: Option<Verification>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrialStatus {
    Absent,
    Pending,
    UnknownFormat,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Test,
    Switch,
}

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ClosureStatus {
    Present,
    Substitute,
    Missing,
    Build { derivations: usize },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Closure {
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derivation: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Request {
    PlanProbe,
    InspectClosure(Closure),
    Stage(Closure),
    Plan {
        #[serde(flatten)]
        closure: Closure,
        current: String,
    },
    Prepare {
        bound: Bindings,
        mode: Mode,
        generation: Option<u32>,
        timeout: u32,
        predict: Prediction,
    },
    Go,
    Confirm {
        token: String,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Hello {
        protocol: u32,
    },
    Observed {
        observation: Box<Observation>,
    },
    PlanCurrent {
        current: String,
    },
    Planned {
        current: String,
        profile: Option<String>,
        prediction: Prediction,
    },
    Available,
    ClosureStatus {
        status: ClosureStatus,
    },
    Staged,
    Ready,
    Waiting {
        token: String,
        verification: Verification,
    },
    Challenge {
        token: String,
    },
    Accepted,
    End {
        deploy: String,
        result: ResultKind,
        generation: Option<u32>,
        reboot_required: Option<bool>,
        reason: Option<Failure>,
        #[serde(default)]
        verification: Option<Verification>,
        #[serde(default)]
        errors: Vec<Failure>,
    },
    Refused {
        error: Failure,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResultKind {
    Confirmed,
    RolledBack,
    Failed,
}

impl ResultKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::RolledBack => "rolled-back",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Failure {
    Locked,
    NeedsRoot,
    UnsupportedPlatform,
    VerificationFailed,
    BindingChanged,
    InvalidRequest,
    InvalidConfirmation,
    Interrupted,
    Timeout,
    UnknownRecordFormat,
    ProtocolMismatch,
    RecoveryIncomplete,
    Io { action: String, detail: String },
    Command { action: String, detail: String },
    Transition { error: Refusal },
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NeedsRoot => f.write_str("flops plan needs root on the machine"),
            Self::UnsupportedPlatform => f.write_str("This worker command requires NixOS."),
            Self::VerificationFailed => f.write_str("trial verification failed"),
            Self::Locked => f.write_str("Another deployment holds the machine lock."),
            Self::BindingChanged => f.write_str("The system paths changed after prediction."),
            Self::InvalidRequest => f.write_str("The worker received an invalid request."),
            Self::InvalidConfirmation => f.write_str("The confirmation token does not match the active trial."),
            Self::Interrupted => f.write_str("The previous trial was interrupted."),
            Self::Timeout => f.write_str("The trial timed out waiting for confirmation."),
            Self::UnknownRecordFormat => f.write_str("The worker does not recognize the trial record format."),
            Self::ProtocolMismatch => f.write_str("The worker protocol does not match this CLI. Deploy once with the flops that built the running system, or use `nixos-rebuild switch --target-host`."),
            Self::RecoveryIncomplete => f.write_str("Recovery did not restore the recorded system paths and generation."),
            Self::Io { action, detail } | Self::Command { action, detail } => {
                write!(f, "The worker could not {action} ({detail}).")
            }
            Self::Transition { error } => error.fmt(f),
        }
    }
}

impl std::error::Error for Failure {}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Refusal {
    UnknownSession,
    SessionAlive,
    SessionDead,
    WrongPhase,
    LockHeld,
    LockNotOwned,
    TrialPending,
    AlreadyStaged,
    TargetNotStaged,
    TargetMissing,
    MissingActivationToken,
    AlreadyActivated,
    TrialNotActivated,
    AlreadyVerified,
    TrialNotVerified,
    AlreadyConfirmed,
    InvalidConfirmation,
    ConfirmationMissing,
    NoRecoveryNeeded,
    RecoveryStuck,
    UnknownRecordFormat,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownSession => "The session does not exist.",
            Self::SessionAlive => "The session is already running.",
            Self::SessionDead => "The session is no longer running.",
            Self::WrongPhase => "The session is in the wrong phase for this action.",
            Self::LockHeld => "Another operation holds the machine lock.",
            Self::LockNotOwned => "The session does not hold the machine lock.",
            Self::TrialPending => "A pending trial record blocks this action.",
            Self::AlreadyStaged => "The session has already staged its target.",
            Self::TargetNotStaged => "The session has not staged its target.",
            Self::TargetMissing => "The trial target is missing from the store.",
            Self::MissingActivationToken => "Activation requires a nonempty token.",
            Self::AlreadyActivated => "The session has already activated its trial.",
            Self::TrialNotActivated => "The session has not activated its trial.",
            Self::AlreadyVerified => "The session has already checked its trial.",
            Self::TrialNotVerified => "The trial has not passed verification.",
            Self::AlreadyConfirmed => "The trial has already been confirmed.",
            Self::InvalidConfirmation => {
                "Confirmation requires a fresh connection and the current token."
            }
            Self::ConfirmationMissing => "The trial has not been confirmed.",
            Self::NoRecoveryNeeded => "There is no trial record to recover.",
            Self::RecoveryStuck => "Recovery is blocked by an earlier failure.",
            Self::UnknownRecordFormat => "The worker does not recognize the trial record format.",
        })
    }
}

impl std::error::Error for Refusal {}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Firewall {
    #[serde(default)]
    pub enable: bool,
    #[serde(flatten)]
    pub ports: Ports,
    #[serde(default)]
    pub interfaces: BTreeMap<String, Ports>,
    #[serde(default)]
    pub trusted_interfaces: Vec<String>,
    #[serde(default)]
    pub unmodeled: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ports {
    #[serde(default)]
    pub tcp: Vec<u16>,
    #[serde(default)]
    pub udp: Vec<u16>,
    #[serde(default)]
    pub tcp_ranges: Vec<Range>,
    #[serde(default)]
    pub udp_ranges: Vec<Range>,
}

#[derive(Debug, Deserialize)]
pub struct Range {
    pub from: u16,
    pub to: u16,
}
