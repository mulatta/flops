use std::{
    fs::{self, DirBuilder, File, OpenOptions, TryLockError},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use flops_protocol::{
    Bindings, Closure, ClosureStatus, Event, Failure, Generation, Link, Mode, Nixos, Observation,
    Prediction, Readings, ResultKind, TrialStatus, Unit, Verdict,
};
use flops_worker::{
    Confirmation, Effect, Event as Input, Machine, Paths, RECORD_FORMATS, Refusal, RootOwner,
    Session, SessionId, StorePath, TrialRecord, UNMANAGED_BOOT_FORMAT, Verification, step,
};
use serde::{Deserialize, Serialize};

const STATE: &str = "/var/lib/flops";
const RUN: &str = "/run/flops";
const PENDING: &str = "/var/lib/flops/pending";
const TRIAL_ROOTS: &str = "/var/lib/flops/roots";
const SESSIONS: &str = "/run/flops/sessions";
const LOCK: &str = "/run/flops/lock";
const PROFILE: &str = "/nix/var/nix/profiles/system";
const BOOT: &str = "/var/lib/flops/boot";
const CURRENT: &str = "/run/current-system";
const BOOTED: &str = "/run/booted-system";
const TOKEN: &str = "/run/flops/token";
const REPLY: &str = "/run/flops/confirmation";
const CONFIRM_LOCK: &str = "/run/flops/confirm.lock";
const WORKER_LINK: &str = "/run/flops/worker";
const ACTIVATION: &str = "/var/lib/flops/activation";
const UNITS_LOAD: &str = "/run/systemd/systemd-units-load";
const UNITS_FAILED: [&str; 2] = [
    "the following units failed",
    "the following user units failed",
];
const ACTIVATION_FAILED: [&str; 4] = [
    "Failed to run activate script",
    "Unable to list users with logind",
    "user activation for",
    "failed to stat /run/user/",
];
const SNIPPET_FAILED: [&str; 2] = ["Activation script snippet '", "' failed ("];

#[derive(Debug, Clone, Deserialize, Serialize)]
struct Record {
    trial: TrialRecord,
    id: String,
    generation: Option<u32>,
    boot: String,
    #[serde(default)]
    loader: Option<Loader>,
    phase: RecordPhase,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Loader {
    Grub { config: String },
    SystemdBoot { loader: String, entries: String },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "phase", rename_all = "kebab-case")]
enum RecordPhase {
    PreparingRoots,
    Trial,
    Installing { newest: u32 },
}

pub struct Driver {
    machine_lock: Option<File>,
    session_lock: Option<File>,
    id: Option<SessionId>,
    machine: Option<Machine>,
    record: Option<Record>,
    request: Option<Deployment>,
    reboot_required: bool,
    verification: Option<flops_protocol::Verification>,
    prediction: Option<Prediction>,
    expected_current: Option<String>,
    plan_profile: Option<String>,
    closure: Option<Closure>,
}

struct Deployment {
    bound: Bindings,
    mode: Mode,
    generation: Option<u32>,
}

pub fn io_error(action: &str, error: impl ToString) -> Failure {
    Failure::Io {
        action: action.into(),
        detail: error.to_string(),
    }
}

fn io<T>(action: &str, result: io::Result<T>) -> Result<T, Failure> {
    result.map_err(|e| io_error(action, e))
}

fn missing<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove(path: impl AsRef<Path>) -> Result<(), Failure> {
    io("remove a state file", missing(fs::remove_file(path))).map(drop)
}

fn remove_dir(path: impl AsRef<Path>) -> Result<(), Failure> {
    io("remove a root directory", missing(fs::remove_dir_all(path))).map(drop)
}

fn text(path: impl AsRef<Path>) -> Result<String, Failure> {
    io("resolve a system path", fs::canonicalize(path)).map(|p| p.to_string_lossy().into_owned())
}

fn read_link(path: &str) -> Result<Option<String>, Failure> {
    io("read a system link", missing(fs::read_link(path)))
        .map(|link| link.map(|p| p.to_string_lossy().into_owned()))
}

fn lock_file(path: impl AsRef<Path>) -> Result<File, Failure> {
    io(
        "open a lock",
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path),
    )
}

fn try_lock(file: &File) -> Result<bool, Failure> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(e)) => Err(io_error("lock a file", e)),
    }
}

fn lock(path: impl AsRef<Path>) -> Result<File, Failure> {
    let file = lock_file(path)?;
    io("lock a file", file.lock())?;
    Ok(file)
}

fn random() -> Result<String, Failure> {
    let mut bytes = [0; 32];
    io(
        "generate a trial identifier",
        File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)),
    )?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn atomic_write(path: &str, bytes: &[u8]) -> Result<(), Failure> {
    let temporary = format!("{path}.new");
    let mut file = io("create a state file", File::create(&temporary))?;
    io("write a state file", file.write_all(bytes))?;
    io("sync a state file", file.sync_all())?;
    io("publish a state file", fs::rename(temporary, path))?;
    sync_dir(Path::new(path).parent().unwrap())
}

fn sync_dir(path: &Path) -> Result<(), Failure> {
    io(
        "sync a state directory",
        File::open(path).and_then(|file| file.sync_all()),
    )
}

fn save(record: &Record) -> Result<(), Failure> {
    let bytes = serde_json::to_vec(record).map_err(|e| io_error("encode the trial record", e))?;
    atomic_write(PENDING, &bytes)
}

fn read_record() -> Result<Option<Record>, Failure> {
    io("read the trial record", missing(fs::read(PENDING)))?
        .map(|bytes| decode(&bytes))
        .transpose()
}

fn decode(bytes: &[u8]) -> Result<Record, Failure> {
    #[derive(Deserialize)]
    struct Envelope {
        trial: Format,
    }
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }

    let envelope: Envelope =
        serde_json::from_slice(bytes).map_err(|_| Failure::UnknownRecordFormat)?;
    if !RECORD_FORMATS.contains(&envelope.trial.format) {
        return Err(Failure::UnknownRecordFormat);
    }
    serde_json::from_slice(bytes).map_err(|e| io_error("decode the trial record", e))
}

fn output(action: &str, command: &mut Command, success: &[i32]) -> Result<Output, Failure> {
    let result = io(action, command.stdin(Stdio::null()).output())?;
    if result
        .status
        .code()
        .is_some_and(|code| success.contains(&code))
    {
        return Ok(result);
    }
    Err(failure(action, &result))
}

fn failure(action: &str, result: &Output) -> Failure {
    let err = String::from_utf8_lossy(&result.stderr);
    let out = String::from_utf8_lossy(&result.stdout);
    let detail = [err.trim(), out.trim()]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Failure::Command {
        action: action.into(),
        detail: format!("{}: {}", result.status, detail.trim()),
    }
}

fn install(path: &StorePath) -> Result<bool, Failure> {
    output(
        "install the boot entry",
        Command::new(format!("{}/bin/switch-to-configuration", path.as_str())).arg("boot"),
        &[0, 100],
    )
    .map(|out| out.status.code() == Some(100))
}

fn activate(target: &StorePath, marker: &str, id: &str) -> Result<Output, Failure> {
    atomic_write(marker, format!("{id} {}\n", target.as_str()).as_bytes())?;
    io(
        "activate the system",
        Command::new(format!("{}/bin/switch-to-configuration", target.as_str()))
            .arg("test")
            .stdin(Stdio::null())
            .output(),
    )
}

fn nix_env(args: &[&str]) -> Result<(), Failure> {
    output(
        "update the system profile",
        Command::new("nix-env").args(["-p", PROFILE]).args(args),
        &[0],
    )
    .map(drop)
}

fn parse_generation(link: &str) -> Option<u32> {
    Path::new(link)
        .file_name()?
        .to_str()?
        .strip_prefix("system-")?
        .strip_suffix("-link")?
        .parse()
        .ok()
}

fn generation() -> Result<Option<u32>, Failure> {
    Ok(read_link(PROFILE)?.as_deref().and_then(parse_generation))
}

fn generations() -> Result<Vec<u32>, Failure> {
    let mut numbers = Vec::new();
    for entry in io(
        "list system generations",
        fs::read_dir(Path::new(PROFILE).parent().unwrap()),
    )? {
        let entry = io("list a system generation", entry)?;
        if let Some(number) = parse_generation(&entry.file_name().to_string_lossy())
            && io("inspect a system generation", entry.file_type())?.is_symlink()
        {
            numbers.push(number);
        }
    }
    Ok(numbers)
}

fn profile() -> Result<Option<String>, Failure> {
    io(
        "resolve the system profile",
        missing(fs::canonicalize(PROFILE)),
    )
    .map(|p| p.map(|p| p.to_string_lossy().into_owned()))
}

fn paths() -> Result<Paths, Failure> {
    let current = text(CURRENT)?;
    Ok(Paths {
        booted: text(BOOTED)?.into(),
        profile: profile()?.unwrap_or_else(|| current.clone()).into(),
        current: current.into(),
    })
}

fn boot() -> Result<String, Failure> {
    read_link(BOOT)?.ok_or_else(|| io_error("read the boot entry", "the boot record is missing"))
}

fn roots(owner: &RootOwner) -> PathBuf {
    match owner {
        RootOwner::Prepare(id) => Path::new(SESSIONS).join(id.as_str()).join("roots"),
        RootOwner::Trial => TRIAL_ROOTS.into(),
    }
}

fn realise(path: &StorePath, root: &Path) -> Result<(), Failure> {
    output(
        "realise and root the system",
        Command::new("nix-store")
            .arg("--realise")
            .arg(path.as_str())
            .arg("--add-root")
            .arg(root)
            .arg("--indirect"),
        &[0],
    )
    .map(drop)
}

fn realise_output(target: &str, drv: &str, root: &Path) -> Result<(), Failure> {
    realise(&format!("{drv}!out").into(), root)?;
    if text(root)? == target {
        Ok(())
    } else {
        Err(Failure::InvalidRequest)
    }
}

fn validate_closure(closure: &Closure) -> Result<(), Failure> {
    if valid_store_path(&closure.target)
        && !closure.target.ends_with(".drv")
        && closure
            .derivation
            .as_ref()
            .is_none_or(|path| valid_store_path(path) && path.ends_with(".drv"))
    {
        Ok(())
    } else {
        Err(Failure::InvalidRequest)
    }
}

pub fn inspect_closure(closure: &Closure) -> Result<ClosureStatus, Failure> {
    validate_closure(closure)?;
    let drv = closure
        .derivation
        .as_ref()
        .map(|path| format!("{path}!out"));
    let candidate = drv.as_deref().unwrap_or(&closure.target);
    let result = output(
        "query missing store paths",
        Command::new("nix-store")
            .args([
                "--realise",
                "--dry-run",
                "--log-format",
                "raw",
                "--option",
                "print-missing",
                "true",
                candidate,
            ])
            .env("LC_ALL", "C"),
        &[0],
    )?;
    Ok(closure_status(&String::from_utf8_lossy(&result.stderr)))
}

fn closure_status(stderr: &str) -> ClosureStatus {
    if stderr
        .lines()
        .any(|line| line.starts_with("don't know how to build these paths"))
    {
        return ClosureStatus::Missing;
    }
    let mut lines = stderr.lines();
    while let Some(line) = lines.next() {
        if line.ends_with("will be built:") {
            let derivations = lines
                .take_while(|line| line.starts_with("  /nix/store/"))
                .count();
            return ClosureStatus::Build { derivations };
        }
        if line.contains("will be fetched (") {
            return ClosureStatus::Substitute;
        }
    }
    ClosureStatus::Present
}

fn initialize() -> Result<(), Failure> {
    for path in [STATE, RUN, SESSIONS] {
        io(
            "create a state directory",
            DirBuilder::new().recursive(true).mode(0o700).create(path),
        )?;
    }
    Ok(())
}

fn register(id: &SessionId) -> Result<File, Failure> {
    let _registry = lock(Path::new(RUN).join("sessions.lock"))?;
    for entry in io("list worker sessions", fs::read_dir(SESSIONS))? {
        let entry = io("read a session entry", entry)?;
        let session = lock_file(entry.path().join("lock"))?;
        if try_lock(&session)? {
            remove_dir(entry.path())?;
        }
    }
    let directory = Path::new(SESSIONS).join(id.as_str());
    io("create the worker session", fs::create_dir(&directory))?;
    lock(directory.join("lock"))
}

fn valid_store_path(path: &str) -> bool {
    let Some(name) = path.strip_prefix("/nix/store/") else {
        return false;
    };
    let Some((hash, name)) = name.split_once('-') else {
        return false;
    };
    hash.len() == 32
        && hash
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-._?=".contains(&b))
}

fn executable() -> Result<PathBuf, Failure> {
    io("locate the running worker", std::env::current_exe())
}

pub fn launch() -> Result<(), Failure> {
    let id = random()?;
    let status = io(
        "run the transient deployment unit",
        Command::new("systemd-run")
            .args([
                "--quiet",
                "--collect",
                "--pipe",
                "--wait",
                "--service-type=exec",
                "--setenv=PATH=/run/current-system/sw/bin",
            ])
            .arg(format!("--unit=flops-session-{id}"))
            .arg(executable()?)
            .arg("--session-child")
            .status(),
    )?;
    if status.success() {
        Ok(())
    } else {
        Err(Failure::Command {
            action: "run the transient deployment unit".into(),
            detail: status.to_string(),
        })
    }
}

fn start_recovery(id: &SessionId) -> Result<(), Failure> {
    output(
        "start recovery",
        Command::new("systemd-run")
            .args([
                "--quiet",
                "--collect",
                "--service-type=exec",
                "--setenv=PATH=/run/current-system/sw/bin",
            ])
            .arg(format!("--unit=flops-recover-{}", id.as_str()))
            .arg(executable()?)
            .arg("recover"),
        &[0],
    )
    .map(drop)
}

fn clear_token() -> Result<(), Failure> {
    let _guard = lock(CONFIRM_LOCK)?;
    remove(TOKEN)?;
    remove(REPLY)?;
    remove(WORKER_LINK)
}

pub fn read_token() -> Option<String> {
    fs::read_to_string(TOKEN)
        .ok()
        .map(|token| token.trim_end().to_owned())
}

pub fn confirm(token: &str) -> Result<(), Failure> {
    let _guard = lock(CONFIRM_LOCK)?;
    if read_token().as_deref() != Some(token) {
        return Err(Failure::InvalidConfirmation);
    }
    atomic_write(REPLY, token.as_bytes())
}

fn inspect(program: &str, args: &[&str]) -> Result<String, Failure> {
    output(program, Command::new(program).args(args), &[0])
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn required_link(path: &str) -> Result<String, Failure> {
    read_link(path)?.ok_or_else(|| io_error("read a system link", format!("{path} has no target")))
}

fn system_link(out: String) -> Result<Link, Failure> {
    let source = read_link(&format!("{out}/flops/source"))?;
    let revision = io(
        "read the revision",
        missing(fs::read_to_string(format!("{out}/flops/revision"))),
    )?
    .and_then(|text| {
        let line = text.lines().next()?.trim();
        let commit = line.strip_suffix("-dirty").unwrap_or(line);
        (!commit.is_empty() && commit.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| line.to_owned())
    });
    Ok(Link {
        out,
        source,
        revision,
    })
}

fn darwin_listeners() -> Result<Vec<flops_protocol::Listener>, Failure> {
    let mut listeners = Vec::new();
    for args in [&["-iTCP", "-sTCP:LISTEN"][..], &["-iUDP"][..]] {
        let out = output(
            "list sockets",
            Command::new("lsof").args(["-nP", "+c", "0"]).args(args),
            &[0, 1],
        )?;
        if out.status.code() == Some(1) && !out.stderr.is_empty() {
            return Err(io_error(
                "list sockets",
                String::from_utf8_lossy(&out.stderr).trim(),
            ));
        }
        listeners.extend(
            crate::listener::lsof(&String::from_utf8_lossy(&out.stdout))
                .map_err(|e| io_error("parse sockets", e))?,
        );
    }
    let mut device = "";
    let interfaces = inspect("ifconfig", &[])?;
    let interfaces = interfaces
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let first = fields.next()?;
            if !line.starts_with(char::is_whitespace) {
                device = first.trim_end_matches(':');
            }
            matches!(first, "inet" | "inet6")
                .then(|| format!("{device} {}", fields.next().unwrap_or_default()))
        })
        .collect::<Vec<_>>()
        .join("\n");
    crate::listener::name_interfaces(&mut listeners, &interfaces);
    Ok(listeners)
}

fn observation() -> Result<Observation, Failure> {
    let current = system_link(required_link(CURRENT)?)?;
    let profile = generation()?;
    let mut history = Vec::new();
    for number in generations()? {
        let path = format!("{PROFILE}-{number}-link");
        if let Some(out) = read_link(&path)? {
            history.push(Generation {
                number,
                link: system_link(out)?,
            });
        }
    }
    history.sort_by_key(|g| g.number);
    let (booted, failed_units, listeners, boot_entry, trial) = if cfg!(target_os = "linux") {
        let booted = system_link(required_link(BOOTED)?)?;
        let mut boot_parts = Vec::new();
        for part in ["kernel", "initrd", "kernel-modules"] {
            if read_link(&format!("{}/{part}", current.out))?
                != read_link(&format!("{}/{part}", booted.out))?
            {
                boot_parts.push(part.into());
            }
        }
        let failed = inspect("systemctl", &["--failed", "--no-legend", "--plain"])?
            .lines()
            .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
            .collect();
        let uid = uid()?;
        let sockets = inspect("ss", &["-tulnpH"])?;
        let mut listeners =
            crate::listener::ss(&sockets, uid).map_err(|e| io_error("parse sockets", e))?;
        let interfaces = inspect("ip", &["-o", "address", "show"])?
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let interface = fields.nth(1)?;
                let family = fields.next()?;
                let address = fields.next()?;
                matches!(family, "inet" | "inet6").then(|| format!("{interface} {address}"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        crate::listener::name_interfaces(&mut listeners, &interfaces);
        let trial = match read_record() {
            Ok(Some(_)) => TrialStatus::Pending,
            Ok(None) => TrialStatus::Absent,
            Err(Failure::UnknownRecordFormat) => TrialStatus::UnknownFormat,
            Err(Failure::Io { .. }) if uid != 0 => TrialStatus::Unavailable,
            Err(error) => return Err(error),
        };
        (
            Some(Nixos {
                booted,
                boot_parts: Some(boot_parts),
            }),
            failed,
            listeners,
            if uid == 0 { read_link(BOOT)? } else { None },
            trial,
        )
    } else {
        let failed = inspect("launchctl", &["list"])?
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let status: i32 = fields.nth(1)?.parse().ok()?;
                let label = fields.next()?;
                (status != 0 && label.starts_with("org.nixos.")).then(|| label.to_owned())
            })
            .collect();
        (None, failed, darwin_listeners()?, None, TrialStatus::Absent)
    };
    let model = io(
        "read the model",
        missing(fs::read_to_string(format!(
            "{}/flops/model.json",
            current.out
        ))),
    )?;
    let deriver = model
        .as_ref()
        .and_then(|_| inspect("nix-store", &["--query", "--deriver", &current.out]).ok())
        .and_then(|drv| {
            let drv = drv.trim();
            (valid_store_path(drv) && drv.ends_with(".drv")).then(|| drv.to_owned())
        });
    Ok(Observation {
        current,
        profile,
        generations: history,
        booted,
        boot_entry,
        trial,
        failed_units,
        listeners,
        model,
        deriver,
        verification: None,
    })
}

pub fn observe() -> Result<Event, Failure> {
    let mut observation = observation()?;
    if observation.model.is_some() {
        let verdict = crate::verify::check(
            &observation,
            &observation.current.out,
            &Prediction::default(),
            &Readings::new(),
            &Readings::new(),
        )
        .map_err(|e| io_error("parse flops/model.json", e))?;
        observation.verification = Some(verdict);
    }
    Ok(Event::Observed {
        observation: Box::new(observation),
    })
}

fn uid() -> Result<u32, Failure> {
    inspect("id", &["-u"])?
        .trim()
        .parse()
        .map_err(|e| io_error("parse the user ID", e))
}

pub fn plan_current() -> Result<String, Failure> {
    if uid()? != 0 {
        return Err(Failure::NeedsRoot);
    }
    required_link(CURRENT)
}

fn readings(predict: &Prediction) -> Readings {
    predict
        .restart
        .iter()
        .chain(&predict.reload)
        .filter_map(|unit| {
            let result = output(
                "read a unit",
                Command::new("systemctl").args([
                    "show",
                    "--full",
                    "-p",
                    "InvocationID,ReloadResult,ExecReload",
                    "--",
                    unit,
                ]),
                &[0],
            )
            .ok()?;
            let text = String::from_utf8_lossy(&result.stdout);
            let field = |name: &str| {
                text.lines()
                    .filter_map(|line| line.split_once('='))
                    .find_map(|(key, value)| (key == name && !value.is_empty()).then_some(value))
            };
            Some((
                unit.clone(),
                Unit {
                    invocation: field("InvocationID").map(str::to_owned),
                    reload: field("ReloadResult").map(str::to_owned),
                    start: field("ExecReload")
                        .and_then(|field| field.split_once("start_time=["))
                        .and_then(|(_, end)| end.split_once(']'))
                        .and_then(|(stamp, _)| {
                            (!stamp.is_empty() && stamp != "n/a").then(|| stamp.to_owned())
                        }),
                },
            ))
        })
        .collect()
}

impl Driver {
    pub fn new() -> Self {
        Self {
            machine_lock: None,
            session_lock: None,
            id: None,
            machine: None,
            record: None,
            request: None,
            reboot_required: false,
            verification: None,
            prediction: None,
            expected_current: None,
            plan_profile: None,
            closure: None,
        }
    }

    fn acquire(&mut self, wait: bool) -> Result<(), Failure> {
        self.machine_lock = Some(if wait {
            lock(LOCK)?
        } else {
            let file = lock_file(LOCK)?;
            if !try_lock(&file)? {
                return Err(Failure::Locked);
            }
            file
        });
        Ok(())
    }

    pub fn plan(&mut self, closure: Closure, current: String) -> Result<Event, Failure> {
        validate_closure(&closure)?;
        if plan_current()? != current {
            return Err(Failure::BindingChanged);
        }
        initialize()?;
        let id = SessionId::from(random()?);
        self.expected_current = Some(current.clone());
        self.machine = Some(Machine::new(
            paths()?,
            [(id.clone(), Session::new(closure.target.clone().into()))],
        ));
        self.closure = Some(closure);
        self.advance(Input::PlanStart(id.clone()))?;
        self.advance(Input::PlanEnd(id))?;
        Ok(Event::Planned {
            current,
            profile: self.plan_profile.take(),
            prediction: self.prediction.take().unwrap(),
        })
    }

    pub fn preflight(&mut self) -> Result<Option<Event>, Failure> {
        initialize()?;
        self.acquire(false)?;
        let event = self.recover_locked()?;
        self.machine_lock.take();
        Ok(event)
    }

    pub fn recover(&mut self) -> Result<Option<Event>, Failure> {
        initialize()?;
        self.acquire(true)?;
        self.recover_locked()
    }

    fn recover_locked(&mut self) -> Result<Option<Event>, Failure> {
        clear_token()?;
        self.record = read_record()?;
        if self.record.is_none() {
            remove(ACTIVATION)?;
            remove_dir(TRIAL_ROOTS)?;
            return Ok(None);
        }
        self.restore(Failure::Interrupted).map(Some)
    }

    pub fn prepare(
        &mut self,
        bound: Bindings,
        mode: Mode,
        generation: Option<u32>,
    ) -> Result<(), Failure> {
        let target = bound.target.clone();
        let id = self.start_prepare(&target)?;
        if self.machine.as_ref().unwrap().sessions[&id].phase
            == (flops_worker::Phase::Preparing { staged: false })
        {
            if !matches!(
                self.stage(Closure {
                    target,
                    derivation: None
                })?,
                Event::Staged
            ) {
                return Err(transition(Refusal::TargetNotStaged));
            }
        }
        self.request = Some(Deployment {
            bound,
            mode,
            generation,
        });
        self.advance(Input::Prepared(id))?;
        self.check_bindings()
    }

    fn start_prepare(&mut self, target: &str) -> Result<SessionId, Failure> {
        if !valid_store_path(target) || target.ends_with(".drv") {
            return Err(Failure::InvalidRequest);
        }
        if let Some(id) = &self.id {
            if self.machine.as_ref().unwrap().sessions[id].target.as_str() != target {
                return Err(Failure::InvalidRequest);
            }
            return Ok(id.clone());
        }
        let id = SessionId::from(random()?);
        self.session_lock = Some(register(&id)?);
        self.id = Some(id.clone());
        self.machine = Some(Machine::new(
            paths()?,
            [(id.clone(), Session::new(target.to_owned().into()))],
        ));
        self.advance(Input::SessionStart(id.clone()))?;
        Ok(id)
    }

    pub fn build(&mut self, closure: Closure) -> Result<Event, Failure> {
        validate_closure(&closure)?;
        let drv = closure.derivation.ok_or(Failure::InvalidRequest)?;
        initialize()?;
        let id = SessionId::from(random()?);
        self.session_lock = Some(register(&id)?);
        let dir = roots(&RootOwner::Prepare(id.clone()));
        self.id = Some(id);
        io("create a build root directory", fs::create_dir(&dir))?;
        realise_output(&closure.target, &drv, &dir.join("system"))?;
        Ok(Event::Staged)
    }

    pub fn inspect(&mut self, closure: &Closure) -> Result<ClosureStatus, Failure> {
        self.start_prepare(&closure.target)?;
        inspect_closure(closure)
    }

    pub fn stage(&mut self, closure: Closure) -> Result<Event, Failure> {
        validate_closure(&closure)?;
        let id = self.start_prepare(&closure.target)?;
        if self.machine.as_ref().unwrap().sessions[&id].phase
            != (flops_worker::Phase::Preparing { staged: false })
        {
            return Err(transition(Refusal::AlreadyStaged));
        }
        self.closure = Some(closure);
        match self.advance(Input::Realise(id.clone())) {
            Ok(()) => Ok(Event::Staged),
            Err(error) => {
                let closure = self.closure.as_ref().unwrap();
                if inspect_closure(closure)? == ClosureStatus::Missing {
                    remove_dir(roots(&RootOwner::Prepare(id)))?;
                    return Ok(Event::ClosureStatus {
                        status: ClosureStatus::Missing,
                    });
                }
                Err(error)
            }
        }
    }

    pub fn abort(&mut self) -> Result<(), Failure> {
        if let Some(id) = self.id.clone() {
            self.advance(Input::Abort(id))?;
        }
        Ok(())
    }

    fn check_bindings(&mut self) -> Result<(), Failure> {
        let request = self.request.as_ref().unwrap();
        let current = paths()?;
        if current.current.as_str() != request.bound.current || profile()? != request.bound.profile
        {
            return Err(Failure::BindingChanged);
        }
        self.machine.as_mut().unwrap().paths = current;
        if let Some(number) = request.generation {
            let link = format!("{PROFILE}-{number}-link");
            if text(link)? != request.bound.target {
                return Err(Failure::BindingChanged);
            }
        }
        Ok(())
    }

    fn advance(&mut self, input: Input) -> Result<(), Failure> {
        let (next, effects) = step(self.machine.as_ref().unwrap(), input).map_err(transition)?;
        for effect in effects {
            self.perform(effect, next.recovery == flops_worker::Recovery::Recovering)?;
        }
        self.machine = Some(next);
        Ok(())
    }

    fn perform(&mut self, effect: Effect, keep_lock: bool) -> Result<(), Failure> {
        match effect {
            Effect::AcquireLock(_) => {
                self.acquire(false)?;
                if read_record()?.is_some() {
                    return Err(transition(Refusal::TrialPending));
                }
                Ok(())
            }
            Effect::ReleaseLock => {
                if !keep_lock {
                    self.machine_lock.take();
                }
                Ok(())
            }
            Effect::ReportReady(_) => Ok(()),
            Effect::RealiseRooted { id, target } => {
                let dir = roots(&RootOwner::Prepare(id));
                io("create a prepare root directory", fs::create_dir(&dir))?;
                let root = dir.join("system");
                let derivation = self.closure.as_ref().and_then(|c| c.derivation.as_deref());
                if let Some(drv) = derivation {
                    realise_output(target.as_str(), drv, &root)
                } else {
                    realise(&target, &root)
                }
            }
            Effect::TakeRoots { owner, mut paths } => {
                let directory = roots(&owner);
                remove_dir(&directory)?;
                io(
                    "create the trial root directory",
                    fs::create_dir(&directory),
                )?;
                let record = self.record.as_mut().unwrap();
                paths.insert(record.boot.clone().into());
                for (index, path) in paths.iter().enumerate() {
                    realise(path, &directory.join(index.to_string()))?;
                }
                sync_dir(&directory)?;
                record.phase = RecordPhase::Trial;
                save(record)
            }
            Effect::WriteRecord(trial) => {
                let systems = [CURRENT, trial.target.as_str()];
                let (boot, loader) = boot_entry(BOOT, &systems, &trial.previous)?;
                let id = self.id.as_ref().unwrap().as_str().to_owned();
                let record = new_record(boot, loader, trial, id, generation()?);
                save(&record)?;
                self.record = Some(record);
                Ok(())
            }
            Effect::Switch(target) => {
                let id = &self.record.as_ref().unwrap().id;
                self.reboot_required |= switch_trial(&target, ACTIVATION, id)?;
                Ok(())
            }
            Effect::PublishToken(token) => {
                let _guard = lock(CONFIRM_LOCK)?;
                remove(REPLY)?;
                remove(WORKER_LINK)?;
                io(
                    "publish the trial worker",
                    symlink(executable()?, WORKER_LINK),
                )?;
                atomic_write(TOKEN, format!("{token}\n").as_bytes())
            }
            Effect::SetProfile(target) => self.commit(&target),
            Effect::RemoveRecord => {
                remove(PENDING)?;
                sync_dir(Path::new(STATE))?;
                self.record.take();
                Ok(())
            }
            Effect::DropRoots(owner) => remove_dir(roots(&owner)),
            Effect::ClearToken => clear_token(),
            Effect::DryActivate(target) => {
                if required_link(CURRENT)? != *self.expected_current.as_ref().unwrap() {
                    return Err(Failure::BindingChanged);
                }
                self.plan_profile = profile()?;
                let installable = self
                    .closure
                    .as_ref()
                    .and_then(|c| c.derivation.as_ref())
                    .map(|drv| format!("{drv}!out"));
                output(
                    "realise the target",
                    Command::new("nix-store").args([
                        "--realise",
                        installable.as_deref().unwrap_or(target.as_str()),
                    ]),
                    &[0],
                )?;
                let (mut reader, writer) = io("open plan output", std::io::pipe())?;
                let mut child = io(
                    "run switch-to-configuration dry-activate",
                    Command::new(format!("{}/bin/switch-to-configuration", target.as_str()))
                        .arg("dry-activate")
                        .stdin(Stdio::null())
                        .stdout(io("duplicate plan output", writer.try_clone())?)
                        .stderr(writer)
                        .spawn(),
                )?;
                let mut bytes = Vec::new();
                let read = reader.read_to_end(&mut bytes);
                let status = io("wait for dry activation", child.wait())?;
                io("read plan output", read)?;
                let text = String::from_utf8_lossy(&bytes);
                if !status.success() {
                    return Err(Failure::Command {
                        action: "run switch-to-configuration dry-activate".into(),
                        detail: format!("{status}: {}", text.trim_end()),
                    });
                }
                self.prediction = Some(crate::plan::predict(&text));
                Ok(())
            }
        }
    }

    fn commit(&mut self, target: &StorePath) -> Result<(), Failure> {
        let deployment = self.request.as_ref().unwrap();
        if deployment.mode == Mode::Test {
            return Ok(());
        }
        let record = self.record.as_mut().unwrap();
        let newest = generations()?.into_iter().max().unwrap_or(0);
        record.phase = RecordPhase::Installing { newest };
        save(record)?;
        if let Some(number) = deployment.generation {
            nix_env(&["--switch-generation", &number.to_string()])?;
        } else {
            nix_env(&["--set", target.as_str()])?;
        }
        self.reboot_required |= install(target)?;
        if profile()?.as_deref() != Some(target.as_str())
            || boot()? != target.as_str()
            || text(CURRENT)? != target.as_str()
        {
            return Err(Failure::BindingChanged);
        }
        Ok(())
    }

    pub fn trial(
        &mut self,
        timeout: u32,
        predict: &Prediction,
        report: impl FnOnce(Event) -> Result<(), Failure>,
    ) -> Result<Event, Failure> {
        self.check_bindings()?;
        let id = self.id.clone().unwrap();
        start_recovery(&id)?;
        let result = self.run_trial(&id, timeout, predict, report);
        match result {
            Ok(()) => Ok(Event::End {
                deploy: id.as_str().to_owned(),
                result: ResultKind::Confirmed,
                generation: generation()?,
                reboot_required: Some(self.reboot_required),
                reason: None,
                verification: self.verification.take(),
                errors: Vec::new(),
            }),
            Err(reason) if self.record.is_some() => self.restore(reason),
            Err(reason) => Err(reason),
        }
    }

    fn run_trial(
        &mut self,
        id: &SessionId,
        timeout: u32,
        predict: &Prediction,
        report: impl FnOnce(Event) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        self.advance(Input::Go(id.clone()))?;
        let before = readings(predict);
        let token = random()?;
        let target_present = self
            .record
            .as_ref()
            .is_some_and(|record| Path::new(record.trial.target.as_str()).exists());
        self.advance(Input::Activate {
            id: id.clone(),
            token: token.clone(),
            target_present,
        })?;
        let deadline = Instant::now() + Duration::from_secs(timeout.into());
        let after = readings(predict);
        let state = observation()?;
        let target = self.record.as_ref().unwrap().trial.target.as_str();
        let verification = crate::verify::check(&state, target, predict, &before, &after)
            .map_err(|e| io_error("parse flops/model.json", e))?;
        let passed = verification.result == Verdict::Match;
        self.verification = Some(verification.clone());
        self.advance(Input::VerifyTrial {
            id: id.clone(),
            verdict: if passed {
                Verification::Passed
            } else {
                Verification::Failed
            },
        })?;
        if !passed {
            return Err(Failure::VerificationFailed);
        }
        report(Event::Waiting {
            token: token.clone(),
            verification,
        })?;
        loop {
            if Instant::now() >= deadline {
                self.advance(Input::Timeout(id.clone()))?;
                return Err(Failure::Timeout);
            }
            if fs::read_to_string(REPLY).as_deref().ok() == Some(&token) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let record = self.record.as_ref().unwrap();
        let expected_profile = record
            .generation
            .map(|_| record.trial.previous.profile.as_str());
        if text(CURRENT)? != record.trial.target.as_str()
            || profile()?.as_deref() != expected_profile
            || boot_default(record, BOOT)?.as_deref() != Some(record.boot.as_str())
            || generation()? != record.generation
            || text(BOOTED)? != record.trial.previous.booted.as_str()
        {
            return Err(Failure::BindingChanged);
        }
        self.advance(Input::Confirm {
            id: id.clone(),
            request: Confirmation { fresh: true, token },
        })?;
        self.advance(Input::Commit(id.clone()))
    }

    fn restore(&mut self, reason: Failure) -> Result<Event, Failure> {
        let record = self.record.clone().unwrap();
        let mut model = Machine::new(record.trial.previous.clone(), []);
        model.record = Some(record.trial.clone());
        let (_, effects) = step(&model, Input::Recover).map_err(transition)?;
        let mut errors = Vec::new();
        let restored = match record.phase {
            RecordPhase::PreparingRoots => Ok(()),
            _ => wait_for_switch().and_then(|()| {
                let profile = restore_profile(&record, &effects);
                let boot = restore_boot(&record, BOOT);
                let current =
                    restore_current(&effects, CURRENT, ACTIVATION, UNITS_LOAD, &record.id)
                        .map(|degraded| errors.extend(degraded));
                errors.extend(profile.err());
                let restored = match boot {
                    Ok(()) => current,
                    Err(error) => {
                        errors.extend(current.err());
                        Err(error)
                    }
                };
                restored.and_then(|()| check_restored(&record))
            }),
        };
        let cleared = clear_token();
        let restored = restored.and(cleared).and_then(|()| remove(ACTIVATION));
        let mut complete = restored.is_ok();
        errors.extend(restored.err());
        if complete {
            for effect in effects {
                if matches!(effect, Effect::RemoveRecord | Effect::DropRoots(_))
                    && let Err(error) = self.perform(effect, true)
                {
                    errors.push(error);
                    complete = false;
                    break;
                }
            }
        }
        let result = if complete {
            ResultKind::RolledBack
        } else {
            step(&model, Input::RecoverFailed).map_err(transition)?;
            ResultKind::Failed
        };
        Ok(Event::End {
            deploy: record.id,
            result,
            generation: generation()?,
            reboot_required: None,
            reason: Some(reason),
            verification: self.verification.take(),
            errors,
        })
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        if let Some(id) = &self.id
            && let Ok(_registry) = lock(Path::new(RUN).join("sessions.lock"))
        {
            let _ = remove_dir(Path::new(SESSIONS).join(id.as_str()));
        }
    }
}

fn restore_profile(record: &Record, effects: &[Effect]) -> Result<(), Failure> {
    let target = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::SetProfile(target) => Some(target.as_str()),
            _ => None,
        })
        .unwrap();
    if generation()? != record.generation {
        if let Some(number) = record.generation {
            nix_env(&["--switch-generation", &number.to_string()])?;
        } else {
            remove(PROFILE)?;
        }
    }
    if profile()?.as_deref() != record.generation.map(|_| target) {
        return Err(Failure::RecoveryIncomplete);
    }
    if let RecordPhase::Installing { newest } = record.phase {
        let newer: Vec<_> = generations()?
            .into_iter()
            .filter(|n| *n > newest)
            .map(|n| n.to_string())
            .collect();
        if !newer.is_empty() {
            let args: Vec<_> = std::iter::once("--delete-generations")
                .chain(newer.iter().map(String::as_str))
                .collect();
            nix_env(&args)?;
        }
    }
    Ok(())
}

fn new_record(
    boot: String,
    loader: Option<Loader>,
    mut trial: TrialRecord,
    id: String,
    generation: Option<u32>,
) -> Record {
    if !Path::new(&boot).join("flops/worker").exists() {
        trial.format = UNMANAGED_BOOT_FORMAT;
    }
    Record {
        boot,
        loader,
        trial,
        id,
        generation,
        phase: RecordPhase::PreparingRoots,
    }
}

fn boot_entry(
    link: &str,
    systems: &[&str],
    previous: &Paths,
) -> Result<(String, Option<Loader>), Failure> {
    for system in systems {
        if let Some(loader) = described(system)? {
            if let Some(boot) = loader_default(&loader)? {
                return Ok((boot, Some(loader)));
            }
            break;
        }
    }
    let profile = previous.profile.as_str();
    if Path::new(profile).join("flops/worker").exists()
        && let Some(boot) = read_link(link)?
    {
        return Ok((boot, None));
    }
    publish_link(link, profile)?;
    Ok((profile.to_owned(), None))
}

fn described(system: &str) -> Result<Option<Loader>, Failure> {
    let path = format!("{system}/flops/loader.json");
    let bytes = io("read the boot loader paths", missing(fs::read(path)))?;
    Ok(bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

fn configuration(path: impl AsRef<Path>) -> Result<Option<String>, Failure> {
    io(
        "read the boot loader configuration",
        missing(fs::read_to_string(path)),
    )
}

fn init(text: &str) -> Option<String> {
    text.split_whitespace()
        .find_map(|word| word.strip_prefix("init="))?
        .strip_suffix("/init")
        .map(str::to_owned)
}

fn loader_default(loader: &Loader) -> Result<Option<String>, Failure> {
    let file = match loader {
        Loader::Grub { config } => return grub_default(config),
        Loader::SystemdBoot { loader, entries } => default_entry(loader, entries)?,
    };
    let Some(file) = file else {
        return Ok(None);
    };
    Ok(configuration(file)?.as_deref().and_then(init))
}

fn grub_default(config: &str) -> Result<Option<String>, Failure> {
    let Some(text) = configuration(config)? else {
        return Ok(None);
    };
    let first = text.lines().any(|line| line.trim() == "set default=0");
    let once = configuration(Path::new(config).with_file_name("grubenv"))?.is_some_and(|env| {
        env.lines().any(|line| {
            line.strip_prefix("next_entry=")
                .is_some_and(|v| !v.is_empty())
        })
    });
    Ok((first && !once).then(|| init(&text)).flatten())
}

fn default_entry(loader: &str, entries: &str) -> Result<Option<PathBuf>, Failure> {
    let Some(text) = configuration(loader)? else {
        return Ok(None);
    };
    let setting = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(char::is_whitespace))
            .map(str::trim)
    };
    let Some(id) = setting("preferred").or_else(|| setting("default")) else {
        return Ok(None);
    };
    let stem = id.strip_suffix(".conf").unwrap_or(id);
    let Some(listing) = io(
        "list the boot loader entries",
        missing(fs::read_dir(entries)),
    )?
    else {
        return Ok(None);
    };
    for file in listing {
        let name = io("list a boot loader entry", file)?.file_name();
        let name = name.to_string_lossy();
        let counted = name
            .strip_suffix(".conf")
            .and_then(|name| name.rsplit_once('+'))
            .is_some_and(|(name, _)| name == stem);
        if name == id || counted {
            return Ok(Some(Path::new(entries).join(&*name)));
        }
    }
    Ok(None)
}

fn boot_default(record: &Record, link: &str) -> Result<Option<String>, Failure> {
    match &record.loader {
        Some(loader) => loader_default(loader),
        None => read_link(link),
    }
}

fn publish_link(link: &str, target: &str) -> Result<(), Failure> {
    let temporary = format!("{link}.{}", std::process::id());
    remove(&temporary)?;
    io("write the boot record", symlink(target, &temporary))?;
    io("publish the boot record", fs::rename(temporary, link))?;
    sync_dir(Path::new(link).parent().unwrap())
}

fn restore_boot(record: &Record, link: &str) -> Result<(), Failure> {
    if matches!(record.phase, RecordPhase::Installing { .. })
        || boot_default(record, link)?.as_deref() != Some(record.boot.as_str())
    {
        install(&record.boot.clone().into())?;
        publish_link(link, &record.boot)?;
    }
    Ok(())
}

fn switch_trial(target: &StorePath, marker: &str, id: &str) -> Result<bool, Failure> {
    let output = activate(target, marker, id)?;
    match output.status.code() {
        Some(code @ (0 | 100)) => remove(marker).map(|()| code == 100),
        _ => Err(failure("activate the system", &output)),
    }
}

fn restore_current(
    effects: &[Effect],
    current: &str,
    marker: &str,
    loaded: &str,
    id: &str,
) -> Result<Option<Failure>, Failure> {
    let target = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Switch(target) => Some(target),
            _ => None,
        })
        .unwrap();
    let unfinished = io(
        "read the activation marker",
        missing(fs::read_to_string(marker)),
    )?
    .is_some_and(|text| text.split_once(' ').is_some_and(|(trial, _)| trial == id));
    if !unfinished && text(current)? == target.as_str() {
        return Ok(None);
    }
    let output = activate(target, marker, id)?;
    let failed = failure("activate the system", &output);
    match output.status.code() {
        Some(0 | 100) => remove(marker).map(|()| None),
        Some(4) if only_units_failed(&output) && loaded_since(loaded, current)? => Ok(Some(failed)),
        _ => Err(failed),
    }
}

fn only_units_failed(output: &Output) -> bool {
    let text = [&output.stderr, &output.stdout].map(|stream| String::from_utf8_lossy(stream));
    let mentions = |line: &str| text.iter().any(|stream| stream.contains(line));
    let [snippet, failed] = SNIPPET_FAILED;
    UNITS_FAILED.into_iter().any(mentions)
        && !ACTIVATION_FAILED.into_iter().any(mentions)
        && !text.iter().flat_map(|stream| stream.lines()).any(|line| {
            line.split_once(snippet)
                .is_some_and(|(_, rest)| rest.contains(failed))
        })
}

fn loaded_since(loaded: &str, link: &str) -> Result<bool, Failure> {
    let modified = |path| {
        io(
            "read when systemd loaded its units",
            missing(fs::symlink_metadata(path).and_then(|meta| meta.modified())),
        )
    };
    Ok(match (modified(loaded)?, modified(link)?) {
        (Some(loaded), Some(linked)) => loaded >= linked,
        _ => false,
    })
}

fn check_restored(record: &Record) -> Result<(), Failure> {
    if text(CURRENT)? != record.trial.previous.current.as_str()
        || boot_default(record, BOOT)?.as_deref() != Some(record.boot.as_str())
        || generation()? != record.generation
        || profile()?.as_deref()
            != record
                .generation
                .map(|_| record.trial.previous.profile.as_str())
    {
        return Err(Failure::RecoveryIncomplete);
    }
    if let RecordPhase::Installing { newest } = record.phase
        && generations()?.into_iter().max().unwrap_or(0) != newest
    {
        return Err(Failure::RecoveryIncomplete);
    }
    Ok(())
}

fn wait_for_switch() -> Result<(), Failure> {
    let path = "/run/nixos/switch-to-configuration.lock";
    let Some(file) = io(
        "open the NixOS switch lock",
        missing(OpenOptions::new().write(true).open(path)),
    )?
    else {
        return Ok(());
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if try_lock(&file)? {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(Failure::Command {
                action: "wait for the NixOS switch lock".into(),
                detail: "timed out after 10 seconds".into(),
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn transition(error: Refusal) -> Failure {
    Failure::Transition { error }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        os::unix::fs::{PermissionsExt, symlink},
        path::{Path, PathBuf},
        sync::OnceLock,
        time::SystemTime,
    };

    use flops_worker::RECORD_FORMAT;
    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::{
        ClosureStatus, Effect, Failure, Paths, Record, TrialRecord, boot_entry, closure_status,
        decode, new_record, read_link, restore_boot, restore_current, switch_trial,
    };

    #[derive(Debug, Deserialize, PartialEq)]
    struct Released {
        trial: ReleasedTrial,
        id: String,
        generation: Option<u32>,
        boot: String,
        phase: ReleasedPhase,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct ReleasedTrial {
        format: u32,
        target: String,
        previous: ReleasedPaths,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct ReleasedPaths {
        booted: String,
        current: String,
        profile: String,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(tag = "phase", rename_all = "kebab-case")]
    enum ReleasedPhase {
        PreparingRoots,
        Trial,
        Installing { newest: u32 },
    }

    fn host(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("flops-worker-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn switcher() -> &'static Path {
        static SCRIPT: OnceLock<PathBuf> = OnceLock::new();
        SCRIPT.get_or_init(|| {
            let path =
                std::env::temp_dir().join(format!("flops-worker-{}-switch", std::process::id()));
            fs::write(
                &path,
                "#!/bin/sh\nsystem=${0%/bin/*}\necho \"$1\" >> \"$system/switched\"\n[ -e \"$system/output\" ] && cat \"$system/output\" >&2\n[ -e \"$system/reload\" ] && touch \"$(cat \"$system/reload\")\"\n[ -e \"$system/killed\" ] && kill -9 $$\nexit \"$(cat \"$system/status\" 2>/dev/null || echo 0)\"\n",
            )
            .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        })
    }

    fn system(root: &Path, name: &str, managed: bool) -> String {
        let path = root.join(name);
        fs::create_dir_all(path.join("bin")).unwrap();
        symlink(switcher(), path.join("bin/switch-to-configuration")).unwrap();
        if managed {
            fs::create_dir_all(path.join("flops")).unwrap();
            fs::write(path.join("flops/worker"), "").unwrap();
        }
        path.to_string_lossy().into_owned()
    }

    fn link(root: &Path) -> String {
        root.join("boot").to_string_lossy().into_owned()
    }

    fn switched(system: &str) -> String {
        fs::read_to_string(Path::new(system).join("switched")).unwrap_or_default()
    }

    fn paths(current: &str, profile: &str) -> Paths {
        Paths {
            booted: current.to_owned().into(),
            current: current.to_owned().into(),
            profile: profile.to_owned().into(),
        }
    }

    fn written(link: &str, previous: Paths) -> Vec<u8> {
        let (boot, loader) = boot_entry(link, &[], &previous).unwrap();
        let trial = TrialRecord {
            format: RECORD_FORMAT,
            target: "/nix/store/target".to_owned().into(),
            previous,
        };
        let record = new_record(boot, loader, trial, "1".into(), None);
        serde_json::to_vec(&record).unwrap()
    }

    fn recorded(link: &str, previous: Paths) -> Released {
        serde_json::from_slice(&written(link, previous)).unwrap()
    }

    fn stored(format: u32, previous: &str, phase: Value) -> Value {
        json!({
            "trial": {
                "format": format,
                "target": "/nix/store/target",
                "previous": {"booted": previous, "current": previous, "profile": previous},
            },
            "id": "1",
            "generation": null,
            "boot": previous,
            "phase": phase,
        })
    }

    fn record(previous: &str, phase: Value) -> Record {
        serde_json::from_value(stored(RECORD_FORMAT, previous, phase)).unwrap()
    }

    #[test]
    fn a_machine_without_a_boot_record_records_the_profile_system() {
        let root = host("entry-missing");
        let current = system(&root, "current", false);
        let profile = system(&root, "profile", false);
        let boot = link(&root);
        assert_eq!(
            recorded(&boot, paths(&current, &profile)),
            Released {
                trial: ReleasedTrial {
                    format: 2,
                    target: "/nix/store/target".into(),
                    previous: ReleasedPaths {
                        booted: current.clone(),
                        current: current.clone(),
                        profile: profile.clone(),
                    },
                },
                id: "1".into(),
                generation: None,
                boot: profile.clone(),
                phase: ReleasedPhase::PreparingRoots,
            }
        );
        assert_eq!(read_link(&boot).unwrap(), Some(profile));
    }

    #[test]
    fn a_record_whose_boot_entry_has_the_module_stays_readable_by_older_workers() {
        let root = host("format-managed");
        let current = system(&root, "current", true);
        let boot = link(&root);
        symlink(&current, &boot).unwrap();
        assert_eq!(recorded(&boot, paths(&current, &current)).trial.format, 1);
    }

    #[test]
    fn a_record_whose_boot_entry_lacks_the_module_is_unreadable_to_older_workers() {
        let root = host("format-unmanaged");
        let current = system(&root, "current", false);
        let bytes = written(&link(&root), paths(&current, &current));
        assert_ne!(
            serde_json::from_slice::<Released>(&bytes)
                .unwrap()
                .trial
                .format,
            1
        );
        assert!(decode(&bytes).is_ok());
    }

    #[test]
    fn the_worker_reads_both_record_formats_it_writes_and_refuses_others() {
        let trial = json!({"phase": "trial"});
        for format in [1, 2] {
            let bytes = serde_json::to_vec(&stored(format, "/nix/store/p", trial.clone())).unwrap();
            assert_eq!(decode(&bytes).unwrap().trial.format, format);
        }
        let bytes = serde_json::to_vec(&stored(3, "/nix/store/p", trial)).unwrap();
        assert!(matches!(decode(&bytes), Err(Failure::UnknownRecordFormat)));
    }

    #[test]
    fn a_boot_record_from_the_module_stays() {
        let root = host("entry-managed");
        let current = system(&root, "current", true);
        let profile = system(&root, "profile", true);
        let boot = link(&root);
        symlink(&current, &boot).unwrap();
        assert_eq!(recorded(&boot, paths(&current, &profile)).boot, current);
        assert_eq!(read_link(&boot).unwrap(), Some(current));
    }

    #[test]
    fn a_boot_record_of_a_system_without_the_module_follows_the_profile() {
        let root = host("entry-stale");
        let stale = system(&root, "stale", false);
        let profile = system(&root, "profile", false);
        let boot = link(&root);
        symlink(&stale, &boot).unwrap();
        assert_eq!(recorded(&boot, paths(&stale, &profile)).boot, profile);
        assert_eq!(read_link(&boot).unwrap(), Some(profile));
    }

    #[test]
    fn a_boot_record_from_the_module_follows_a_profile_without_it() {
        let root = host("entry-switched");
        let managed = system(&root, "managed", true);
        let profile = system(&root, "profile", false);
        let boot = link(&root);
        symlink(&managed, &boot).unwrap();
        assert_eq!(recorded(&boot, paths(&profile, &profile)).boot, profile);
        assert_eq!(read_link(&boot).unwrap(), Some(profile));
    }

    #[test]
    fn publishing_the_boot_record_leaves_the_installer_link_alone() {
        let root = host("entry-installer");
        let installing = system(&root, "installing", true);
        let profile = system(&root, "profile", false);
        let boot = link(&root);
        let temporary = format!("{boot}.new");
        symlink(&installing, &temporary).unwrap();
        assert_eq!(recorded(&boot, paths(&profile, &profile)).boot, profile);
        assert_eq!(read_link(&boot).unwrap(), Some(profile));
        assert_eq!(read_link(&temporary).unwrap(), Some(installing));
    }

    #[test]
    fn a_failed_install_reinstalls_the_recorded_entry_and_its_record() {
        let root = host("restore-installed");
        let previous = system(&root, "previous", false);
        let target = system(&root, "target", true);
        let boot = link(&root);
        symlink(&target, &boot).unwrap();
        let installing = json!({"phase": "installing", "newest": 1});
        restore_boot(&record(&previous, installing), &boot).unwrap();
        assert_eq!(switched(&previous), "boot\n");
        assert_eq!(read_link(&boot).unwrap(), Some(previous));
    }

    #[test]
    fn a_failed_install_before_the_boot_record_restores_it() {
        let root = host("restore-missing");
        let previous = system(&root, "previous", false);
        let boot = link(&root);
        let installing = json!({"phase": "installing", "newest": 1});
        restore_boot(&record(&previous, installing), &boot).unwrap();
        assert_eq!(switched(&previous), "boot\n");
        assert_eq!(read_link(&boot).unwrap(), Some(previous));
    }

    #[test]
    fn a_failed_reinstall_of_the_boot_entry_is_an_error() {
        let root = host("restore-failed");
        let previous = system(&root, "previous", false);
        let target = system(&root, "target", true);
        fs::write(Path::new(&previous).join("status"), "1").unwrap();
        let boot = link(&root);
        symlink(&target, &boot).unwrap();
        let installing = json!({"phase": "installing", "newest": 1});
        assert!(restore_boot(&record(&previous, installing), &boot).is_err());
        assert_eq!(read_link(&boot).unwrap(), Some(target));
    }

    #[test]
    fn a_trial_restores_a_boot_record_that_changed() {
        let root = host("restore-changed");
        let previous = system(&root, "previous", false);
        let other = system(&root, "other", true);
        let boot = link(&root);
        symlink(&other, &boot).unwrap();
        restore_boot(&record(&previous, json!({"phase": "trial"})), &boot).unwrap();
        assert_eq!(switched(&previous), "boot\n");
        assert_eq!(read_link(&boot).unwrap(), Some(previous));
    }

    #[test]
    fn a_trial_with_its_boot_record_installs_nothing() {
        let root = host("restore-unchanged");
        let previous = system(&root, "previous", false);
        let boot = link(&root);
        symlink(&previous, &boot).unwrap();
        restore_boot(&record(&previous, json!({"phase": "trial"})), &boot).unwrap();
        assert_eq!(switched(&previous), "");
        assert_eq!(read_link(&boot).unwrap(), Some(previous));
    }

    fn describe(system: &str, loader: Value) {
        fs::create_dir_all(Path::new(system).join("flops")).unwrap();
        fs::write(
            Path::new(system).join("flops/loader.json"),
            loader.to_string(),
        )
        .unwrap();
    }

    fn grub(root: &Path, system: &str) -> Value {
        grub_with(root, system, "0")
    }

    fn grub_with(root: &Path, system: &str, default: &str) -> Value {
        let config = root.join("grub.cfg");
        let entry = format!(
            "if [ \"${{next_entry}}\" ]; then\n  set default=\"${{next_entry}}\"\nelse\n  set default={default}\nfi\nmenuentry \"NixOS\" {{\n  linux /kernel init={system}/init quiet\n}}\n"
        );
        fs::write(&config, entry).unwrap();
        json!({"grub": {"config": config}})
    }

    #[test]
    fn grub_falls_back_to_the_boot_record_unless_it_starts_the_first_entry() {
        for (name, default, env) in [
            ("loader-grub-numbered", "2", None),
            ("loader-grub-saved", "\"${saved_entry}\"", None),
            ("loader-grub-once", "0", Some("next_entry=3\n")),
        ] {
            let root = host(name);
            let managed = system(&root, "managed", true);
            let other = system(&root, "other", false);
            describe(&managed, grub_with(&root, &other, default));
            if let Some(env) = env {
                fs::write(root.join("grubenv"), env).unwrap();
            }
            let boot = link(&root);
            symlink(&managed, &boot).unwrap();
            let systems = [other.as_str(), managed.as_str()];
            let (entry, loader) = boot_entry(&boot, &systems, &paths(&managed, &managed)).unwrap();
            assert_eq!(entry, managed, "{name}");
            assert!(loader.is_none(), "{name}");
        }
    }

    fn systemd_boot(root: &Path, conf: &str, entries: &[(&str, &str)]) -> Value {
        let directory = root.join("entries");
        fs::create_dir_all(&directory).unwrap();
        for (name, system) in entries {
            let entry = format!("title NixOS\nversion 1\noptions init={system}/init quiet\n");
            fs::write(directory.join(name), entry).unwrap();
        }
        fs::write(root.join("loader.conf"), conf).unwrap();
        json!({"systemd-boot": {"loader": root.join("loader.conf"), "entries": directory}})
    }

    #[test]
    fn the_loader_default_overrides_a_boot_record_it_disagrees_with() {
        let root = host("loader-grub");
        let managed = system(&root, "managed", true);
        let other = system(&root, "other", false);
        describe(&managed, grub(&root, &other));
        let boot = link(&root);
        symlink(&managed, &boot).unwrap();
        let systems = [other.as_str(), managed.as_str()];
        let (entry, _) = boot_entry(&boot, &systems, &paths(&other, &managed)).unwrap();
        assert_eq!(entry, other);
        assert_eq!(read_link(&boot).unwrap(), Some(managed));
    }

    #[test]
    fn the_running_system_locates_the_loader_before_the_target() {
        let root = host("loader-order");
        let current = system(&root, "current", true);
        let target = system(&root, "target", true);
        let other = system(&root, "other", false);
        describe(&current, grub(&root, &other));
        let entries = [("nixos-target.conf", target.as_str())];
        describe(
            &target,
            systemd_boot(&root, "default nixos-target.conf\n", &entries),
        );
        let systems = [current.as_str(), target.as_str()];
        let (entry, _) = boot_entry(&link(&root), &systems, &paths(&current, &target)).unwrap();
        assert_eq!(entry, other);
    }

    #[test]
    fn systemd_boot_starts_its_named_default_entry() {
        let root = host("loader-named");
        let target = system(&root, "target", true);
        let other = system(&root, "other", false);
        let entries = [
            ("nixos-generation-1.conf", target.as_str()),
            ("nixos-generation-2.conf", other.as_str()),
        ];
        let conf = "timeout 5\ndefault nixos-generation-2.conf\neditor 0\n";
        describe(&target, systemd_boot(&root, conf, &entries));
        let (entry, _) = boot_entry(&link(&root), &[&target], &paths(&target, &target)).unwrap();
        assert_eq!(entry, other);
    }

    #[test]
    fn systemd_boot_starts_its_preferred_entry_under_boot_counting() {
        let root = host("loader-counted");
        let target = system(&root, "target", true);
        let other = system(&root, "other", false);
        let entries = [
            ("nixos-abc+2-1.conf", other.as_str()),
            ("nixos-def+3.conf", target.as_str()),
        ];
        let conf = "timeout 5\npreferred nixos-abc.conf\ndefault nixos-*\n";
        describe(&target, systemd_boot(&root, conf, &entries));
        let (entry, _) = boot_entry(&link(&root), &[&target], &paths(&target, &target)).unwrap();
        assert_eq!(entry, other);
    }

    #[test]
    fn a_loader_without_a_named_default_falls_back_to_the_boot_record() {
        let root = host("loader-glob");
        let target = system(&root, "target", true);
        let profile = system(&root, "profile", true);
        let entries = [("nixos-abc.conf", target.as_str())];
        describe(&target, systemd_boot(&root, "default nixos-*\n", &entries));
        let boot = link(&root);
        symlink(&profile, &boot).unwrap();
        let (entry, _) = boot_entry(&boot, &[&target], &paths(&profile, &profile)).unwrap();
        assert_eq!(entry, profile);
    }

    #[test]
    fn a_trial_restores_the_loader_default_whatever_the_boot_record_says() {
        let root = host("restore-loader");
        let previous = system(&root, "previous", false);
        let other = system(&root, "other", true);
        let boot = link(&root);
        symlink(&other, &boot).unwrap();
        let mut trial = record(&previous, json!({"phase": "trial"}));
        trial.loader = serde_json::from_value(grub(&root, &previous)).unwrap();
        restore_boot(&trial, &boot).unwrap();
        assert_eq!(switched(&previous), "");
        fs::remove_file(&boot).unwrap();
        symlink(&previous, &boot).unwrap();
        grub(&root, &other);
        restore_boot(&trial, &boot).unwrap();
        assert_eq!(switched(&previous), "boot\n");
    }

    struct Reactivation {
        previous: String,
        trial: String,
        current: String,
        marker: String,
        loaded: String,
    }

    impl Reactivation {
        fn new(name: &str) -> Self {
            let root = fs::canonicalize(host(name)).unwrap();
            let previous = system(&root, "previous", false);
            let trial = system(&root, "trial", true);
            let current = root.join("current").to_string_lossy().into_owned();
            let marker = root.join("reactivation").to_string_lossy().into_owned();
            let loaded = root.join("units-load").to_string_lossy().into_owned();
            symlink(&trial, &current).unwrap();
            Self {
                previous,
                trial,
                current,
                marker,
                loaded,
            }
        }

        fn reload(&self) {
            self.set("reload", &self.loaded);
        }

        fn set(&self, file: &str, text: &str) {
            fs::write(Path::new(&self.previous).join(file), text).unwrap();
        }

        fn point(&self, system: &str) {
            fs::remove_file(&self.current).unwrap();
            symlink(system, &self.current).unwrap();
        }

        fn run(&self) -> Result<Option<Failure>, Failure> {
            let effects = [Effect::Switch(self.previous.clone().into())];
            restore_current(&effects, &self.current, &self.marker, &self.loaded, "1")
        }

        fn activate(&self) -> Result<bool, Failure> {
            switch_trial(&self.trial.clone().into(), &self.marker, "1")
        }

        fn marked(&self) -> bool {
            Path::new(&self.marker).exists()
        }
    }

    #[test]
    fn a_failed_reactivation_runs_again_after_the_system_link_moved() {
        let restoring = Reactivation::new("reactivate");
        restoring.set("status", "1");
        assert!(restoring.run().is_err());
        restoring.point(&restoring.previous);
        restoring.set("status", "0");
        assert!(matches!(restoring.run(), Ok(None)));
        assert_eq!(switched(&restoring.previous), "test\ntest\n");
        assert!(matches!(restoring.run(), Ok(None)));
        assert_eq!(switched(&restoring.previous), "test\ntest\n");
    }

    #[test]
    fn a_trial_activation_interrupted_before_the_link_moved_reactivates() {
        let restoring = Reactivation::new("activate-interrupted");
        restoring.point(&restoring.previous);
        fs::write(Path::new(&restoring.trial).join("killed"), "").unwrap();
        assert!(restoring.activate().is_err());
        assert!(restoring.marked());
        assert_eq!(
            read_link(&restoring.current).unwrap(),
            Some(restoring.previous.clone())
        );
        assert!(matches!(restoring.run(), Ok(None)));
        assert_eq!(switched(&restoring.previous), "test\n");
        assert!(!restoring.marked());
    }

    #[test]
    fn a_finished_trial_activation_removes_the_marker() {
        let restoring = Reactivation::new("activate-finished");
        assert!(!restoring.activate().unwrap());
        assert_eq!(switched(&restoring.trial), "test\n");
        assert!(!restoring.marked());
        fs::write(Path::new(&restoring.trial).join("status"), "100").unwrap();
        assert!(restoring.activate().unwrap());
        assert!(!restoring.marked());
    }

    #[test]
    fn a_marker_left_before_a_reboot_reactivates_the_previous_system() {
        let restoring = Reactivation::new("activate-rebooted");
        restoring.point(&restoring.previous);
        fs::write(&restoring.marker, format!("1 {}\n", restoring.trial)).unwrap();
        assert!(matches!(restoring.run(), Ok(None)));
        assert_eq!(switched(&restoring.previous), "test\n");
        assert!(!restoring.marked());
    }

    #[test]
    fn a_reactivation_that_exits_0_or_100_completes() {
        for status in ["0", "100"] {
            let restoring = Reactivation::new(&format!("reactivate-{status}"));
            restoring.set("status", status);
            assert!(matches!(restoring.run(), Ok(None)));
            assert_eq!(switched(&restoring.previous), "test\n");
            assert!(!restoring.marked());
        }
    }

    #[test]
    fn failed_units_of_the_restored_system_do_not_hold_recovery() {
        for (name, report) in [
            (
                "units",
                "warning: the following units failed: hello.service\n",
            ),
            (
                "user-units",
                "warning: the following user units failed: hello.service\n",
            ),
        ] {
            let restoring = Reactivation::new(&format!("reactivate-{name}"));
            restoring.set("status", "4");
            restoring.set("output", report);
            restoring.reload();
            let degraded = restoring.run().unwrap().unwrap();
            assert!(degraded.to_string().contains("hello.service"), "{degraded}");
            assert_eq!(switched(&restoring.previous), "test\n");
            assert!(restoring.marked());
        }
    }

    #[test]
    fn failed_units_hold_recovery_when_systemd_did_not_reload_the_restored_units() {
        let restoring = Reactivation::new("reactivate-not-reloaded");
        File::create(&restoring.loaded)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        restoring.set("status", "4");
        restoring.set(
            "output",
            "restarting systemd...\nwarning: the following units failed: hello.service\n",
        );
        assert!(restoring.run().is_err());
        assert_eq!(switched(&restoring.previous), "test\n");
        assert!(restoring.marked());
        restoring.reload();
        assert!(restoring.run().unwrap().is_some());
        assert_eq!(switched(&restoring.previous), "test\ntest\n");
    }

    #[test]
    fn a_failed_activation_snippet_holds_recovery_although_the_links_match() {
        let restoring = Reactivation::new("reactivate-snippet");
        restoring.point(&restoring.previous);
        fs::write(&restoring.marker, format!("1 {}\n", restoring.trial)).unwrap();
        restoring.set("status", "4");
        restoring.set(
            "output",
            "Activation script snippet 'users' failed (1)\nwarning: the following units failed: hello.service\n",
        );
        assert!(restoring.run().is_err());
        assert!(restoring.marked());
        restoring.set("status", "0");
        restoring.set("output", "");
        assert!(matches!(restoring.run(), Ok(None)));
        assert_eq!(switched(&restoring.previous), "test\ntest\n");
        assert!(!restoring.marked());
    }

    #[test]
    fn a_reactivation_that_did_not_finish_keeps_the_marker() {
        let units = "warning: the following units failed: hello.service\n";
        let cases = [
            (
                "activate-script",
                "status",
                "4",
                Some(format!("Failed to run activate script\n{units}")),
            ),
            (
                "logind",
                "status",
                "4",
                Some(format!(
                    "Unable to list users with logind: timed out\n{units}"
                )),
            ),
            (
                "user-activation",
                "status",
                "4",
                Some(format!(
                    "warning: user activation for alice failed\n{units}"
                )),
            ),
            (
                "user-runtime-dir",
                "status",
                "4",
                Some(format!(
                    "warning: failed to stat /run/user/1000 for user alice; skipping\n{units}"
                )),
            ),
            ("exit-4-without-units", "status", "4", None),
            ("exit-1", "status", "1", None),
            ("exit-2", "status", "2", None),
            ("signal", "killed", "", None),
        ];
        for (name, file, text, output) in cases {
            let restoring = Reactivation::new(&format!("reactivate-{name}"));
            restoring.set(file, text);
            if let Some(output) = output {
                restoring.set("output", &output);
            }
            assert!(restoring.run().is_err(), "{name}");
            assert_eq!(switched(&restoring.previous), "test\n", "{name}");
            assert!(restoring.marked(), "{name}");
        }
    }

    #[test]
    fn a_reactivation_that_cannot_start_keeps_the_marker() {
        let restoring = Reactivation::new("reactivate-spawn");
        fs::remove_file(Path::new(&restoring.previous).join("bin/switch-to-configuration"))
            .unwrap();
        assert!(restoring.run().is_err());
        assert!(restoring.marked());
    }

    #[test]
    fn an_unreadable_marker_fails_recovery() {
        let restoring = Reactivation::new("reactivate-unreadable");
        restoring.point(&restoring.previous);
        fs::create_dir(&restoring.marker).unwrap();
        assert!(restoring.run().is_err());
        assert_eq!(switched(&restoring.previous), "");
        assert!(restoring.marked());
    }

    #[test]
    fn classifies_nix_dry_run_output() {
        let fetch = "this path will be fetched (1 KiB download, 2 KiB unpacked):";
        assert_eq!(closure_status(""), ClosureStatus::Present);
        assert_eq!(closure_status(fetch), ClosureStatus::Substitute);
        assert_eq!(
            closure_status(&format!("{fetch}\ndon't know how to build these paths:")),
            ClosureStatus::Missing
        );
        assert_eq!(
            closure_status(
                "these 2 derivations will be built:\n  /nix/store/a.drv\n  /nix/store/b.drv"
            ),
            ClosureStatus::Build { derivations: 2 }
        );
    }
}
