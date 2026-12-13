mod effects;
mod listener;
mod plan;
mod verify;

use std::{
    io::{self, BufRead, Write},
    process::ExitCode,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

use effects::{Driver, read_token};
use flops_protocol::{Event, Failure, PROTOCOL, Request};

fn emit(event: Event) -> Result<(), Failure> {
    let mut bytes =
        serde_json::to_vec(&event).map_err(|e| effects::io_error("serialize an event", e))?;
    bytes.push(b'\n');
    let mut out = io::stdout().lock();
    out.write_all(&bytes)
        .map_err(|e| effects::io_error("write an event", e))?;
    out.flush()
        .map_err(|e| effects::io_error("flush an event", e))
}

fn requests() -> Receiver<Result<Request, Failure>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let request = line
                .map_err(|e| effects::io_error("read a request", e))
                .and_then(|line| serde_json::from_str(&line).map_err(|_| Failure::InvalidRequest));
            if tx.send(request).is_err() {
                break;
            }
        }
    });
    rx
}

fn session() -> Result<(), Failure> {
    let mut driver = Driver::new();
    if let Some(event) = driver.preflight()? {
        return emit(event);
    }
    emit(Event::Available)?;
    let input = requests();
    let Ok(request) = input.recv_timeout(Duration::from_secs(1800)) else {
        return Ok(());
    };
    let Request::Prepare {
        bound,
        mode,
        generation,
        timeout,
        predict,
    } = request?
    else {
        return Err(Failure::InvalidRequest);
    };
    driver.prepare(bound, mode, generation)?;
    emit(Event::Ready)?;
    match input.recv_timeout(Duration::from_secs(1800)) {
        Ok(Ok(Request::Go)) => emit(driver.trial(timeout, &predict, emit)?),
        Ok(_) => Err(Failure::InvalidRequest),
        Err(_) => Ok(()),
    }
}

fn confirm() -> Result<(), Failure> {
    let token = read_token().ok_or(Failure::InvalidConfirmation)?;
    emit(Event::Challenge { token })?;
    let Some(line) = io::stdin().lock().lines().next() else {
        return Ok(());
    };
    let Request::Confirm { token } =
        serde_json::from_str(&line.map_err(|e| effects::io_error("read confirmation", e))?)
            .map_err(|_| Failure::InvalidRequest)?
    else {
        return Err(Failure::InvalidRequest);
    };
    effects::confirm(&token)?;
    emit(Event::Accepted)
}

fn run() -> Result<(), Failure> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if cfg!(target_os = "linux") && args == ["--session-child"] {
        return match session() {
            Ok(()) => Ok(()),
            Err(error) => emit(Event::Refused { error }),
        };
    }
    emit(Event::Hello { protocol: PROTOCOL })?;
    match args.as_slice() {
        [command] if command == "observe" => emit(effects::observe()?),
        [_] if !cfg!(target_os = "linux") => Err(Failure::UnsupportedPlatform),
        [command] if command == "plan" => {
            let mut lines = io::stdin().lock().lines();
            let request = |line: Option<io::Result<String>>| {
                let line = line
                    .ok_or(Failure::InvalidRequest)?
                    .map_err(|e| effects::io_error("read a plan request", e))?;
                serde_json::from_str(&line).map_err(|_| Failure::InvalidRequest)
            };
            if !matches!(request(lines.next())?, Request::PlanProbe) {
                return Err(Failure::InvalidRequest);
            }
            emit(Event::PlanCurrent {
                current: effects::plan_current()?,
            })?;
            let Request::Plan { target, current } = request(lines.next())? else {
                return Err(Failure::InvalidRequest);
            };
            emit(Driver::new().plan(target, current)?)
        }
        [command] if command == "session" => effects::launch(),
        [command] if command == "confirm" => confirm(),
        [command] if command == "recover" => {
            if let Some(event) = Driver::new().recover()? {
                emit(event)?;
            }
            Ok(())
        }
        _ => Err(Failure::InvalidRequest),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = emit(Event::Refused { error });
            ExitCode::FAILURE
        }
    }
}
