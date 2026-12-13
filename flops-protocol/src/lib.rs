use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;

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

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrialObservation {
    pub current: String,
    pub booted: String,
    pub boot_parts: Vec<String>,
    pub failed_units: Vec<String>,
    pub sockets: String,
    pub interfaces: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Test,
    Switch,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Request {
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
    Available,
    Ready,
    Waiting {
        token: String,
        before: Readings,
        after: Readings,
    },
    Challenge {
        token: String,
        observation: TrialObservation,
    },
    Accepted,
    End {
        deploy: String,
        result: ResultKind,
        generation: Option<u32>,
        reboot_required: Option<bool>,
        reason: Option<Failure>,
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

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Failure {
    Locked,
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
