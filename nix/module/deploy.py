import fcntl
import json
import os
import re
import secrets
import select
import signal
import subprocess
import sys
import time
from pathlib import Path

state = Path("/var/lib/flops")
runtime = Path("/run/flops")
profile = Path("/nix/var/nix/profiles/system")
pending = state / "pending"
roots = Path("/nix/var/nix/gcroots/flops")
switch_lock = Path("/run/nixos/switch-to-configuration.lock")


def paths():
    return {
        "current": str(Path("/run/current-system").resolve(strict=True)),
        "profile": str(profile.resolve()) if profile.is_symlink() else None,
        "boot": str((state / "boot").readlink()),
    }


def save(start):
    with (state / "new").open("w") as file:
        json.dump(start, file)
        file.flush()
        os.fsync(file.fileno())
    (state / "new").replace(pending)


def switch(system, action):
    command = [system + "/bin/switch-to-configuration", action]
    result = subprocess.run(
        command,
        check=False,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    if result.returncode not in (0, 100):
        raise RuntimeError(result.stdout.decode(errors="replace").strip())
    return result.returncode == 100


def generation():
    if profile.is_symlink():
        return int(profile.readlink().name.split("-")[1])
    return None


def generations():
    for link in profile.parent.iterdir():
        match = re.fullmatch(r"system-([0-9]+)-link", link.name)
        if match and link.is_symlink():
            yield int(match[1])


def nix_env(*args):
    subprocess.run(
        ["nix-env", "-p", profile, *args],
        check=True,
        stdout=subprocess.DEVNULL,
    )


def finish(start, result, **details):
    event = {
        "deploy": start["deploy"],
        "result": result,
        "paths": paths(),
        "generation": generation(),
        **details,
    }
    for reply in runtime.iterdir():
        if re.fullmatch(r"[0-9a-f]{64}", reply.name):
            reply.unlink(missing_ok=True)
    if result != "failed":
        pending.unlink(missing_ok=True)
        for link in roots.iterdir():
            link.unlink()
    return event


def recover(start, reason):
    if switch_lock.exists():
        try:
            subprocess.run(
                ["flock", "--timeout", "10", switch_lock, "true"], check=True
            )
        except (OSError, subprocess.SubprocessError) as error:
            return finish(start, "failed", reason=reason, errors=[str(error)])
    original = start["paths"]
    number = start["generation"]
    errors = []
    try:
        if generation() != number:
            if number is None:
                profile.unlink(missing_ok=True)
            else:
                nix_env("--switch-generation", str(number))
        if "newest" in start:
            newer = [str(n) for n in generations() if n > start["newest"]]
            if newer:
                nix_env("--delete-generations", *newer)
    except (OSError, subprocess.SubprocessError) as error:
        errors.append(str(error))
    for key, action in [("boot", "boot"), ("current", "test")]:
        try:
            if paths()[key] != original[key] or (key == "boot" and start["installing"]):
                switch(original[key], action)
        except (RuntimeError, OSError) as error:
            errors.append(str(error))
    restored = (
        paths() == original
        and generation() == number
        and ("newest" not in start or max(generations(), default=0) == start["newest"])
    )
    result = "rolled-back" if restored else "failed"
    return finish(start, result, reason=reason, errors=errors)


def readings(predict):
    result = {}
    for unit in predict["restart"] + predict["reload"]:
        output = subprocess.run(
            [
                "systemctl",
                "show",
                "--full",
                "-p",
                "InvocationID,ReloadResult,ExecReload",
                "--",
                unit,
            ],
            text=True,
            check=False,
            capture_output=True,
        )
        if output.returncode != 0:
            continue
        fields = dict(
            line.split("=", 1) for line in output.stdout.splitlines() if "=" in line
        )
        stamp = (
            fields.get("ExecReload", "").partition("start_time=[")[2].partition("]")[0]
        )
        result[unit] = {
            "invocation": fields.get("InvocationID") or None,
            "reload": fields.get("ReloadResult") or None,
            "start": stamp if stamp and stamp != "n/a" else None,
        }
    return result


def expired(_signal, _frame):
    raise TimeoutError("confirmation timed out")


def trial(request):
    bound = request["bound"]
    original = paths()
    if any(original[key] != bound[key] for key in ("profile", "current")):
        return {"error": "binding-changed"}
    target = bound["target"]
    for key, path in {**original, "target": target}.items():
        link = roots / key
        link.unlink(missing_ok=True)
        if path:
            link.symlink_to(path)
    before = readings(request["predict"])
    start = {
        "deploy": secrets.token_hex(16),
        "paths": original,
        "generation": generation(),
        "installing": False,
    }
    save(start)
    token = secrets.token_hex(32)
    reply = runtime / token
    try:
        subprocess.run(
            [
                "systemd-run",
                "--quiet",
                "--collect",
                "--service-type=exec",
                f"--unit=flops-recover-{start['deploy']}",
                original["current"] + "/flops/deploy",
                "recover",
            ],
            check=True,
        )
        reboot = switch(target, "test")
        signal.signal(signal.SIGALRM, expired)
        signal.setitimer(signal.ITIMER_REAL, request["timeout"])
        try:
            (runtime / "token").write_text(token + "\n")
            after = readings(request["predict"])
            print(
                json.dumps({"token": token, "before": before, "after": after}),
                flush=True,
            )
            while not reply.exists():
                time.sleep(0.05)
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
        if paths() != {**original, "current": target}:
            return recover(start, "paths changed before confirmation")
        if request["mode"] == "switch":
            number = request.get("generation")
            if number is None:
                start["newest"] = max(generations(), default=0)
            start["installing"] = True
            save(start)
            if number is None:
                nix_env("--set", target)
            else:
                nix_env("--switch-generation", str(number))
            reboot |= switch(target, "boot")
            if paths() != dict.fromkeys(original, target):
                return recover(start, "the switch did not persist")
        return finish(start, "confirmed", rebootRequired=reboot)
    except (OSError, RuntimeError, subprocess.SubprocessError) as error:
        return recover(start, str(error))
    finally:
        (runtime / "token").unlink(missing_ok=True)
        reply.unlink(missing_ok=True)


def main():
    runtime.mkdir(mode=0o700, exist_ok=True)
    roots.mkdir(exist_ok=True)
    recovering = sys.argv[1:] == ["recover"]
    with (runtime / "lock").open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | (0 if recovering else fcntl.LOCK_NB))
        except BlockingIOError:
            return {"error": "locked"}
        if pending.exists():
            (runtime / "token").unlink(missing_ok=True)
            return recover(json.loads(pending.read_text()), "interrupted")
        if recovering:
            return None
        paths()
        print('{"ready":true}', flush=True)
        if select.select([sys.stdin], [], [], 1800)[0]:
            line = sys.stdin.readline()
            if line:
                return trial(json.loads(line))
    return None


if __name__ == "__main__":
    result = main()
    if result:
        print(json.dumps(result), flush=True)
