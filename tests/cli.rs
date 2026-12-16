use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

#[path = "cli/apply.rs"]
mod apply;

#[path = "../flops-worker/src/listener.rs"]
mod listener;
#[path = "../flops-worker/src/plan.rs"]
mod plan;
#[path = "../flops-worker/src/verify.rs"]
mod verify;

use flops_protocol::{
    Event, Failure, Generation, Link, Nixos, Observation, PROTOCOL, Prediction, Readings,
    ResultKind, TrialStatus, Verdict,
};

struct Repo {
    root: PathBuf,
    dir: PathBuf,
    cache: PathBuf,
    store: PathBuf,
}

const SSH: &str = r#"#!/bin/sh
root="$(dirname "$0")/.."
issued=fresh
system=/nix/store/ssssssssssssssssssssssssssssssss-flops-worker-0.1.0/bin/flops-worker
drifted() {
  case "$1" in
  /run/current-system/*|"$system") [ -e "$root/replies/$2.mismatch" ] ;;
  *) [ -e "$root/fallback-drifted" ] ;;
  esac
}
unquote() {
  printf '%s\n' "$1" | sed "s/^exec '//; s/'\$//"
}
wait_for_file() {
  count=0
  while [ ! -e "$1" ]; do
    [ "$count" -lt 100 ] || exit 255
    sleep 0.02
    count=$((count+1))
  done
}
printf '%s\n' "$*" >> "$root/ssh.args"
[ ! -e "$root/unreachable" ] || exit 255
for command; do :; done
if [ -e "$root/nushell" ] && printf '%s\n' "$command" | sed "s/'[^']*'//g" | grep -q '&&'; then
  echo "Error: nu::parser::shell_andand" >&2
  exit 1
fi
case "$*" in
*" build --print-out-paths "*)
  [ -e "$root/fallback" ] || { echo "error: cannot build the worker" >&2; exit 1; }
  echo "these 2 paths will be fetched" >&2
  mkdir -p "$root/links"
  touch "$root/links/${command##*/}"
  cat "$root/fallback"
  exit 0 ;;
*" test -L /var/lib/flops/"*)
  [ -e "$root/links/${command##*/}" ] || exit 1
  exit 0 ;;
*" rm -f /var/lib/flops/"*)
  rm -f "$root/links/${command##*/}"
  exit 0 ;;
*" /nix/var/nix/profiles/system-"*"-link/flops/worker")
  [ -d "$root/profiles" ] || exit 0
  eval "$(printf '%s\n' "$command" | sed "s|/nix/var/nix/profiles|$root/profiles|g")"
  exit ;;
*" /run/current-system/flops/worker")
  [ ! -e "$root/missing" ] || exit 1
  if [ -d "$root/fs" ]; then
    fs=$(cd "$root/fs" && pwd -P)
    resolved=$(eval "$(printf '%s\n' "$command" | sed "s|/run/current-system|$fs/run/current-system|g")") || exit
    printf '%s\n' "${resolved#"$fs"}"
    exit 0
  fi
  echo "$system"
  exit 0 ;;
*/run/current-system/flops/worker*)
  if [ -e "$root/missing" ]; then
    echo "sh: /run/current-system/flops/worker: not found" >&2
    exit 127
  fi ;;
esac
case " $* " in
*" -v "*)
  echo "debug1: Server host key: ssh-ed25519 SHA256:JJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJJ" >&2
  echo "debug1: Server host key: ssh-ed25519 SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" >&2
  ;;
esac
case "$*" in
*"/flops/worker' session"|*"/bin/flops-worker' session")
  args="$*"
  host="${args##* -- }"
  worker="${host#* }"
  worker=$(unquote "${worker% *}")
  host="${host%% *}"
  if drifted "$worker" "$host" || { [ -e "$root/switched-system" ] && [ "$worker" = /run/current-system/flops/worker ]; }; then
    touch "$root/drifted-session"
    echo '{"type":"hello","protocol":1}'
    exit 0
  fi
  echo '{"type":"hello","protocol":3}'
  [ -e "$root/case" ] || exit 255
  if [ "$(cat "$root/case")" = parallel ]; then
    case "$*" in
      *root@alpha.test*) me=alpha; other=web1 ;;
      *root@web1.test*) me=web1; other=alpha ;;
      *) exit 1 ;;
    esac
    touch "$root/$me"
    wait_for_file "$root/$other"
    if [ "$me" = alpha ]; then
      wait_for_file "$root/web1-ready"
      echo '{"type":"refused","error":{"kind":"locked"}}'
      exit 0
    fi
  fi
  echo '{"type":"available"}'
  while IFS= read -r request; do
    printf '%s\n' "$request" >> "$root/session.args"
    case "$request" in
      *'"inspect-closure"'*) echo '{"type":"closure-status","status":{"kind":"present"}}' ;;
      *'"stage"'*)
        if [ "$(cat "$root/case")" = prepare-gc ] && [ ! -e "$root/collected" ]; then
          touch "$root/collected"
          echo '{"type":"closure-status","status":{"kind":"missing"}}'
        else
          echo '{"type":"staged"}'
        fi ;;
      *) break ;;
    esac
  done
  echo "$request" > "$root/request"
  echo '{"type":"ready"}'
  [ "$(cat "$root/case")" != parallel ] || touch "$root/web1-ready"
  read -r go || exit 1
  [ "$go" = '{"type":"go"}' ] || exit 1
  if [ "$(cat "$root/case")" != premature ]; then
    rm -f "$root/verified" "$root/confirmed"
    if [ -f "$root/readings" ]; then
      reply="$root/readings"
    else
      case "$(cat "$root/case")" in
        mismatch|unknown) reply="$root/replies/trial-$(cat "$root/case")" ;;
        *) reply="$root/replies/trial" ;;
      esac
    fi
    cat "$reply"
    case "$(cat "$reply")" in *'"type":"end"'*) exit 0 ;; esac
    wait_for_file "$root/verified"
    if [ -f "$root/end" ]; then
      cat "$root/end"
      exit 0
    fi
    if [ ! -e "$root/confirmed" ]; then
      echo '{"type":"end","deploy":"test","result":"rolled-back"}'
      exit 0
    fi
  fi
  case "$(cat "$root/case")" in
    lost-result) exit 255 ;;
    recovery-failed) echo '{"type":"end","deploy":"test","result":"failed","reason":{"kind":"command","action":"install the boot entry","detail":"boot failed"},"errors":[{"kind":"command","action":"activate the system","detail":"Failed to restart hello.service"}]}' ;;
    *)
      [ ! -e "$root/installs-worker" ] || rm -f "$root/missing"
      [ ! -e "$root/installs-drift" ] || touch "$root/replies/$host.mismatch"
      [ ! -e "$root/installs-unreachable" ] || touch "$root/unreachable"
      echo '{"type":"end","deploy":"test","result":"confirmed","generation":2,"rebootRequired":false}' ;;
  esac
  exit 0 ;;
*"/run/flops/worker confirm")
  trap 'touch "$root/verified"' EXIT
  case "$(cat "$root/case")" in
    lost) exit 255 ;;
    key) echo "debug1: Server host key: ssh-ed25519 SHA256:OTHER" >&2 ;;
  esac
  echo '{"type":"hello","protocol":3}'
  case "$(cat "$root/case")" in
    token) echo '{"type":"challenge","token":"stale"}' ;;
    *) echo '{"type":"challenge","token":"fresh"}' ;;
  esac
  if IFS= read -r request && [ "$request" = "{\"type\":\"confirm\",\"token\":\"$issued\"}" ]; then
    echo "$issued" > "$root/confirmed"
    if [ "$(cat "$root/case")" = lost-ack ]; then exit 255; fi
    echo '{"type":"accepted"}'
  fi
  exit 0 ;;
*"/flops/worker' observe"|*"/bin/flops-worker' observe")
  while [ "$1" != "--" ]; do shift; done
  reply="$root/replies/$2"
  [ -f "$reply" ] || { echo "ssh: Could not resolve hostname $2" >&2; exit 255; }
  if drifted "$(unquote "${3% *}")" "$2"; then
    echo '{"type":"hello","protocol":1}'
  else
    echo '{"type":"hello","protocol":3}'
    cat "$reply"
  fi
  exit 0 ;;
*"/flops/worker' plan"|*"/bin/flops-worker' plan")
  while [ "$1" != "--" ]; do shift; done
  reply="$root/replies/$2.plan"
  [ -f "$reply" ] || exit 255
  echo '{"type":"hello","protocol":3}'
  IFS= read -r request || exit 1
  [ "$request" = '{"type":"plan-probe"}' ] || exit 1
  sed -n '1p' "$reply"
  while IFS= read -r request; do
    case "$request" in
      *'"inspect-closure"'*) echo '{"type":"closure-status","status":{"kind":"present"}}' ;;
      *) break ;;
    esac
  done
  [ -n "$request" ] || exit 0
  printf '%s\n' "$request" > "$root/plan.request"
  sed -n '2p' "$reply"
  exit 0 ;;
esac
exit 1
"#;

impl Repo {
    fn new(name: &str) -> Repo {
        let root = std::env::temp_dir().join(format!("flops-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("repo");
        std::fs::create_dir_all(&dir).unwrap();
        for dir in ["bin", "replies"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        let repo = Repo {
            dir,
            cache: root.join("cache"),
            store: root.join("store"),
            root,
        };
        repo.stub("ssh", SSH);
        repo.stub(
            "nix",
            "#!/bin/sh\nprintf '%s | %s\\n' \"$NIX_SSHOPTS\" \"$*\" >> \"$(dirname \"$0\")/../nix.args\"\nexit 1\n",
        );
        repo.git(&["init", "--quiet"]);
        repo
    }

    fn stub(&self, name: &str, script: &str) {
        let path = self.root.join("bin").join(name);
        std::fs::write(&path, script).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&path, mode).unwrap();
    }

    fn source(&self, hash: char, flake: &str) -> String {
        let name = format!("{}-source", hash.to_string().repeat(32));
        let dir = self.store.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("flake.nix"), flake).unwrap();
        dir.to_str().unwrap().to_string()
    }

    fn recorded(&self, tool: &str) -> String {
        std::fs::read_to_string(self.root.join(format!("{tool}.args"))).unwrap_or_default()
    }

    fn record_local_shell(&self) {
        self.stub(
            "sh",
            "#!/bin/sh\necho local >> \"$(dirname \"$0\")/../sh.args\"\nexit 1\n",
        );
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=flops",
                "-c",
                "user.email=flops@example.invalid",
            ])
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.dir.join(file), text).unwrap();
    }

    fn commit(&self, files: &[(&str, &str)]) -> String {
        for (file, text) in files {
            self.write(file, text);
        }
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", "change"]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn flops(&self, args: &[&str]) -> Output {
        self.command(args)
            .env("NIX_STORE_DIR", &self.store)
            .output()
            .unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_flops"));
        command
            .arg("--flake")
            .arg(&self.dir)
            .args(args)
            .env("XDG_CACHE_HOME", &self.cache)
            .env("PATH", self.path())
            .env_remove("NO_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .current_dir(Path::new("/"));
        command
    }

    fn path(&self) -> std::ffi::OsString {
        let mut dirs = vec![self.root.join("bin")];
        dirs.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        std::env::join_paths(dirs).unwrap()
    }

    fn reply(&self, host: &str, sections: &[(&str, &str)]) {
        let event = match observation(sections) {
            Ok(observation) => Event::Observed {
                observation: Box::new(observation),
            },
            Err(error) => Event::Refused { error },
        };
        self.worker_reply(host, &event);
    }

    fn worker_reply(&self, host: &str, event: &Event) {
        std::fs::write(
            self.root.join("replies").join(host),
            format!("{}\n", serde_json::to_string(event).unwrap()),
        )
        .unwrap();
    }

    fn json(&self, args: &[&str]) -> (i32, Value) {
        let output = self.flops(&[&["--json"], args].concat());
        let stderr = String::from_utf8_lossy(&output.stderr);
        let value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|e| panic!("{e}: {output:?}\n{stderr}"));
        (output.status.code().unwrap(), value)
    }
}

fn machine(name: &str, attr: &str, units: &[(&str, &str)]) -> String {
    let script: Vec<String> = units
        .iter()
        .map(|(unit, text)| format!("echo {unit} {text}"))
        .collect();
    let model: Vec<String> = units
        .iter()
        .map(|(unit, text)| format!(r#""{unit}".textHash = "{text}";"#))
        .collect();
    format!(
        r#"
        machines.{name} = {{ class = "nixos"; targetHost = "root@{name}.test"; attrPath = [ "nixosConfigurations" "{attr}" ]; }};
        configurations.{attr} = system "{name}" "{}" {{ {} }};"#,
        script.join("; "),
        model.concat()
    )
}

fn flake(machines: &[String]) -> String {
    format!(
        r#"{{
  outputs = {{ self }}:
    let
      system = name: text: units: {{
        config.system.build.toplevel = derivation {{
          name = "nixos-system-${{name}}";
          system = "x86_64-linux";
          builder = "/bin/sh";
          args = [ "-c" "eval \"$buildCommand\"" ];
          buildCommand = "mkdir $out\nmkdir -p $out/flops && ln -s ${{self}} $out/flops/source\n${{text}}";
        }};
        config.flops.model = {{ class = "nixos"; inherit units; }};
      }};
      inventory = {{ {} }};
    in
    {{
      nixosConfigurations = inventory.configurations;
      flops.data = {{
        machines = inventory.machines;
        tags.all.machines = builtins.attrNames inventory.machines;
      }};
    }};
}}
"#,
        machines.concat()
    )
}

#[test]
fn diff_compares_the_union_of_two_inventories() {
    let repo = Repo::new("inventories");
    let first = repo.commit(&[
        ("README.md", "one\n"),
        (
            "flake.nix",
            &flake(&[
                machine("web1", "web1", &[("nginx.service", "a")]),
                machine("old", "old", &[]).replace(r#""root@old.test""#, "null"),
                machine("moved", "moved", &[]).replace(r#"targetHost = "root@moved.test";"#, ""),
            ]),
        ),
    ]);
    let docs = repo.commit(&[("README.md", "two\n")]);
    let last = repo.commit(&[(
        "flake.nix",
        &flake(&[
            machine("web1", "web1", &[("nginx.service", "b")]),
            machine("new", "new", &[]),
            machine("moved", "elsewhere", &[]),
        ]),
    )]);

    let (code, value) = repo.json(&["diff", "--all", "--from", &first, "--to", &docs]);
    assert_eq!(code, 0, "{value}");
    assert!(
        value["machines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["change"] == "same")
    );
    let (code, value) = repo.json(&["diff", "--all", "--from", &docs, "--to", &last]);
    assert_eq!(code, 1, "{value}");
    let machines = value["machines"].as_array().unwrap();
    let changes: Vec<_> = machines
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m["change"].as_str().unwrap()))
        .collect();
    assert_eq!(
        changes,
        [
            ("moved", "same"),
            ("new", "added"),
            ("old", "removed"),
            ("web1", "changed")
        ]
    );
    assert_eq!(
        machines[3]["model"]["value"]["units"]["changed"],
        json!(["nginx.service"])
    );
    assert!(repo.recorded("ssh").is_empty());
}

#[test]
fn impure_lets_the_inventory_read_a_path_outside_the_flake() {
    let repo = Repo::new("impure");
    let outside = repo.root.join("outside");
    std::fs::write(&outside, "x").unwrap();
    let text = flake(&[machine("web1", "web1", &[])]).replace(
        "flops.data = {",
        &format!(
            "flops.data = builtins.seq (builtins.readFile {}) {{",
            outside.display()
        ),
    );
    let rev = repo.commit(&[("flake.nix", &text)]);

    let (code, value) = repo.json(&["diff", "--all", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 2, "{value}");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("pure evaluation mode"),
        "{value}"
    );

    let (code, value) = repo.json(&["--impure", "diff", "--all", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 0, "{value}");
}

#[test]
fn machines_rejects_import_from_derivation_even_with_impure() {
    let repo = Repo::new("ifd");
    repo.commit(&[(
        "flake.nix",
        r#"{
  outputs = _: {
    flops.data = import (derivation {
      name = "inventory.nix";
      system = "x86_64-linux";
      builder = "/bin/false";
    });
  };
}"#,
    )]);
    for args in [&["machines"][..], &["--impure", "machines"]] {
        let (code, value) = repo.json(args);
        assert_eq!(code, 2, "{value}");
        assert_eq!(value["error"]["source"], "iets", "{value}");
        assert!(
            value["error"]["message"]
                .as_str()
                .unwrap()
                .contains("'allow-import-from-derivation' is disabled"),
            "{value}"
        );
    }
}

#[test]
fn diff_text_has_one_row_per_change() {
    let repo = Repo::new("text");
    let first = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let last = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("nginx.service", "a")])]),
    )]);
    let output = repo.flops(&["diff", "--all", "--from", &first, "--to", &last]);
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with('╭') && lines.last().unwrap().ends_with('╯'));
    assert_eq!(cells(lines[1]), ["machine", "kind", "change", "item"]);
    assert_eq!(lines.len(), 6);
    let cells: Vec<_> = lines[4]
        .trim_matches('│')
        .split('│')
        .map(str::trim)
        .collect();
    assert_eq!(cells, ["web1", "unit", "added", "nginx.service"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn diff_reports_a_changed_state_version() {
    let repo = Repo::new("diff-state-version");
    let commit = |version: &str, units: &[(&str, &str)]| {
        repo.commit(&[(
            "flake.nix",
            &flake(&[machine("web1", "web1", units)]).replace(
                "inherit units; }",
                &format!(r#"inherit units; stateVersion = "{version}"; }}"#),
            ),
        )])
    };
    let first = commit("25.05", &[]);
    let last = commit("26.05", &[("nginx.service", "a")]);
    let (code, value) = repo.json(&["diff", "web1", "--from", &first, "--to", &last]);
    assert_eq!(code, 1, "{value}");
    assert_eq!(
        value["machines"][0]["model"]["value"]["stateVersion"],
        json!({"from": "25.05", "to": "26.05"})
    );
    let output = repo.flops(&["diff", "web1", "--from", &first, "--to", &last]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.lines()
            .any(|line| cells(line) == ["web1", "state version", "changed", "25.05 to 26.05"]),
        "{text}"
    );
}

#[test]
fn diff_reports_the_model_difference_of_one_machine() {
    let repo = Repo::new("diff");
    let first = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("a.service", "1")])]),
    )]);
    let docs = repo.commit(&[("README.md", "docs\n")]);
    let last = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("a.service", "2")])]),
    )]);

    let (code, value) = repo.json(&["diff", "web1", "--from", &first, "--to", &docs]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["change"], "same");

    let (code, value) = repo.json(&["diff", "web1", "--from", "HEAD~1"]);
    assert_eq!(code, 1, "{value}");
    let result = &value["machines"][0];
    assert_eq!(result["to"]["ref"], "HEAD");
    assert_eq!(result["to"]["dirty"], false);
    assert_eq!(result["to"]["rev"], last);
    assert!(
        result["to"]["out"]
            .as_str()
            .unwrap()
            .starts_with(repo.store.to_str().unwrap())
    );
    assert_eq!(
        result["model"]["value"]["units"]["changed"],
        json!(["a.service"])
    );
}

#[test]
fn an_unknown_tag_exits_two() {
    let repo = Repo::new("tag");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let (code, value) = repo.json(&["diff", "@typo", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 2);
    assert_eq!(value["error"]["code"], json!("usage"));
    assert_eq!(keys(&value), ["error"]);
}

fn keys(value: &Value) -> Vec<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn an_evaluation_error_keeps_the_code_of_iets() {
    let repo = Repo::new("eval");
    let rev = repo.commit(&[("flake.nix", "{ outputs = _: { }; }\n")]);
    let (code, value) = repo.json(&["diff", "--all", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 2);
    assert_eq!(value["error"]["code"], json!("missing-attr"));
    assert_eq!(value["error"]["source"], json!("iets"));
}

fn failing_inventory() -> String {
    flake(&[broken("web1")]).replace(
        "flops.data = {",
        r#"flops.data = {
          assertions = [
            { name = "unreachable"; message = "A server needs a peer."; }
            { name = "binding-changed"; message = "Server tags must match."; }
          ];"#,
    )
}

fn assert_inventory_error((code, value): (i32, Value)) {
    assert_eq!(code, 2, "{value}");
    let error = &value["error"];
    assert_eq!(error["source"], "flops", "{value}");
    assert_eq!(error["code"], "inventory-assertion", "{value}");
    assert_eq!(
        error["failures"],
        json!([
            {"name": "unreachable", "message": "A server needs a peer."},
            {"name": "binding-changed", "message": "Server tags must match."}
        ])
    );
}

#[test]
fn passing_assertions_leave_machine_errors_to_iets() {
    let repo = Repo::new("passing-assertions");
    let text =
        flake(&[broken("web1")]).replace("flops.data = {", "flops.data = { assertions = [];");
    repo.commit(&[("flake.nix", &text)]);
    repo.reply("root@web1.test", &sections(&nixos(B, "", A, "")));
    assert_eq!(repo.json(&["machines"]).0, 0);
    let (code, value) = repo.json(&["plan", "web1"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["source"], "iets");
    assert_eq!(value["error"]["code"], "throw");
    assert!(!repo.root.join("plan.request").exists());
}

#[test]
fn machines_and_plan_report_all_current_assertions_before_ssh() {
    let repo = Repo::new("current-assertions");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.commit(&[("flake.nix", &failing_inventory())]);
    assert_inventory_error(repo.json(&["machines"]));
    assert_inventory_error(repo.json(&["plan", "web1", "--to", &rev]));
    let text = String::from_utf8(repo.flops(&["machines"]).stderr).unwrap();
    assert!(
        text.contains("unreachable: A server needs a peer."),
        "{text}"
    );
    assert!(
        text.contains("binding-changed: Server tags must match."),
        "{text}"
    );
    assert_eq!(repo.recorded("ssh"), "");
    assert_eq!(repo.recorded("nix"), "");
}

#[test]
fn plan_and_diff_check_local_target_assertions_before_ssh() {
    let repo = Repo::new("target-assertions");
    let rev = repo.commit(&[("flake.nix", &failing_inventory())]);
    let out = repo.store.join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system");
    std::fs::create_dir_all(out.join("flops")).unwrap();
    std::fs::write(out.join("flops/revision"), &rev).unwrap();
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    for target in [rev.as_str(), out.to_str().unwrap()] {
        for command in ["plan", "diff"] {
            assert_inventory_error(repo.json(&[command, "web1", "--to", target]));
        }
    }
    assert_eq!(repo.recorded("ssh"), "");
    assert_eq!(repo.recorded("nix"), "");
}

#[test]
fn plan_checks_all_observed_assertions_before_copy_or_dry_activation() {
    let repo = Repo::new("observed-assertions");
    let bad = repo.commit(&[("flake.nix", &failing_inventory())]);
    let good = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[]), host("web2", "nixos")]),
    )]);
    let out = repo.out(&good);
    std::fs::create_dir_all(&out).unwrap();
    repo.reply_plan("root@web1.test", &planned(&out, &out, ""));
    for (name, current, rev) in [("web1", out.as_str(), &good), ("web2", B, &bad)] {
        let mut reply = nixos(current, "", A, "");
        reply.push(("generations", format!("2 {current} - {rev}\n")));
        reply.push(("current-model", "{}\n".into()));
        repo.reply(&format!("root@{name}.test"), &sections(&reply));
    }
    assert_inventory_error(repo.json(&["plan", "--all", "--to", "gen:2"]));
    assert_eq!(observations(&repo), 2);
    assert_eq!(repo.recorded("nix"), "");
    assert!(!repo.root.join("plan.request").exists());
}

#[test]
fn an_error_inside_a_historical_inventory_keeps_the_iets_code() {
    let repo = Repo::new("historical-error");
    let text = flake(&[machine("web1", "web1", &[])]);
    repo.commit(&[("flake.nix", &text)]);
    for (hash, expression, expected) in [
        ('1', r#"throw "invalid inventory""#, "throw"),
        ('2', "{}.missing", "missing-attr"),
    ] {
        let source = repo.source(hash, &text.replacen("inventory.machines", expression, 1));
        repo.reply("root@web1.test", &sections(&nixos(B, &source, A, "")));
        let (code, value) = repo.json(&["plan", "web1", "--to", "gen:2"]);
        assert_eq!(code, 2, "{value}");
        assert_eq!(value["error"]["source"], "iets", "{value}");
        assert_eq!(value["error"]["code"], expected, "{value}");
        assert!(value["error"].get("failures").is_none());
    }
    assert_eq!(repo.recorded("nix"), "");
    assert!(!repo.root.join("plan.request").exists());
}

fn broken(name: &str) -> String {
    format!(
        r#"
        machines.{name} = {{ class = "nixos"; targetHost = "root@{name}.test"; attrPath = [ "nixosConfigurations" "{name}" ]; }};
        configurations.{name} = {{ config.system.build.toplevel = throw "{name} does not evaluate"; config.flops.model = {{ class = "nixos"; units = {{ }}; }}; }};"#
    )
}

fn runs(stderr: &[u8], command: &str) -> Vec<String> {
    let prefix = format!("+ iets {command} ");
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| line.starts_with(&prefix))
        .map(String::from)
        .collect()
}

fn batched_and_alone(run: impl Fn(&[&str]) -> Output, args: &[&str]) -> (Output, Output) {
    let batched = run(&[&["--json", "-v", "--eval-batch", "1"], args].concat());
    let alone = run(&[&["--json", "-v", "--eval-batch", "0"], args].concat());
    assert_eq!(
        (
            batched.status.code(),
            String::from_utf8_lossy(&batched.stdout)
        ),
        (alone.status.code(), String::from_utf8_lossy(&alone.stdout)),
    );
    assert_eq!(runs(&alone.stderr, "eval-jobs"), Vec::<String>::new());
    (batched, alone)
}

fn two_revisions(repo: &Repo, last: &[String]) -> (String, String) {
    let first = repo.commit(&[(
        "flake.nix",
        &flake(&[
            machine("web1", "web1", &[("nginx.service", "a")]),
            machine("web2", "web2", &[]),
            machine("web3", "web3", &[]),
        ]),
    )]);
    let last = repo.commit(&[("flake.nix", &flake(last))]);
    (first, last)
}

#[test]
fn a_batch_that_fails_falls_back_to_one_process_per_value() {
    let repo = Repo::new("batch");
    repo.stub(
        "iets",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$(dirname "$0")/../iets.args"
PATH="${PATH#*:}" exec iets "$@"
"#,
    );
    let (first, last) = two_revisions(
        &repo,
        &[
            machine("web1", "web1", &[("nginx.service", "b")]),
            machine("web2", "web2", &[]),
            machine("web3", "web3", &[]),
        ],
    );
    let (batched, _) = batched_and_alone(
        |args| repo.flops(args),
        &["diff", "--all", "--from", &first, "--to", &last],
    );
    assert_eq!(runs(&batched.stderr, "eval-jobs").len(), 1);
    assert!(
        runs(&batched.stderr, "eval")
            .iter()
            .any(|call| call.contains(".toplevel.outPath"))
    );
    let calls = repo.recorded("iets");
    assert!(calls.lines().any(|call| call.starts_with("diff ")));
    for call in calls.lines() {
        assert!(
            call.contains(" --option allow-import-from-derivation false "),
            "{call}"
        );
    }
    let value: Value = serde_json::from_slice(&batched.stdout).unwrap();
    assert_eq!(value["machines"][0]["change"], "changed");
}

#[test]
fn a_machine_that_does_not_evaluate_fails_alike_with_and_without_a_batch() {
    let repo = Repo::new("batch-error");
    let (first, last) = two_revisions(
        &repo,
        &[
            machine("web1", "web1", &[("nginx.service", "b")]),
            broken("web2"),
            machine("web3", "web3", &[]),
        ],
    );
    let (batched, _) = batched_and_alone(
        |args| repo.flops(args),
        &["diff", "--all", "--from", &first, "--to", &last],
    );
    let value: Value = serde_json::from_slice(&batched.stdout).unwrap();
    assert_eq!(value["error"]["source"], json!("iets"), "{value}");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("web2 does not evaluate"),
        "{value}"
    );
}

#[test]
#[ignore = "needs a nix daemon; writes .drv files to the store"]
fn a_batch_in_the_store_gives_the_diff_of_one_process_per_value() {
    let repo = Repo::new("batch-store");
    let run = |args: &[&str]| repo.command(args).output().unwrap();
    let (first, last) = two_revisions(
        &repo,
        &[
            machine("web1", "web1", &[("nginx.service", "b")]),
            machine("web2", "web2", &[]),
            machine("web3", "web3", &[]),
        ],
    );
    let (batched, _) = batched_and_alone(run, &["diff", "--all", "--from", &first, "--to", &last]);
    let value: Value = serde_json::from_slice(&batched.stdout).unwrap();
    assert_eq!(value["machines"][0]["change"], "changed", "{value}");
    assert_eq!(runs(&batched.stderr, "eval-jobs").len(), 6);
    let diffs = runs(&batched.stderr, "diff");
    assert_eq!(diffs.len(), 3, "{diffs:?}");
    for line in diffs {
        let words: Vec<&str> = line.split_whitespace().rev().take(2).collect();
        assert!(words.iter().all(|w| w.ends_with(".drv")), "{line}");
    }

    let (_, last) = two_revisions(
        &repo,
        &[
            machine("web1", "web1", &[("nginx.service", "b")]),
            broken("web2"),
            machine("web3", "web3", &[]),
        ],
    );
    let (batched, _) = batched_and_alone(run, &["diff", "--all", "--from", &first, "--to", &last]);
    let value: Value = serde_json::from_slice(&batched.stdout).unwrap();
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("web2 does not evaluate"),
        "{value}"
    );
}

#[test]
fn help_with_json_describes_each_command_its_effects_and_the_exit_codes() {
    let repo = Repo::new("help");
    let (code, value) = repo.json(&["help"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.json(&["--help"]).1, value);
    let output = repo.flops(&["help", "--json"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        value
    );
    assert_eq!(
        keys(&value),
        ["commands", "effects", "exitCodes", "format", "usage"]
    );
    assert_eq!(value["format"], json!(1));
    let help = &value;
    assert_eq!(
        help["usage"],
        json!("flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]")
    );
    let tags: Vec<&str> = help["effects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|effect| {
            assert!(effect["meaning"].as_str().is_some_and(|m| !m.is_empty()));
            effect["name"].as_str().unwrap()
        })
        .collect();
    assert_eq!(
        tags,
        [
            "evaluate-flake",
            "write-local-store",
            "observe-target",
            "build-target-worker",
            "run-target-code-as-root",
            "deploy",
            "fetch-pull-request"
        ]
    );
    let effects: Vec<(&str, Vec<&str>)> = help["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| {
            let name = command["name"].as_str().unwrap();
            let usage = command["usage"].as_str().unwrap();
            assert!(usage.starts_with(name), "{command}");
            if name == "diff" {
                assert_eq!(usage, "diff [HOST...] [--all] [--from REF] [--to REF]");
            }
            if name == "status" {
                assert_eq!(usage, "status [HOST...] [--all]");
            }
            if name == "apply" {
                assert!(usage.contains("[--allow-state-version-change]"), "{usage}");
            }
            assert!(!command["summary"].as_str().unwrap().contains('\n'));
            let effects = command["effects"].as_array().unwrap();
            (name, effects.iter().map(|e| e.as_str().unwrap()).collect())
        })
        .collect();
    assert_eq!(
        effects,
        [
            ("help", vec![]),
            ("version", vec![]),
            ("machines", vec!["evaluate-flake"]),
            (
                "status",
                vec!["evaluate-flake", "observe-target", "build-target-worker"]
            ),
            (
                "show",
                vec!["evaluate-flake", "observe-target", "build-target-worker"]
            ),
            (
                "generations",
                vec!["evaluate-flake", "observe-target", "build-target-worker"]
            ),
            (
                "diff",
                vec![
                    "evaluate-flake",
                    "write-local-store",
                    "observe-target",
                    "build-target-worker",
                    "fetch-pull-request"
                ]
            ),
            (
                "plan",
                vec![
                    "evaluate-flake",
                    "write-local-store",
                    "observe-target",
                    "build-target-worker",
                    "run-target-code-as-root",
                    "fetch-pull-request"
                ]
            ),
            (
                "apply",
                vec![
                    "evaluate-flake",
                    "write-local-store",
                    "observe-target",
                    "build-target-worker",
                    "run-target-code-as-root",
                    "deploy",
                    "fetch-pull-request"
                ]
            ),
            (
                "rollback",
                vec![
                    "evaluate-flake",
                    "write-local-store",
                    "observe-target",
                    "build-target-worker",
                    "run-target-code-as-root",
                    "deploy"
                ]
            ),
        ]
    );
    let codes: Vec<u64> = help["exitCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|exit| {
            let meaning = exit["meaning"].as_str().unwrap();
            assert!(!meaning.contains("status"), "{meaning}");
            exit["code"].as_u64().unwrap()
        })
        .collect();
    assert_eq!(codes, [0, 1, 2, 3, 75, 76]);
    let meaning = help["exitCodes"][2]["meaning"].as_str().unwrap();
    assert!(
        meaning.contains("recovery of an interrupted trial"),
        "{meaning}"
    );

    let text = String::from_utf8(repo.flops(&["help"]).stdout).unwrap();
    assert!(
        text.contains("SSH") && text.contains("targetHost"),
        "{text}"
    );
    for form in ["git revision", "#N", "/nix/store/", "gen:N"] {
        assert!(text.contains(form), "{form}: {text}");
    }
    let observe = help["effects"][2]["meaning"].as_str().unwrap();
    assert!(
        observe.contains("SSH") && !observe.contains("null"),
        "{observe}"
    );
    for command in help["commands"].as_array().unwrap() {
        for field in ["usage", "summary"] {
            let line = command[field].as_str().unwrap();
            assert!(text.contains(line), "{field} {line}: {text}");
        }
    }
}

#[test]
fn the_usage_says_in_one_line_that_exit_1_is_a_difference_with_a_result() {
    let repo = Repo::new("help-exit");
    let output = repo.flops(&["help"]);
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().filter(|l| l.contains("exit 1")).collect();
    let [line] = lines[..] else { panic!("{text}") };
    assert!(!line.contains("status"), "{line}");
    for word in ["diff succeeded", "difference", "--json", "result"] {
        assert!(line.contains(word), "{word}: {line}");
    }
    let output = repo.flops(&["--bogus"]);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(line), "{stderr}");
}

#[test]
#[cfg(target_os = "linux")]
fn a_stdout_that_cannot_be_written_exits_2() {
    let repo = Repo::new("full");
    for args in [&["help"][..], &["--json", "help"], &["--json", "version"]] {
        let full = std::fs::File::options()
            .write(true)
            .open("/dev/full")
            .unwrap();
        let output = repo.command(args).stdout(full).output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.contains("stdout"), "{args:?}: {stderr}");
    }
}

#[test]
fn a_bad_command_line_with_json_prints_only_the_error() {
    let repo = Repo::new("usage");
    let (code, value) = repo.json(&["diff", "web1", "--to"]);
    assert_eq!(code, 2);
    assert_eq!(keys(&value), ["error"]);
    assert_eq!(value["error"]["code"], json!("usage"));
}

#[test]
fn version_with_json_prints_the_version() {
    let repo = Repo::new("version");
    let (code, value) = repo.json(&["version"]);
    assert_eq!(code, 0);
    let mut expected = json!({ "version": env!("CARGO_PKG_VERSION") });
    if let Some(rev) = option_env!("FLOPS_REV") {
        expected["worker"] = format!("github:mulatta/flops/{rev}#flops-worker").into();
    }
    assert_eq!(value, expected);
}

#[test]
fn version_with_json_names_the_worker_that_the_environment_selects() {
    let repo = Repo::new("version-worker");
    let output = repo
        .command(&["--json", "version"])
        .env("FLOPS_WORKER_FLAKE", "path:/srv/flops")
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        value,
        json!({ "version": env!("CARGO_PKG_VERSION"), "worker": "path:/srv/flops#flops-worker" })
    );
}

fn cells(row: &str) -> Vec<&str> {
    row.trim_matches('│').split('│').map(str::trim).collect()
}

fn host(name: &str, class: &str) -> String {
    format!(
        r#"
        machines.{name} = {{ class = "{class}"; targetHost = "root@{name}.test"; attrPath = [ "{class}Configurations" "{name}" ]; }};"#
    )
}

const A: &str = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nixos-system-web1";
const B: &str = "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1-27.05.1234";
const S: &str = "/nix/store/ssssssssssssssssssssssssssssssss-source";

fn nixos(current: &str, source: &str, booted: &str, failed: &str) -> Vec<(&'static str, String)> {
    vec![
        ("current", format!("{current}\n")),
        ("current-source", format!("{source}\n")),
        ("profile", "system-2-link\n".into()),
        (
            "generations",
            format!("1 {booted} \n2 {current} {source}\n"),
        ),
        ("booted", format!("{booted}\n")),
        ("booted-source", String::new()),
        ("failed", failed.into()),
        ("uid", "0\n".into()),
        (
            "listeners",
            "tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*\n".into(),
        ),
    ]
}

fn observation(sections: &[(&str, &str)]) -> Result<Observation, Failure> {
    let get = |key| {
        sections
            .iter()
            .rev()
            .find(|(name, _)| *name == key)
            .map_or("", |(_, value)| *value)
    };
    let optional = |value: &str| {
        (!value.trim().is_empty() && value.trim() != "-").then(|| value.trim().to_owned())
    };
    let link = |out, source, revision| Link {
        out: get(out).trim().into(),
        source: optional(get(source)),
        revision: optional(get(revision)),
    };
    let current = link("current", "current-source", "current-revision");
    let booted = (!get("booted").trim().is_empty()).then(|| Nixos {
        booted: link("booted", "booted-source", "booted-revision"),
        boot_parts: sections
            .iter()
            .find(|(key, _)| *key == "boot-parts")
            .map(|(_, text)| text.lines().map(str::to_owned).collect()),
    });
    let failed_units = get("failed")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            if booted.is_some() {
                fields.next().map(str::to_owned)
            } else {
                let code = fields.nth(1)?.parse::<i32>().ok()?;
                let job = fields.next()?;
                (code != 0 && job.starts_with("org.nixos.")).then(|| job.to_owned())
            }
        })
        .collect();
    let mut listeners = if booted.is_some() {
        listener::ss(get("listeners"), get("uid").trim().parse().unwrap())
    } else {
        listener::lsof(get("listeners"))
    }
    .map_err(|detail| Failure::Io {
        action: "parse sockets".into(),
        detail,
    })?;
    listener::name_interfaces(&mut listeners, get("interfaces"));
    let profile = get("profile")
        .trim()
        .strip_prefix("system-")
        .and_then(|name| name.strip_suffix("-link"))
        .and_then(|n| n.parse().ok());
    let mut generations = get("generations")
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            Generation {
                number: fields.next().unwrap().parse().unwrap(),
                link: Link {
                    out: fields.next().unwrap().into(),
                    source: fields.next().and_then(optional),
                    revision: fields.next().and_then(optional),
                },
            }
        })
        .collect::<Vec<_>>();
    generations.sort_by_key(|generation| generation.number);
    let mut state = Observation {
        current,
        booted,
        profile,
        generations,
        failed_units,
        listeners,
        boot_entry: None,
        trial: TrialStatus::Absent,
        model: optional(get("current-model")),
        deriver: optional(get("current-deriver")),
        verification: None,
    };
    if state.model.is_some() {
        state.verification = Some(
            verify::check(
                &state,
                &state.current.out,
                &Prediction::default(),
                &Readings::new(),
                &Readings::new(),
            )
            .map_err(|error| Failure::Io {
                action: "parse flops/model.json".into(),
                detail: error.to_string(),
            })?,
        );
    }
    Ok(state)
}

fn sections<'a>(list: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    list.iter()
        .map(|(name, body)| (*name, body.as_str()))
        .collect()
}

#[test]
fn status_rejects_to_before_reading_machines() {
    let repo = Repo::new("status-to");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    let (code, value) = repo.json(&["status", "--all", "--to", "HEAD"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["code"], "usage");
    assert!(repo.recorded("ssh").is_empty());
}

#[test]
fn status_prints_what_each_machine_reports() {
    let repo = Repo::new("status");
    repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos"), host("laptop", "darwin")]),
    )]);
    let web1 = nixos(B, S, A, "nginx.service loaded failed failed nginx\n");
    repo.reply("root@web1.test", &sections(&web1));
    let d = "/nix/store/dddddddddddddddddddddddddddddddd-darwin-system-26.11.abc";
    repo.reply(
        "root@laptop.test",
        &[
            ("current", &format!("{d}\n")),
            ("current-source", ""),
            ("profile", "system-7-link\n"),
            ("generations", &format!("7 {d} \n")),
            ("failed", ""),
            ("listeners", ""),
        ],
    );

    let (code, value) = repo.json(&["status", "--all"]);
    assert_eq!(code, 0, "{value}");
    let machines = &value["machines"];
    assert_eq!(machines[0]["name"], json!("laptop"));
    assert_eq!(
        machines[0]["current"],
        json!({ "value": { "out": d, "source": null, "revision": null }, "evidence": "observed" })
    );
    assert_eq!(machines[0]["profile"]["value"], json!(7));
    assert_eq!(
        machines[0]["booted"]["reason"],
        json!("unsupported-platform")
    );
    assert_eq!(machines[0]["failedUnits"]["value"], json!([]));
    assert_eq!(machines[1]["name"], json!("web1"));
    assert_eq!(machines[1]["booted"]["value"]["out"], json!(A));
    assert_eq!(machines[1]["current"]["value"]["source"], json!(S));
    assert_eq!(
        machines[1]["failedUnits"],
        json!({ "value": ["nginx.service"], "evidence": "observed" })
    );

    let output = repo.flops(&["status", "--all"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text,
        "\
╭───┬─────────┬────────────────────────────────────┬──────────┬───────────────╮
│   │ machine │ = source                           │ ~ boot   │ ~ failed      │
├───┼─────────┼────────────────────────────────────┼──────────┼───────────────┤
│ ? │ laptop  │ unknown · darwin 26.11.abc ddddddd │          │               │
│ ✗ │ web1    │ unknown · nixos 27.05.1234 bbbbbbb │ required │ nginx.service │
╰───┴─────────┴────────────────────────────────────┴──────────┴───────────────╯
"
    );
}

#[test]
fn clicolor_force_colors_a_pipe_unless_no_color_is_set() {
    let repo = Repo::new("status-color");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    repo.reply("root@web1.test", &sections(&nixos(B, S, A, "")));
    let status = |env: &[(&str, &str)]| {
        let output = repo
            .command(&["status", "--all"])
            .env("NIX_STORE_DIR", &repo.store)
            .envs(env.iter().copied())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(status(&[]).starts_with('╭'));
    assert!(status(&[("CLICOLOR_FORCE", "1")]).starts_with("\x1b[2m╭"));
    assert!(status(&[("CLICOLOR_FORCE", "0")]).starts_with('╭'));
    assert!(status(&[("CLICOLOR_FORCE", "")]).starts_with('╭'));
    assert!(status(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")]).starts_with('╭'));
    assert!(status(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "")]).starts_with("\x1b[2m╭"));
}

#[test]
fn status_places_each_machine_against_main() {
    let repo = Repo::new("status-position");
    let old = repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos"), host("web2", "nixos")]),
    )]);
    repo.commit(&[("README", "x")]);
    repo.git(&["branch", "-M", "main"]);
    let mut web1 = nixos(B, S, A, "");
    web1.push(("current-revision", format!("{old}\n")));
    repo.reply("root@web1.test", &sections(&web1));
    repo.reply("root@web2.test", &sections(&nixos(B, S, A, "")));

    let committed: i64 = repo
        .git(&["log", "-1", "--format=%ct", &old])
        .trim()
        .parse()
        .unwrap();

    let (_, value) = repo.json(&["status", "--all"]);
    let machines = &value["machines"];
    assert_eq!(
        machines[0]["position"],
        json!({
            "value": { "ref": "main", "rev": old, "dirty": false, "committed": committed, "place": "onRef", "behind": 1 },
            "evidence": "computed"
        })
    );
    assert_eq!(machines[1]["position"]["value"]["place"], json!("unknown"));
    assert_eq!(
        machines[1]["position"]["value"]["reason"],
        json!("no-revision")
    );
}

#[test]
fn status_json_carries_every_detail_for_agents() {
    let repo = Repo::new("status-json");
    let rev = repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos"), host("gone", "nixos")]),
    )]);
    repo.git(&["branch", "-M", "main"]);
    let mut web1 = nixos(B, S, A, "");
    web1.push(("current-revision", format!("{rev}-dirty\n")));
    web1.push(("boot-parts", "kernel\n".into()));
    repo.reply("root@web1.test", &sections(&web1));

    let (code, result) = repo.json(&["status", "--all"]);
    assert_eq!(code, 75, "{result}");
    assert_eq!(keys(&result), ["machines", "observedAt", "ref", "version"]);
    for machine in result["machines"].as_array().unwrap() {
        assert!(machine.get("differs").is_none(), "{machine}");
    }
    assert_eq!(result["version"], json!(1));
    assert!(result["observedAt"].as_i64().unwrap() > 1_700_000_000);
    let gone = &result["machines"][0];
    assert_eq!(gone["reachable"], json!(false));
    assert_eq!(gone["state"], json!("problem"));
    assert_eq!(gone["error"]["code"], json!("unreachable"));
    let web1 = &result["machines"][1];
    assert_eq!(web1["class"], json!("nixos"));
    assert_eq!(web1["targetHost"], json!("root@web1.test"));
    assert_eq!(web1["reachable"], json!(true));
    assert_eq!(web1["state"], json!("pending"));
    assert_eq!(web1["current"]["evidence"], json!("observed"));
    assert_eq!(web1["current"]["value"]["out"], json!(B));
    assert_eq!(web1["current"]["value"]["source"], json!(S));
    assert_eq!(
        web1["current"]["value"]["revision"],
        json!(format!("{rev}-dirty"))
    );
    assert_eq!(web1["booted"]["value"]["out"], json!(A));
    assert_eq!(web1["generations"]["value"][1]["number"], json!(2));
    assert_eq!(web1["bootParts"]["value"], json!(["kernel"]));
    assert_eq!(web1["bootRequired"]["value"], json!(true));
    assert_eq!(web1["position"]["value"]["behind"], json!(0));
    assert_eq!(web1["position"]["value"]["rev"], json!(rev));
    assert_eq!(web1["position"]["value"]["dirty"], json!(true));
}

#[test]
fn status_text_keeps_reachable_and_unreachable_machines() {
    let repo = Repo::new("status-text");
    repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos"), host("gone", "nixos")]),
    )]);
    repo.reply("root@web1.test", &sections(&nixos(A, S, A, "")));

    let output = repo.flops(&["status", "--all"]);
    assert_eq!(output.status.code(), Some(75));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 6, "{text}");
    assert_eq!(
        cells(lines[1]),
        ["", "machine", "= source", "~ boot", "~ failed"]
    );
    assert!(
        lines[3].starts_with("\u{2502} \u{2717} \u{2502} gone    \u{2502} unreachable: "),
        "{text}"
    );
    assert!(lines[4].contains(" web1 "), "{text}");
    assert!(lines[4].contains(" ok "), "{text}");
    assert!(lines[4].trim_end().ends_with("\u{2502}"), "{text}");
}

#[test]
fn show_counts_each_protocol_and_port_once_across_addresses_and_scopes() {
    let repo = Repo::new("show-ports");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    let mut reply = nixos(B, S, B, "alpha.service\nbeta.service\n");
    reply.push(("current-revision", "1234567890-dirty\n".into()));
    reply.push((
        "interfaces",
        "net0 192.0.2.1/24\nnet0 192.0.2.2/24\nnet1 192.0.2.2/24\n".into(),
    ));
    let sockets = r#"udp UNCONN 0 0 *:22 *:*
tcp LISTEN 0 1 [::1]:53 [::]:*
tcp LISTEN 0 1 127.1.2.3:53 0.0.0.0:*
udp UNCONN 0 0 [fe80::1]%lo:53 [::]:*
tcp LISTEN 0 1 192.0.2.2:443 0.0.0.0:*
tcp LISTEN 0 1 192.0.2.1:443 0.0.0.0:* users:(("worker",pid=3,fd=1))
tcp LISTEN 0 1 [fe80::1%net0]:443 [::]:* users:(("worker",pid=4,fd=1),("helper",pid=5,fd=1))
tcp LISTEN 0 1 0.0.0.0:22 0.0.0.0:* users:(("server",pid=1,fd=3))
tcp LISTEN 0 1 [::]:22 [::]:* users:(("server",pid=1,fd=4),("server",pid=2,fd=3))
tcp LISTEN 0 1 127.0.0.1:22 0.0.0.0:*
"#;
    reply
        .iter_mut()
        .find(|(key, _)| *key == "listeners")
        .unwrap()
        .1 = sockets.into();
    repo.reply("root@web1.test", &sections(&reply));
    let text = String::from_utf8(repo.flops(&["show", "web1"]).stdout).unwrap();
    let rows: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with('│'))
        .map(cells)
        .collect();
    assert_eq!(
        &rows[1..],
        [
            ["current", "nixos 27.05.1234 bbbbbbb rev 1234567-dirty"],
            ["profile", "2"],
            ["failed", "alpha.service"],
            ["", "beta.service"],
            ["ports", "3 open, 2 local"],
        ]
    );
    let (code, json) = repo.json(&["show", "web1"]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["listeners"]["evidence"], "observed");
    let sockets = json["listeners"]["value"].as_array().unwrap();
    assert_eq!(sockets.len(), 10);
    assert!(
        sockets
            .iter()
            .any(|socket| socket["address"] == "192.0.2.1" && socket["interface"] == "net0")
    );
    let socket = sockets
        .iter()
        .find(|socket| socket["address"] == "[::]")
        .unwrap();
    assert_eq!(
        socket["owners"]["value"],
        json!([
            {"name": "server", "pid": 1},
            {"name": "server", "pid": 2}
        ])
    );
    assert_eq!(json["revision"]["value"], "1234567890-dirty");
}

#[test]
fn show_distinguishes_no_listeners_from_loopback_only_ports() {
    let repo = Repo::new("show-local");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    let mut reply = nixos(B, S, B, "");
    reply.retain(|(key, _)| *key != "listeners");
    for (sockets, expected) in [
        ("", "none"),
        ("tcp LISTEN 0 1 [::1]:53 [::]:*\n", "1 local"),
    ] {
        let mut fields = sections(&reply);
        fields.push(("listeners", sockets));
        repo.reply("root@web1.test", &fields);
        let text = String::from_utf8(repo.flops(&["show", "web1"]).stdout).unwrap();
        assert!(
            text.lines().any(|line| cells(line) == ["ports", expected]),
            "{text}"
        );
    }
}

#[test]
fn show_and_generations_report_state_and_history_separately() {
    let repo = Repo::new("show");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    repo.reply("root@web1.test", &sections(&nixos(B, S, A, "")));
    let (code, value) = repo.json(&["show", "web1"]);
    assert_eq!(code, 0, "{value}");
    let result = &value;
    assert_eq!(result["current"]["value"], json!(B));
    assert!(result.get("generations").is_none());
    repo.stub("uname", "#!/bin/sh\necho web1\n");
    assert_eq!(repo.json(&["show"]).1, value);
    let (code, history) = repo.json(&["generations"]);
    assert_eq!(code, 0, "{history}");
    assert_eq!(
        history["generations"]["value"],
        json!([
            { "number": 1, "out": A, "source": null, "revision": null, "current": false, "booted": true },
            { "number": 2, "out": B, "source": S, "revision": null, "current": true, "booted": false }
        ])
    );
    for (command, count) in [("show", 4), ("generations", 2)] {
        let text = String::from_utf8(repo.flops(&[command]).stdout).unwrap();
        assert!(
            text.starts_with('╭') && text.trim_end().ends_with('╯'),
            "{text}"
        );
        let headers = cells(text.lines().nth(1).unwrap());
        if command == "show" {
            assert_eq!(headers, ["field", "value"]);
            assert!(text.contains("booted"));
            assert!(!text.contains("failed"));
        } else {
            assert_eq!(headers, ["generation", "system", "current", "booted"]);
        }
        assert_eq!(text.lines().count(), count + 4);
        assert!(text.contains("nixos 27.05.1234 bbbbbbb"), "{text}");
        assert!(!text.contains("/nix/store"));
    }
    assert_eq!(
        result["listeners"]["value"],
        json!([{ "protocol": "tcp", "address": "0.0.0.0", "port": 22,
            "owners": { "value": [], "evidence": "observed" } }])
    );
}

#[test]
fn show_reports_udp_processes_and_why_an_owner_is_missing() {
    let repo = Repo::new("listener-owners");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    let mut reply = nixos(B, S, A, "");
    reply.iter_mut().find(|(key, _)| *key == "uid").unwrap().1 = "1000\n".into();
    reply.iter_mut().find(|(key, _)| *key == "listeners").unwrap().1.push_str(
        r#"udp UNCONN 0 0 [::]:655 [::]:* users:(("test daemon",pid=1,fd=11),("helper",pid=2,fd=9))
"#,
    );
    repo.reply("root@web1.test", &sections(&reply));
    let (code, value) = repo.json(&["show", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(
        value["listeners"],
        json!({
            "evidence": "observed",
            "value": [
                {"protocol": "tcp", "address": "0.0.0.0", "port": 22,
                 "owners": {"value": null, "evidence": null, "reason": "needs-root"}},
                {"protocol": "udp", "address": "[::]", "port": 655,
                 "owners": {"value": [{"name": "test daemon", "pid": 1}, {"name": "helper", "pid": 2}], "evidence": "observed"}}
            ]
        })
    );
    let text = String::from_utf8(repo.flops(&["show", "web1"]).stdout).unwrap();
    assert!(
        text.lines().any(|line| cells(line) == ["ports", "2 open"]),
        "{text}"
    );
}

#[test]
fn an_unreachable_machine_exits_75() {
    let repo = Repo::new("unreachable");
    repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos"), host("gone", "nixos")]),
    )]);
    repo.reply("root@web1.test", &sections(&nixos(B, S, A, "")));

    let (code, value) = repo.json(&["show", "gone"]);
    assert_eq!(code, 75, "{value}");
    assert_eq!(value["error"]["code"], json!("unreachable"));
    assert_eq!(value["error"]["source"], json!("ssh"));

    let (code, value) = repo.json(&["status", "--all"]);
    assert_eq!(code, 75, "{value}");
    let machines = &value["machines"];
    assert_eq!(machines[0]["error"]["code"], json!("unreachable"));
    assert_eq!(machines[0]["current"]["reason"], json!("unreachable"));
    assert_eq!(machines[1]["current"]["value"]["out"], json!(B));
}

#[test]
fn diff_ignores_revision_changes_when_the_deriver_is_missing_locally() {
    let repo = Repo::new("missing-deriver");
    let text = flake(&[machine("web1", "web1", &[])]).replace(
        "ln -s ${self} $out/flops/source",
        r"printf '%s\\n' ${self.rev} > $out/flops/revision",
    );
    let old = repo.commit(&[("flake.nix", &text)]);
    let new = repo.commit(&[("README.md", "docs\n")]);
    let (code, local) = repo.json(&["diff", "web1", "--from", &old, "--to", &new]);
    assert_eq!(code, 0, "{local}");
    let from = &local["machines"][0]["from"];
    assert_ne!(from["out"], local["machines"][0]["to"]["out"]);
    let drv = from["drv"].as_str().unwrap();
    assert!(!Path::new(drv).exists());
    let mut reply = nixos(from["out"].as_str().unwrap(), "", A, "");
    reply.push(("current-revision", format!("{old}\n")));
    reply.push(("current-deriver", format!("{drv}\n")));
    reply.push(("current-model", "{}\n".into()));
    repo.reply("root@web1.test", &sections(&reply));

    let (code, result) = repo.json(&["diff", "web1", "--to", &new]);
    assert_eq!(code, 0, "{result}");
    assert_eq!(result["machines"][0]["change"], "same");
    assert_eq!(result["machines"][0]["from"]["drv"], drv);
}

#[test]
fn diff_uses_the_running_model_when_resolving_the_revision() {
    let repo = Repo::new("running-model");
    let old = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let current = repo.out(&old);
    repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("new.service", "2")])]),
    )]);
    let mut reply = nixos(&current, "", A, "");
    reply.push(("current-revision", format!("{old}\n")));
    reply.push(("current-model", "{\"units\":{\"old.service\":{}}}\n".into()));
    repo.reply("root@web1.test", &sections(&reply));

    let output = repo.flops(&["--json", "-v", "diff", "web1"]);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1), "{result}");
    let machine = &result["machines"][0];
    assert_eq!(machine["from"]["out"], current);
    assert_eq!(machine["from"]["rev"], old);
    assert_eq!(machine["from"]["generation"], 2);
    assert!(machine["from"]["drv"].as_str().unwrap().ends_with(".drv"));
    assert_eq!(machine["reasons"]["value"], json!(["link-line"]));
    let units = &machine["model"]["value"]["units"];
    assert_eq!(units["removed"], json!(["old.service"]));
    assert_eq!(units["added"], json!(["new.service"]));
    assert!(
        !runs(&output.stderr, "eval")
            .iter()
            .any(|line| line.contains(&old) && line.contains(".config.flops.model"))
    );
    assert_eq!(observations(&repo), 1);
}

#[test]
fn diff_evaluates_the_revision_when_the_model_file_is_absent() {
    let repo = Repo::new("legacy-model");
    let old = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("old.service", "1")])]),
    )]);
    let current = repo.out(&old);
    repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let mut reply = nixos(&current, "", A, "");
    reply.push(("current-revision", format!("{old}\n")));
    repo.reply("root@web1.test", &sections(&reply));

    let output = repo.flops(&["--json", "-v", "diff", "web1"]);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(1), "{result}");
    assert_eq!(
        result["machines"][0]["model"]["value"]["units"]["removed"],
        json!(["old.service"])
    );
    assert!(
        runs(&output.stderr, "eval")
            .iter()
            .any(|line| line.contains(&old) && line.contains(".config.flops.model"))
    );
}

#[test]
fn diff_from_a_machine_resolves_its_source() {
    let repo = Repo::new("resolve");
    let text = flake(&[machine("web1", "web1", &[("a.service", "1")])]);
    let rev = repo.commit(&[("flake.nix", &text)]);
    let changed = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("a.service", "2")])]),
    )]);
    let (_, value) = repo.json(&["diff", "web1", "--from", &rev, "--to", &rev]);
    let out = value["machines"][0]["to"]["out"]
        .as_str()
        .unwrap()
        .to_string();
    let source = repo.source('1', &text);
    repo.reply("root@web1.test", &sections(&nixos(&out, &source, A, "")));

    let (code, value) = repo.json(&["diff", "web1", "--to", &rev]);
    assert_eq!(code, 0, "{value}");
    let from = &value["machines"][0]["from"];
    assert_eq!(from["ref"], "live");
    assert_eq!(from["out"], json!(out));
    assert_eq!(from["generation"], json!(2));
    assert_eq!(from["evidence"], json!("observed"));
    assert!(from["drv"].as_str().unwrap().ends_with(".drv"), "{value}");
    assert_eq!(value["machines"][0]["change"], "same");

    let (code, value) = repo.json(&["diff", "web1", "--to", "gen:2"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["to"]["generation"], json!(2));

    let (code, value) = repo.json(&["diff", "web1", "--to", "gen:9"]);
    assert_eq!((code, &value["error"]["code"]), (2, &json!("usage")));

    let (code, value) = repo.json(&["diff", "web1", "--from", "gen:2", "--to", "gen:2"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["from"]["generation"], 2);
    let (code, value) = repo.json(&["diff", "web1", "--from", "gen:2"]);
    assert_eq!(code, 1, "{value}");
    assert_eq!(value["machines"][0]["to"]["rev"], changed);

    let output = repo.flops(&["diff", "web1", "--to", &rev]);
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        cells(lines[1]),
        ["~ machine", "= kind", "= change", "= item"]
    );
    assert_eq!(lines.len(), 5, "{text}");
    assert!(
        lines[3].contains("same") && lines[3].contains("web1"),
        "{text}"
    );

    let (code, value) = repo.json(&["diff", "web1", "--to", &changed]);
    assert_eq!(code, 1, "{value}");
    assert_eq!(value["machines"][0]["change"], "changed");

    let ssh = repo.recorded("ssh");
    assert!(
        ssh.lines().all(|line| [
            format!("-o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- root@web1.test {RESOLVE}"),
            format!("-o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- root@web1.test exec '{SYSTEM_WORKER}' observe"),
        ]
        .contains(&line.to_string())),
        "{ssh}"
    );
    assert_eq!(repo.recorded("nix"), "");
}

#[test]
fn a_source_that_evaluates_to_another_path_is_unresolved() {
    let repo = Repo::new("unresolved");
    let text = flake(&[machine("web1", "web1", &[])]);
    let rev = repo.commit(&[("flake.nix", &text)]);
    let source = repo.source('1', &text);

    for link in [source.as_str(), "", "/etc", "--option"] {
        repo.reply("root@web1.test", &sections(&nixos(B, link, A, "")));
        let (code, value) = repo.json(&["diff", "web1", "--to", &rev]);
        assert_eq!(code, 2, "{link}: {value}");
        assert_eq!(value["error"]["code"], json!("unresolved"), "{link}");

        let (code, value) = repo.json(&["status", "--all"]);
        assert_eq!(code, 0, "{value}");
        assert_eq!(value["machines"][0]["current"]["value"]["out"], B);
    }
    assert_eq!(repo.recorded("nix"), "");
}

#[test]
fn a_remote_source_missing_here_is_copied_with_batch_ssh_options() {
    let repo = Repo::new("copy");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let missing = repo.store.join(format!("{}-source", "2".repeat(32)));
    let missing = missing.to_str().unwrap();
    repo.reply("root@web1.test", &sections(&nixos(B, missing, A, "")));
    let (code, value) = repo.json(&["diff", "web1", "--to", &rev]);
    assert_eq!((code, &value["error"]["code"]), (2, &json!("tool-failed")));
    assert_eq!(
        repo.recorded("nix"),
        format!(
            "-o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 | --extra-experimental-features nix-command copy --from ssh-ng://root@web1.test -- {missing}\n"
        )
    );
}

#[test]
fn darwin_reports_failed_jobs_and_bound_sockets() {
    let repo = Repo::new("darwin");
    repo.commit(&[("flake.nix", &flake(&[host("laptop", "darwin")]))]);
    repo.reply(
        "root@laptop.test",
        &[
            ("current", &format!("{A}\n")),
            ("current-source", ""),
            ("profile", "system-7-link\n"),
            ("generations", &format!("7 {A} \n")),
            ("failed", "PID Status Label\n- 0 org.nixos.healthy\n- -9 org.nixos.worker\n- 1 com.example.job\n"),
            ("listeners", "\
COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME
launchd 1 root 20u IPv6 0x0 0t0 TCP *:22 (LISTEN)
worker 2 user 3u IPv4 0x0 0t0 UDP 127.0.0.1:42
worker 2 user 4u IPv4 0x0 0t0 UDP *:*
worker 2 user 5u IPv4 0x0 0t0 UDP 127.0.0.1:43->127.0.0.1:44
"),
        ],
    );
    let (code, value) = repo.json(&["show", "laptop"]);
    assert_eq!(code, 0, "{value}");
    let result = &value;
    assert_eq!(
        repo.json(&["generations", "laptop"]).1["generations"]["value"][0]["booted"],
        Value::Null
    );
    assert_eq!(result["booted"]["reason"], json!("unsupported-platform"));
    assert_eq!(result["failedUnits"]["value"], json!(["org.nixos.worker"]));
    assert_eq!(
        result["listeners"]["value"],
        json!([
            {"protocol": "tcp", "address": "*", "port": 22, "owners": {"evidence": "observed", "value": [{"name":"launchd", "pid":1}]}},
            {"protocol": "udp", "address": "127.0.0.1", "port": 42, "owners": {"evidence": "observed", "value": [{"name":"worker", "pid":2}]}}
        ])
    );
    let text = String::from_utf8(repo.flops(&["show", "laptop"]).stdout).unwrap();
    assert!(!text.contains("booted"));
    assert!(!text.contains("unsupported-platform"));
    assert!(
        text.lines()
            .any(|line| cells(line) == ["ports", "1 open, 1 local"]),
        "{text}"
    );
    let (code, status) = repo.json(&["status", "laptop"]);
    assert_eq!(code, 0);
    assert_eq!(status["machines"][0]["state"], "problem");
    assert_eq!(status["machines"][0]["failedUnits"], result["failedUnits"]);
}

fn nixos_over_ssh(name: &str) -> Repo {
    let repo = Repo::new(name);
    repo.commit(&[("flake.nix", &flake(&[host("here", "nixos")]))]);
    repo
}

#[test]
fn show_reports_a_failed_socket_query_as_an_error() {
    let repo = nixos_over_ssh("show-socket-error");
    repo.worker_reply(
        "root@here.test",
        &Event::Refused {
            error: Failure::Command {
                action: "ss".into(),
                detail: "permission denied".into(),
            },
        },
    );
    let output = repo.flops(&["show", "here"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("permission denied"));
    let (code, value) = repo.json(&["show", "here"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["code"], "tool-failed");
}

#[test]
fn a_failing_systemctl_is_an_error_not_an_empty_list() {
    let repo = nixos_over_ssh("systemctl");
    repo.worker_reply(
        "root@here.test",
        &Event::Refused {
            error: Failure::Command {
                action: "systemctl".into(),
                detail: "exit status 1".into(),
            },
        },
    );
    let (code, value) = repo.json(&["status", "--all"]);
    assert_eq!(code, 2, "{value}");
    let machine = &value["machines"][0];
    assert_eq!(machine["error"]["code"], json!("tool-failed"));
    assert_eq!(machine["failedUnits"]["value"], json!(null));
}

#[test]
fn a_store_path_resolves_through_its_flake_link_as_computed() {
    let repo = Repo::new("store-path");
    let text = flake(&[machine("web1", "web1", &[])]);
    let rev = repo.commit(&[("flake.nix", &text)]);
    let (_, value) = repo.json(&["diff", "web1", "--from", &rev, "--to", &rev]);
    let out = value["machines"][0]["to"]["out"]
        .as_str()
        .unwrap()
        .to_string();
    let source = repo.source('1', &text);
    std::fs::create_dir_all(Path::new(&out).join("flops")).unwrap();
    std::os::unix::fs::symlink(&source, Path::new(&out).join("flops/source")).unwrap();

    let (code, value) = repo.json(&["diff", "web1", "--from", &out, "--to", &rev]);
    assert_eq!(code, 0, "{value}");
    let from = &value["machines"][0]["from"];
    assert_eq!(from["ref"], json!(out));
    assert_eq!(from["evidence"], json!("computed"));
    assert_eq!(repo.recorded("ssh"), "");

    let output = repo.flops(&["diff", "web1", "--from", &out, "--to", &rev]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.lines().nth(3).unwrap().contains("same"), "{text}");
}

#[test]
fn a_source_without_an_inventory_uses_the_attribute_path_at_head() {
    let repo = Repo::new("no-inventory");
    let text = flake(&[machine("web1", "web1", &[])]);
    let old = text.replace("flops.data =", "notFlops.data =");
    let rev = repo.commit(&[("flake.nix", &old)]);
    repo.commit(&[("flake.nix", &text)]);
    let installable = format!(
        "git+file://{}?rev={rev}#nixosConfigurations.web1.config.system.build.toplevel.outPath",
        repo.dir.display()
    );
    let output = Command::new("iets")
        .args(["eval", "--raw", &installable])
        .env("NIX_STORE_DIR", &repo.store)
        .env("XDG_CACHE_HOME", &repo.cache)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(out.starts_with(repo.store.to_str().unwrap()), "{output:?}");
    let source = repo.source('3', &old);
    repo.reply("root@web1.test", &sections(&nixos(&out, &source, A, "")));

    let (code, value) = repo.json(&["diff", "web1", "--to", "HEAD"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["from"]["out"], json!(out));

    std::fs::create_dir_all(Path::new(&out).join("flops")).unwrap();
    std::os::unix::fs::symlink(&source, Path::new(&out).join("flops/source")).unwrap();
    let (code, value) = repo.json(&["diff", "web1", "--from", &out, "--to", "HEAD"]);
    assert_eq!(code, 0, "{value}");
}

const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn planned(current: &str, out: &str, dry_activate: &str) -> Vec<(&'static str, String)> {
    vec![
        ("current", format!("{current}\n")),
        ("profile", format!("{current}\n")),
        ("realise", format!("{out}\n")),
        ("dry-activate-status", "0\n".into()),
        ("dry-activate", dry_activate.into()),
    ]
}

impl Repo {
    fn reply_plan(&self, host: &str, sections: &[(&'static str, String)]) {
        let get = |name| {
            sections
                .iter()
                .find(|(key, _)| *key == name)
                .unwrap()
                .1
                .trim()
        };
        let probe = Event::PlanCurrent {
            current: get("current").into(),
        };
        let outcome = if get("dry-activate-status") == "0" {
            Event::Planned {
                current: get("current").into(),
                profile: Some(get("profile").into()),
                prediction: plan::predict(get("dry-activate")),
            }
        } else {
            Event::Refused {
                error: Failure::Command {
                    action: "dry-activate".into(),
                    detail: get("dry-activate").into(),
                },
            }
        };
        std::fs::write(
            self.root.join("replies").join(format!("{host}.plan")),
            format!(
                "{}\n{}\n",
                serde_json::to_string(&probe).unwrap(),
                serde_json::to_string(&outcome).unwrap()
            ),
        )
        .unwrap();
    }

    fn out(&self, rev: &str) -> String {
        let (_, value) = self.json(&["diff", "web1", "--from", rev, "--to", rev]);
        value["machines"][0]["to"]["out"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

#[test]
fn plan_binds_the_machine_and_predicts_with_a_dry_activation() {
    let repo = Repo::new("plan");
    repo.stub("uname", "#!/bin/sh\necho web1\n");
    let text = flake(&[machine("web1", "web1", &[("a.service", "1")])]);
    let rev = repo.commit(&[("flake.nix", &text)]);
    let next = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("a.service", "2")])]),
    )]);
    let (current, out) = (repo.out(&rev), repo.out(&next));
    let source = repo.source('1', &text);
    repo.reply(
        "root@web1.test",
        &sections(&nixos(&current, &source, A, "")),
    );
    repo.reply_plan(
        "root@web1.test",
        &planned(
            &current,
            &out,
            "would activate the configuration...\nwould restart the following units: a.service\n",
        ),
    );

    let (code, value) = repo.json(&["plan", "--to", &next]);
    assert_eq!(code, 0, "{value}");
    let plan = &value;
    assert_eq!(keys(plan), ["machines", "to"]);
    assert_eq!(plan["to"], json!({ "ref": next, "rev": next }));
    let machine = &plan["machines"]["web1"];
    assert_eq!(keys(machine), ["bound", "predict", "preparation"]);
    assert_eq!(
        machine["bound"],
        json!({ "hostKey": KEY, "current": current, "profile": current, "target": out })
    );
    assert_eq!(
        machine["predict"],
        json!({
            "value": {
                "stop": [],
                "restart": ["a.service"],
                "reload": [],
                "start": [],
                "other": ["would activate the configuration..."]
            },
            "evidence": "observed"
        })
    );
    let request: Value =
        serde_json::from_str(&std::fs::read_to_string(repo.root.join("plan.request")).unwrap())
            .unwrap();
    assert_eq!(
        request,
        json!({"type": "plan", "target": out, "current": current})
    );
    let ssh = repo.recorded("ssh");
    assert_eq!(
        ssh.lines().collect::<Vec<_>>(),
        [
            format!(
                "-o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- root@web1.test {RESOLVE}"
            ),
            format!(
                "-o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- root@web1.test exec '{SYSTEM_WORKER}' observe"
            ),
            format!(
                "-v -o ControlPath=none -o BatchMode=yes -o ConnectTimeout=3 -o ServerAliveInterval=10 -o ServerAliveCountMax=3 -- root@web1.test exec '{SYSTEM_WORKER}' plan"
            ),
        ],
        "{ssh}"
    );
    assert!(!value.to_string().contains("debug1"), "{value}");

    let output = repo.flops(&["plan", "web1", "--to", &next]);
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(cells(lines[1]), ["machine", "would", "unit", "preparation"]);
    assert!(lines[3].contains("already on target"), "{text}");
    assert_eq!(lines.len(), 6, "{text}");
    assert!(lines[0].starts_with('╭') && lines[5].ends_with('╯'));
    let cells: Vec<_> = lines[4]
        .trim_matches('│')
        .split('│')
        .map(str::trim)
        .collect();
    assert_eq!(cells, ["web1", "restart", "a.service", ""]);
}

#[test]
fn plan_reads_the_current_model_before_dry_activation() {
    let repo = Repo::new("plan-model");
    let old = repo.commit(&[("flake.nix", &flake(&[broken("web1")]))]);
    repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out("HEAD");
    repo.reply_plan("root@web1.test", &planned(B, &out, ""));
    let mut reply = nixos(B, "", A, "");
    reply.push(("current-revision", format!("{old}\n")));
    reply.push(("current-model", "{\n".into()));
    repo.reply("root@web1.test", &sections(&reply));
    let (code, result) = repo.json(&["plan", "web1"]);
    assert_eq!(code, 2, "{result}");
    assert_eq!(result["error"]["code"], "tool-failed");
    assert!(!repo.root.join("plan.request").exists());

    reply.pop();
    reply.push(("current-model", "{}\n".into()));
    repo.reply("root@web1.test", &sections(&reply));
    let output = repo.flops(&["--json", "-v", "plan", "web1"]);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{result}");
    assert_eq!(result["machines"]["web1"]["bound"]["current"], B);
    let trace = String::from_utf8_lossy(&output.stderr);
    assert!(!trace.contains(&old), "{trace}");
}

#[test]
fn plan_without_a_source_link_still_predicts() {
    let repo = Repo::new("plan-unresolved");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out(&rev);
    repo.reply("root@web1.test", &sections(&nixos(B, "", A, "")));
    repo.reply_plan("root@web1.test", &planned(B, &out, ""));

    let (code, value) = repo.json(&["plan", "web1", "--to", &rev]);
    assert_eq!(code, 0, "{value}");
    let plan = &value;
    assert_eq!(
        keys(&plan["machines"]["web1"]),
        ["bound", "predict", "preparation"]
    );
    assert_eq!(plan["machines"]["web1"]["bound"]["current"], B);
}

#[test]
fn plan_refuses_a_darwin_machine_with_exit_2() {
    let repo = Repo::new("plan-darwin");
    let rev = repo.commit(&[("flake.nix", &flake(&[host("laptop", "darwin")]))]);
    let (code, value) = repo.json(&["plan", "laptop", "--to", &rev]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["code"], json!("unsupported-platform"));
    assert_eq!(repo.recorded("ssh"), "");
    assert_eq!(repo.recorded("nix"), "");
}

#[test]
fn plan_keeps_an_existing_target_path_in_place() {
    let repo = Repo::new("plan-present");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out(&rev);
    std::fs::create_dir_all(&out).unwrap();
    repo.reply("root@web1.test", &sections(&nixos(B, "", A, "")));
    repo.reply_plan("root@web1.test", &planned(B, &out, ""));

    let (code, value) = repo.json(&["plan", "web1", "--to", &rev]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(
        value["machines"]["web1"]["preparation"],
        json!({"source": "present"})
    );
    assert!(repo.recorded("nix").is_empty());
}

#[test]
fn a_failed_dry_activation_is_an_error() {
    let repo = Repo::new("plan-failed");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out(&rev);
    repo.reply("root@web1.test", &sections(&nixos(B, "", A, "")));
    let mut reply = planned(B, &out, "Could not acquire lock\n");
    reply[3].1 = "1\n".into();
    repo.reply_plan("root@web1.test", &reply);
    let (code, value) = repo.json(&["plan", "web1", "--to", &rev]);
    assert_eq!((code, &value["error"]["code"]), (2, &json!("tool-failed")));
    let message = value["error"]["message"].as_str().unwrap();
    assert!(message.contains("Could not acquire lock"), "{message}");
}

#[test]
fn a_current_system_that_changes_while_planning_refuses_the_plan() {
    let repo = Repo::new("plan-moved");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out(&rev);
    std::fs::create_dir_all(&out).unwrap();
    repo.reply("root@web1.test", &sections(&nixos(B, "", A, "")));
    repo.reply_plan("root@web1.test", &planned(A, &out, ""));
    let (code, value) = repo.json(&["plan", "web1", "--to", &rev]);
    assert_eq!(
        (code, &value["error"]["code"]),
        (3, &json!("binding-changed")),
        "{value}"
    );
    assert!(repo.recorded("nix").is_empty());
    assert!(!repo.root.join("plan.request").exists());
}

#[test]
fn an_observed_system_resolves_through_its_revision_without_a_source_link() {
    let repo = Repo::new("by-revision");
    let text = flake(&[machine("web1", "web1", &[])]);
    let rev = repo.commit(&[("flake.nix", &text)]);
    let (_, value) = repo.json(&["diff", "web1", "--from", &rev, "--to", &rev]);
    let out = value["machines"][0]["to"]["out"]
        .as_str()
        .unwrap()
        .to_string();
    let mut web1 = nixos(&out, "", A, "");
    web1.push(("current-revision", format!("{rev}\n")));
    repo.reply("root@web1.test", &sections(&web1));

    let (code, value) = repo.json(&["diff", "web1", "--to", "HEAD"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["from"]["out"], json!(out));
    assert_eq!(value["machines"][0]["from"]["rev"], json!(rev));
    assert_eq!(repo.recorded("nix"), "");
}

#[test]
fn an_observed_system_without_a_usable_revision_or_link_is_unresolved() {
    let repo = Repo::new("unresolved-revision");
    let text = flake(&[machine("web1", "web1", &[])]);
    let rev = repo.commit(&[("flake.nix", &text)]);
    let absent = "0123456789abcdef0123456789abcdef01234567".to_string();
    for (revision, why) in [
        (format!("{rev}-dirty"), "dirty tree"),
        (absent.clone(), "not in the checkout"),
        (String::new(), "no revision"),
    ] {
        let mut web1 = nixos(B, "", A, "");
        web1.push(("current-revision", format!("{revision}\n")));
        web1.push(("current-model", "{}\n".into()));
        repo.reply("root@web1.test", &sections(&web1));
        let (code, value) = repo.json(&["diff", "web1", "--to", "HEAD"]);
        assert_ne!(code, 0, "{value}");
        assert_eq!(value["error"]["code"], json!("unresolved"), "{value}");
        let message = value["error"]["message"].as_str().unwrap();
        assert!(message.contains(why), "{why}: {message}");
    }
}

#[test]
fn diff_all_returns_every_comparison_or_one_error() {
    let repo = Repo::new("all-diff");
    let rev = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("one", "one", &[]), machine("two", "two", &[])]),
    )]);
    let (code, result) = repo.json(&["diff", "--all", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 0, "{result}");
    let names: Vec<_> = result["machines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["one", "two"]);

    let out = result["machines"][0]["to"]["out"].as_str().unwrap();
    let mut one = nixos(out, "", out, "");
    one.push(("current-revision", format!("{rev}\n")));
    repo.reply("root@one.test", &sections(&one));
    let two = result["machines"][1]["to"]["out"].as_str().unwrap();
    repo.reply("root@two.test", &sections(&nixos(two, "", two, "")));
    let (code, error) = repo.json(&["diff", "--all", "--to", &rev]);
    assert_eq!(code, 2, "{error}");
    assert_eq!(keys(&error), ["error"]);
    assert_eq!(error["error"]["code"], "unresolved");
    assert!(repo.recorded("ssh").contains("root@two.test"));
}

#[test]
fn machines_lists_the_inventory_without_contacting_hosts() {
    let repo = Repo::new("machines");
    repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos").replace(
            "attrPath =",
            r#"system = "x86_64-linux"; tags = [ "server" ]; attrPath ="#,
        )]),
    )]);
    let (code, value) = repo.json(&["machines"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(
        value,
        json!({"machines": [{"name":"web1", "class":"nixos", "system":"x86_64-linux", "tags":["server"], "targetHost":"root@web1.test", "buildHost":"root@web1.test"}]})
    );
    let text = String::from_utf8(repo.flops(&["machines"]).stdout).unwrap();
    assert!(
        text.starts_with('╭') && text.trim_end().ends_with('╯'),
        "{text}"
    );
    assert_eq!(
        cells(text.lines().nth(1).unwrap()),
        ["name", "class", "system", "tags", "targetHost", "buildHost"]
    );
    assert_eq!(text.lines().count(), 5);
    assert!(text.lines().nth(3).unwrap().contains("root@web1.test"));
    assert!(repo.recorded("ssh").is_empty());
}

#[test]
fn a_missing_or_null_target_host_stops_the_whole_command_before_ssh() {
    let repo = Repo::new("missing-target");
    repo.record_local_shell();
    for field in ["", "targetHost = null;"] {
        let text = flake(&[
            host("alpha", "nixos"),
            host("beta", "nixos").replace(r#"targetHost = "root@beta.test";"#, field),
        ]);
        repo.commit(&[("flake.nix", &text)]);
        for args in [
            &["status", "--all"][..],
            &["show", "beta"],
            &["generations", "beta"],
            &["diff", "--all"],
            &["plan", "--all"],
            &["machines"],
        ] {
            let (code, value) = repo.json(args);
            assert_eq!(repo.recorded("ssh"), "", "{args:?}");
            assert_eq!(repo.recorded("sh"), "", "{args:?}");
            assert_eq!(repo.recorded("nix"), "", "{args:?}");
            assert_eq!(code, 2, "{args:?}: {value}");
            assert!(
                value["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("targetHost"),
                "{value}"
            );
        }
    }
}

#[test]
fn an_ssh_failure_on_the_current_host_never_falls_back_to_local_execution() {
    let repo = Repo::new("self-ssh");
    repo.record_local_shell();
    repo.stub("uname", "#!/bin/sh\necho web1\n");
    let here = host("web1", "nixos").replace("root@web1.test", "root@web1");
    repo.commit(&[("flake.nix", &flake(&[here]))]);
    for args in [
        &["status"][..],
        &["show"],
        &["generations"],
        &["diff"],
        &["plan"],
    ] {
        let (code, value) = repo.json(args);
        assert_eq!(code, 75, "{args:?}: {value}");
    }
    assert_eq!(repo.recorded("sh"), "");
    let calls = repo.recorded("ssh");
    assert_eq!(observations(&repo), 5, "{calls}");
    assert!(
        calls.lines().all(|line| line.contains(" -- root@web1 ")),
        "{calls}"
    );
}

#[test]
fn omitted_host_selects_only_the_matching_machine() {
    let repo = Repo::new("local");
    repo.stub("uname", "#!/bin/sh\necho web1\n");
    repo.commit(&[(
        "flake.nix",
        &flake(&[host("web1", "nixos"), host("web2", "nixos")]),
    )]);
    repo.reply("root@web1.test", &sections(&nixos(A, S, A, "")));
    let (code, value) = repo.json(&["status"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"].as_array().unwrap().len(), 1);
    assert_eq!(value["machines"][0]["name"], "web1");
    repo.stub("uname", "#!/bin/sh\necho outside\n");
    let (code, error) = repo.json(&["status"]);
    assert_eq!(code, 2);
    assert_eq!(error["error"]["code"], "usage");
    for word in ["outside", "HOST", "--all"] {
        assert!(error["error"]["message"].as_str().unwrap().contains(word));
    }
}

#[test]
fn help_prints_usage_and_version_prints_one_line() {
    let repo = Repo::new("help-version-text");
    let help = String::from_utf8(repo.flops(&["help"]).stdout).unwrap();
    assert!(help.starts_with("usage: flops "), "{help}");
    assert!(help.contains("\ncommands:\n"), "{help}");
    assert!(help.contains("\noptions:\n"), "{help}");
    assert!(!help.contains('│'), "{help}");
    let version = repo.flops(&["version"]);
    assert_eq!(
        version.stdout,
        concat!("flops ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
}

#[test]
fn one_preview_covers_each_selected_machine() {
    let repo = Repo::new("plan-inventory");
    let rev = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("one", "one", &[]), machine("two", "two", &[])]),
    )]);
    for (name, current, unit) in [("one", A, "a.service"), ("two", B, "b.service")] {
        let host = format!("root@{name}.test");
        repo.reply(&host, &sections(&nixos(current, "", current, "")));
        repo.reply_plan(
            &host,
            &planned(
                current,
                "",
                &format!("would start the following units: {unit}\n"),
            ),
        );
    }
    let (code, plan) = repo.json(&["plan", "--all", "--to", &rev]);
    assert_eq!(code, 0, "{plan}");
    assert_eq!(keys(&plan["machines"]), ["one", "two"]);
    assert_eq!(
        plan["machines"]["one"]["predict"]["value"]["start"],
        json!(["a.service"])
    );
    assert_eq!(
        plan["machines"]["two"]["predict"]["value"]["start"],
        json!(["b.service"])
    );
    assert_ne!(
        plan["machines"]["one"]["bound"]["target"],
        plan["machines"]["two"]["bound"]["target"]
    );
    repo.reply_plan("root@two.test", &planned(A, "", ""));
    let (code, error) = repo.json(&["plan", "two", "one", "--to", &rev]);
    assert_eq!(code, 3, "{error}");
}

#[test]
fn plan_resolves_the_target_generation_before_running_its_code() {
    let repo = Repo::new("plan-generation");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    let path = repo.store.join("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-system");
    let out = path.to_str().unwrap();
    repo.reply("root@web1.test", &sections(&nixos(out, "", out, "")));
    repo.reply_plan("root@web1.test", &planned(out, out, ""));
    let (code, error) = repo.json(&["plan", "web1", "--to", "gen:2"]);
    assert_eq!(code, 2, "{error}");
    assert_eq!(error["error"]["code"], "unresolved");
    assert!(!repo.root.join("plan.request").exists());
}

#[test]
fn only_committed_changes_reach_the_inventory_and_trial() {
    let repo = Repo::new("head");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    repo.write("flake.nix", &failing_inventory());
    repo.git(&["add", "flake.nix"]);
    repo.write("flake.nix", "invalid!");
    assert_eq!(repo.json(&["machines"]).0, 0);
    let (code, plan) = repo.json(&["plan", "web1"]);
    assert_eq!(code, 0, "{plan}");
    assert_eq!(plan["to"], json!({"ref": "HEAD", "rev": rev}));
    for command in [&["apply", "web1"][..], &["apply", "web1", "--test"]] {
        let (code, result) = repo.json(command);
        assert_eq!(code, 0, "{result}");
        assert_eq!(result["machines"][0]["result"], "confirmed");
    }
}

#[test]
fn a_plain_directory_cannot_supply_an_inventory() {
    let repo = Repo::new("plain");
    let dir = repo.root.join("plain");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("flake.nix"), flake(&[host("web1", "nixos")])).unwrap();
    let (code, result) = repo.json(&["--flake", dir.to_str().unwrap(), "machines"]);
    assert_eq!(code, 2, "{result}");
    assert_eq!(result["error"]["code"], "usage");
}

#[test]
fn former_aliases_do_not_select_systems_or_the_working_tree() {
    let repo = Repo::new("former-aliases");
    repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    for name in ["wt", "current", "booted"] {
        for args in [
            &["diff", "web1", "--from", name, "--to", "HEAD"][..],
            &["diff", "web1", "--to", name],
            &["plan", "web1", "--to", name],
            &["apply", "web1", "--test", "--to", name],
        ] {
            let (code, value) = repo.json(args);
            assert_eq!(code, 2, "{args:?} {value}");
            assert_eq!(value["error"]["code"], "usage");
        }
    }
    assert!(repo.recorded("ssh").is_empty());
}

#[test]
fn pull_requests_resolve_to_the_fetched_commit_before_ssh() {
    let repo = Repo::new("pull");
    let origin = Repo::new("pull-origin");
    let head = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &head]);
    let pr = origin.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("new.service", "1")])]),
    )]);
    origin.git(&["update-ref", "refs/pull/12/head", &pr]);
    repo.git(&["remote", "add", "origin", origin.dir.to_str().unwrap()]);
    let (code, value) = repo.json(&["diff", "web1", "--from", "#12"]);
    assert_eq!(code, 1, "{value}");
    let machine = &value["machines"][0];
    assert_eq!(machine["from"]["ref"], "#12");
    assert_eq!(machine["from"]["rev"], pr);
    assert_eq!(machine["to"]["rev"], head);
    let (code, value) = repo.json(&["apply", "web1", "--to", "#12"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["code"], "usage");
    assert_eq!(repo.json(&["plan", "web1", "--to", "#13"]).0, 2);
    assert!(repo.recorded("ssh").is_empty());

    trial(&repo, &pr);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    let (code, plan) = repo.json(&["plan", "web1", "--to", "#12"]);
    assert_eq!(code, 0, "{plan}");
    assert_eq!(plan["to"], json!({"ref": "#12", "rev": pr}));
    let (code, result) = repo.json(&["apply", "web1", "--test", "--to", "#12"]);
    assert_eq!(code, 0, "{result}");
    assert_eq!(result["machines"][0]["result"], "confirmed");
    repo.git(&["update-ref", "refs/remotes/origin/main", &pr]);
    let (code, result) = repo.json(&["apply", "web1", "--to", "#12"]);
    assert_eq!(code, 0, "{result}");
    assert_eq!(result["machines"][0]["result"], "confirmed");

    let next = origin.commit(&[("README.md", "updated")]);
    repo.stub(
        "advance-pr",
        "#!/bin/sh\ngit upload-pack \"$1\" && git -C \"$1\" update-ref refs/pull/12/head HEAD\n",
    );
    repo.git(&["config", "remote.origin.uploadpack", "advance-pr"]);
    let (code, value) = repo.json(&["diff", "web1", "--from", "#12", "--to", "#12"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["from"]["rev"], pr);
    assert_eq!(value["machines"][0]["to"]["rev"], pr);

    let (code, value) = repo.json(&["diff", "web1", "--from", "HEAD", "--to", "#12"]);
    assert_eq!(code, 1, "{value}");
    assert_eq!(value["machines"][0]["to"]["rev"], next);
}

#[test]
fn apply_names_a_missing_origin_main_before_ssh() {
    let repo = Repo::new("apply-no-origin");
    repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let (code, value) = repo.json(&["apply", "web1"]);
    assert_eq!(code, 2, "{value}");
    let message = value["error"]["message"].as_str().unwrap();
    assert!(message.contains("origin/main"), "{message}");
    assert!(!message.contains("not an ancestor"), "{message}");
    assert!(repo.recorded("ssh").is_empty());
}

#[test]
fn apply_checks_the_resolved_commit_before_ssh() {
    let repo = Repo::new("apply-ref");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    let head = repo.commit(&[("change", "unmerged")]);
    let (code, value) = repo.json(&["apply", "web1"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["code"], "usage");
    assert_eq!(
        value["error"]["message"],
        "HEAD is not an ancestor of origin/main"
    );
    for reference in ["gen:1", &head] {
        let (code, value) = repo.json(&["apply", "web1", "--to", reference]);
        assert_eq!(code, 2, "{value}");
        assert_eq!(value["error"]["code"], "usage");
    }
    assert_eq!(repo.recorded("ssh"), "");
    for args in [
        vec!["apply", "web1", "--to", &rev],
        vec!["apply", "web1", "--test"],
        vec!["apply", "web1", "--to", &head, "--test"],
    ] {
        let (code, value) = repo.json(&args);
        assert_eq!(code, 75, "{value}");
    }
}

#[test]
fn test_mode_accepts_generations_and_store_paths() {
    let repo = Repo::new("apply-test");
    repo.stub("nix", "#!/bin/sh\nexit 0\n");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    trial(&repo, &rev);
    let out = repo.out(&rev);
    let mut state = nixos(&out, "", &out, "");
    state.push(("generations", format!("2 {out} - {rev}\n")));
    repo.reply("root@web1.test", &sections(&state));
    repo.reply_plan("root@web1.test", &planned(&out, &out, ""));
    let meta = Path::new(&out).join("flops");
    std::fs::create_dir_all(&meta).unwrap();
    std::fs::write(meta.join("revision"), &rev).unwrap();
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    for reference in ["gen:2", &out] {
        let (code, value) = repo.json(&["apply", "web1", "--test", "--to", reference]);
        assert_eq!(code, 0, "{reference} {value}");
        let request: Value =
            serde_json::from_slice(&std::fs::read(repo.root.join("request")).unwrap()).unwrap();
        assert_eq!(request["mode"], "test");
        assert_eq!(request["bound"]["target"], out);
        assert_eq!(value["machines"][0]["result"], "confirmed");
    }
}

#[test]
fn apply_checks_both_inventories_before_ssh() {
    let repo = Repo::new("apply-assertions");
    let bad = repo.commit(&[("flake.nix", &failing_inventory())]);
    let good = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &good]);
    assert_inventory_error(repo.json(&["apply", "web1", "--to", &bad]));
    repo.commit(&[("flake.nix", &failing_inventory())]);
    assert_inventory_error(repo.json(&["apply", "web1"]));
    assert_eq!(repo.recorded("ssh"), "");
}

#[test]
fn apply_all_aborts_ready_sessions_when_preparation_fails() {
    let repo = Repo::new("apply-all");
    let rev = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("alpha", "alpha", &[]), machine("web1", "web1", &[])]),
    )]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    repo.reply("root@alpha.test", &sections(&nixos(A, "", A, "")));
    std::fs::write(repo.root.join("case"), "parallel").unwrap();
    let (code, value) = repo.json(&["apply", "--all"]);
    assert_eq!(code, 3, "{value}");
    let rows = value["machines"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "alpha");
    assert_eq!(rows[0]["error"]["code"], "locked");
    assert_eq!(rows[1]["name"], "web1");
    assert_eq!(rows[1]["error"]["code"], "preparation-aborted");
    assert!(!repo.root.join("confirmed").exists());
}

#[test]
fn apply_prepares_again_when_the_output_disappears_before_rooting() {
    let repo = Repo::new("apply-prepare-gc");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "prepare-gc").unwrap();

    let (code, result) = repo.json(&["apply", "web1"]);
    assert_eq!(code, 0, "{result}");
    assert!(repo.root.join("collected").exists());
    assert_eq!(result["machines"][0]["result"], "confirmed");
}

#[test]
fn apply_refuses_a_changed_state_version_before_staging() {
    let repo = Repo::new("apply-state-version");
    let rev = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[])]).replace(
            "inherit units; }",
            r#"inherit units; stateVersion = "26.05"; }"#,
        ),
    )]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    let mut running = nixos(A, "", A, "");
    running.push((
        "current-model",
        r#"{"stateVersion":"25.05"}"#.to_string() + "\n",
    ));
    repo.reply("root@web1.test", &sections(&running));
    for args in [&["apply", "web1"][..], &["apply", "web1", "--test"]] {
        let (code, value) = repo.json(args);
        assert_eq!(code, 2, "{value}");
        assert_eq!(value["machines"][0]["error"]["code"], "usage");
        assert!(!repo.recorded("session").contains("stage"));
    }
    for args in [
        &["apply", "web1", "--allow-state-version-change"][..],
        &["apply", "web1", "--test", "--allow-state-version-change"],
    ] {
        let (code, value) = repo.json(args);
        assert_eq!(code, 0, "{value}");
        assert_eq!(value["machines"][0]["result"], "confirmed");
        assert!(repo.recorded("session").contains("stage"));
    }
}

fn trial(repo: &Repo, rev: &str) -> String {
    let out = repo.out(rev);
    repo.reply("root@web1.test", &sections(&nixos(A, "", A, "")));
    repo.reply_plan("root@web1.test", &planned(A, &out, ""));
    let mut reply = nixos(&out, "", A, "");
    reply.push((
        "current-model",
        r#"{"firewall":{"enable":true,"tcp":[22]}}"#.to_string() + "\n",
    ));
    trial_reply(repo, &reply);
    out
}

fn trial_reply(repo: &Repo, reply: &[(&'static str, String)]) {
    let mut state = observation(&sections(reply)).unwrap();
    let model = state.model.clone().unwrap_or_default();
    for (suffix, model) in [
        ("", model.clone()),
        ("-mismatch", model.replace("[22]", "[443]")),
        (
            "-unknown",
            model.replace(r#""enable":true"#, r#""unmodeled":["custom"]"#),
        ),
    ] {
        state.model = (!model.is_empty()).then_some(model);
        let verdict = verify::check(
            &state,
            &state.current.out,
            &Prediction::default(),
            &Readings::new(),
            &Readings::new(),
        )
        .unwrap();
        repo.worker_reply(&format!("trial{suffix}"), &trial_event(verdict));
    }
}

fn trial_event(verification: flops_protocol::Verification) -> Event {
    if verification.result == Verdict::Match {
        Event::Waiting {
            token: "fresh".into(),
            verification,
        }
    } else {
        Event::End {
            deploy: "test".into(),
            result: ResultKind::RolledBack,
            generation: None,
            reboot_required: None,
            reason: Some(Failure::VerificationFailed),
            errors: Vec::new(),
            verification: Some(verification),
        }
    }
}

fn assert_recovery_advice(message: &str) {
    for detail in [
        "Fix the cause on the target and rerun the command",
        "retries recovery first",
        "remove /var/lib/flops/pending on the target before you repair it by hand",
        "After the repair, you can remove the GC roots under /var/lib/flops/roots",
    ] {
        assert!(message.contains(detail), "missing {detail:?} in {message}");
    }
}

#[test]
fn apply_reports_recovery_before_starting_another_trial() {
    let repo = Repo::new("apply-interrupted");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    for result in ["rolled-back", "failed"] {
        let event = json!({
            "type": "end",
            "deploy": "old",
            "result": result,
            "reason": {"kind": "interrupted"},
            "errors": [{"kind": "command", "action": "activate the system", "detail": "Failed to restart hello.service"}]
        });
        repo.stub(
            "ssh",
            &format!(
                "#!/bin/sh\ncase \"$*\" in *\"readlink -f\"*) echo {SYSTEM_WORKER}; exit 0 ;; esac\necho '{{\"type\":\"hello\",\"protocol\":3}}'\necho '{event}'\n"
            ),
        );
        let (code, value) = repo.json(&["apply", "web1"]);
        assert_eq!(code, 2, "{value}");
        let row = &value["machines"][0];
        assert_eq!(row["result"], "failed");
        assert_eq!(row["error"]["code"], "tool-failed");
        let message = row["error"]["message"].as_str().unwrap();
        assert!(message.contains("interrupted trial"), "{message}");
        assert!(message.contains("hello.service"), "{message}");
        if result == "rolled-back" {
            assert!(
                message.contains("recovered") && message.contains("rerun"),
                "{message}"
            );
        } else {
            assert!(message.contains("failed to recover"), "{message}");
            assert_recovery_advice(message);
        }
    }
}

#[test]
fn apply_explains_how_to_recover_when_the_trial_cannot_roll_back() {
    let repo = Repo::new("apply-recovery-failed");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "recovery-failed").unwrap();
    let (code, value) = repo.json(&["apply", "web1"]);
    let row = &value["machines"][0];
    assert_eq!(code, 1, "{row}");
    assert_eq!(row["result"], "failed");
    assert_eq!(row["error"]["code"], "deployment-failed");
    let message = row["error"]["message"].as_str().unwrap();
    assert!(message.contains("boot failed"), "{message}");
    assert!(message.contains("hello.service"), "{message}");
    assert_recovery_advice(message);
}

#[test]
fn apply_reports_an_unknown_outcome_if_the_result_is_lost_after_confirmation() {
    let repo = Repo::new("apply-lost-result");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "lost-result").unwrap();
    let (code, value) = repo.json(&["apply", "web1"]);
    assert_eq!(
        std::fs::read_to_string(repo.root.join("confirmed")).unwrap(),
        "fresh\n"
    );
    let row = &value["machines"][0];
    assert_eq!(code, 76, "{row}");
    assert_eq!(row["result"], "unknown");
    assert_eq!(row["verification"]["result"], "match");
    assert_eq!(row["error"]["code"], "deployment-unknown");
    assert!(
        row["error"]["message"]
            .as_str()
            .unwrap()
            .contains("flops show web1")
    );
}

#[test]
fn only_a_fresh_connection_to_the_same_trial_can_confirm() {
    let repo = Repo::new("apply-confirm");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    for (case, code) in [
        ("premature", 2),
        ("key", 3),
        ("token", 3),
        ("lost", 75),
        ("mismatch", 1),
        ("unknown", 1),
        ("ok", 0),
        ("lost-ack", 0),
    ] {
        std::fs::write(repo.root.join("case"), case).unwrap();
        let (actual, value) = repo.json(&["apply", "web1"]);
        assert_eq!(actual, code, "{case} {value}");
        assert_eq!(
            repo.root.join("confirmed").exists(),
            matches!(case, "ok" | "lost-ack")
        );
        if matches!(case, "ok" | "lost-ack") {
            assert_eq!(value["machines"][0]["result"], "confirmed");
        }
    }
    assert_eq!(
        repo.recorded("ssh")
            .lines()
            .filter(|l| l.contains("ControlPath=none") && l.ends_with("/run/flops/worker confirm"))
            .count(),
        5
    );
}

#[test]
fn show_judges_open_ports() {
    let repo = Repo::new("show-firewall");
    repo.commit(&[("flake.nix", &flake(&[host("web1", "nixos")]))]);
    let mut state = nixos(B, "", A, "");
    let sockets = state
        .iter_mut()
        .find(|(name, _)| *name == "listeners")
        .unwrap();
    sockets.1.push_str(
        "tcp LISTEN 0 1 [::]:22 [::]:*\nudp UNCONN 0 0 *:22 *:*\ntcp LISTEN 0 1 127.0.0.1:80 *:*\n",
    );
    state.push((
        "current-model",
        r#"{"firewall":{"enable":true,"tcp":[22,80]}}"#.to_string() + "\n",
    ));
    repo.reply("root@web1.test", &sections(&state));
    let show = String::from_utf8(repo.flops(&["show", "web1"]).stdout).unwrap();
    assert!(show.contains("2 open, 1 local, 1 ok, 2 problems"), "{show}");
    let (code, status) = repo.json(&["status", "web1"]);
    assert_eq!(code, 0, "{status}");
    assert_eq!(status["machines"][0]["verification"]["result"], "mismatch");
}

#[test]
fn a_trial_requires_evidence_for_each_restart_and_reload() {
    let repo = Repo::new("trial-units");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    trial(&repo, &rev);
    let changes = "would restart the following units: a.service\nwould reload the following units: b.service\n";
    repo.reply_plan("root@web1.test", &planned(A, &repo.out(&rev), changes));
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    for (invocation, reload, start, result) in [
        ("first", "success", "new", "mismatch"),
        ("second", "failed", "new", "mismatch"),
        ("second", "success", "old", "unknown"),
        ("second", "success", "new", "match"),
    ] {
        let before = serde_json::from_value(
            json!({"a.service": {"invocation": "first"}, "b.service": {"start": "old"}}),
        )
        .unwrap();
        let after = serde_json::from_value(json!({"a.service": {"invocation": invocation}, "b.service": {"reload": reload, "start": start}})).unwrap();
        let mut state = nixos(A, "", A, "");
        state.push((
            "current-model",
            r#"{"firewall":{"enable":true,"tcp":[22]}}"#.into(),
        ));
        let state = observation(&sections(&state)).unwrap();
        let verdict = verify::check(&state, A, &plan::predict(changes), &before, &after).unwrap();
        let event = serde_json::to_string(&trial_event(verdict)).unwrap();
        std::fs::write(repo.root.join("readings"), format!("{event}\n")).unwrap();
        let (code, value) = repo.json(&["apply", "web1", "--test"]);
        assert_eq!(code, i32::from(result != "match"), "{value}");
        assert_eq!(
            value["machines"][0]["verification"]["result"], result,
            "{value}"
        );
        assert_eq!(repo.root.join("confirmed").exists(), result == "match");
    }
}

#[test]
fn a_trial_checks_ranges_and_interface_rules() {
    let repo = Repo::new("interface-ports");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    trial(&repo, &rev);
    let mut state = nixos(&repo.out(&rev), "", A, "");
    let sockets = state
        .iter_mut()
        .find(|(name, _)| *name == "listeners")
        .unwrap();
    sockets
        .1
        .push_str("udp UNCONN 0 0 192.0.2.1:53 *:*\ntcp LISTEN 0 1 192.0.2.2:80 *:*\n");
    state.push((
        "interfaces",
        "net0 192.0.2.1/24\nnet1 192.0.2.2/24\n".into(),
    ));
    state.push(("current-model",r#"{"firewall":{"enable":true,"tcp":[22],"trustedInterfaces":["net1"],"interfaces":{"net0":{"udpRanges":[{"from":53,"to":54}]}}}}"#.to_string() + "\n"));
    state.push(("token", "fresh\n".into()));
    trial_reply(&repo, &state);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    let (code, value) = repo.json(&["apply", "web1", "--test"]);
    assert_eq!(code, 1, "{value}");
    let value = &value["machines"][0]["verification"];
    assert_eq!(value["ports"]["ok"], 3);
    assert_eq!(value["ports"]["missing"], json!(["udp/54"]));
    assert_eq!(value["ports"]["unexpected"], json!([]));
}

#[test]
fn apply_refuses_darwin_before_ssh() {
    let repo = Repo::new("apply-darwin");
    repo.commit(&[("flake.nix", &flake(&[host("laptop", "darwin")]))]);
    let (code, value) = repo.json(&["apply", "laptop", "--test"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(value["error"]["code"], "unsupported-platform");
    assert!(repo.recorded("ssh").is_empty());
}

#[test]
fn rollback_selects_the_previous_existing_generation_under_the_lock() {
    let repo = Repo::new("rollback");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out(&rev);
    let mut reply = nixos(B, "", B, "");
    reply.push(("profile", "system-5-link\n".into()));
    reply.push(("generations", format!("2 {out} - {rev}\n5 {B}\n7 {A}\n")));
    repo.reply("root@web1.test", &sections(&reply));
    repo.reply_plan("root@web1.test", &planned(B, &out, ""));
    let mut trial = nixos(&out, "", B, "");
    trial.push((
        "current-model",
        "{\"firewall\":{\"enable\":false}}\n".into(),
    ));
    trial.push(("token", "fresh\n".into()));
    trial_reply(&repo, &trial);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    let (code, value) = repo.json(&["rollback", "web1", "--confirm-timeout", "13"]);
    assert_eq!(code, 0, "{value}");
    let request: Value =
        serde_json::from_slice(&std::fs::read(repo.root.join("request")).unwrap()).unwrap();
    assert_eq!(request["bound"]["target"], out);
    assert_eq!(request["generation"], 2);
    assert_eq!(request["timeout"], 13);
    assert!(repo.root.join("confirmed").exists());
    reply.push(("profile", "system-2-link\n".into()));
    repo.reply("root@web1.test", &sections(&reply));
    assert_eq!(repo.json(&["rollback", "web1"]).0, 2);
}

#[test]
fn apply_refuses_missing_or_incompatible_worker_hello() {
    let repo = Repo::new("apply-worker-protocol");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    for reply in [r#"{"ready":true}"#, r#"{"type":"hello","protocol":0}"#] {
        repo.stub("ssh", &format!("#!/bin/sh\necho '{reply}'\n"));
        let (code, value) = repo.json(&["apply", "web1"]);
        assert_eq!(code, 2, "{value}");
        let error = &value["machines"][0]["error"];
        assert_eq!(error["code"], "protocol-mismatch", "{value}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("flops that built the running system"),
            "{message}"
        );
        assert!(
            message.contains("nixos-rebuild switch --target-host"),
            "{message}"
        );
        if option_env!("FLOPS_REV").is_none() {
            assert!(message.contains("set FLOPS_WORKER_FLAKE"), "{message}");
        }
    }
}

#[test]
fn status_reports_a_protocol_mismatch_and_reads_other_machines() {
    let repo = Repo::new("observe-protocol");
    repo.commit(&[(
        "flake.nix",
        &flake(&[host("old", "nixos"), host("new", "nixos")]),
    )]);
    for name in ["old", "new"] {
        repo.reply(
            &format!("root@{name}.test"),
            &sections(&nixos(A, "", A, "")),
        );
    }
    std::fs::write(repo.root.join("replies/root@old.test.mismatch"), "").unwrap();
    let (code, report) = repo.json(&["status", "--all"]);
    assert_eq!(code, 2, "{report}");
    assert_eq!(report["machines"][0]["current"]["value"]["out"], A);
    let old = &report["machines"][1];
    assert_eq!(old["error"]["code"], "protocol-mismatch");
    assert!(
        old["error"]["message"]
            .as_str()
            .unwrap()
            .contains("flops that built the running system")
    );
    let text = String::from_utf8(repo.flops(&["status", "--all"]).stdout).unwrap();
    assert_eq!(
        text.lines()
            .filter(|line| line.contains("nixos-rebuild switch --target-host"))
            .count(),
        1,
        "{text}"
    );
}

const FALLBACK: &str = "/nix/store/wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww-flops-worker-0.1.0";
const RESOLVE: &str = r#"sh -c 'worker=$(readlink -f "$1") && test -f "$worker" && test -x "$worker" && printf "%s\n" "$worker"' sh /run/current-system/flops/worker"#;
const SYSTEM_WORKER: &str =
    "/nix/store/ssssssssssssssssssssssssssssssss-flops-worker-0.1.0/bin/flops-worker";

fn observations(repo: &Repo) -> usize {
    repo.recorded("ssh")
        .lines()
        .filter(|line| line.ends_with(" observe"))
        .count()
}

impl Repo {
    fn with_fallback(&self, args: &[&str]) -> (i32, Value, String) {
        std::fs::write(self.root.join("fallback"), format!("{FALLBACK}\n")).unwrap();
        let output = self
            .command(&[&["--json"], args].concat())
            .env("NIX_STORE_DIR", &self.store)
            .env("FLOPS_WORKER_FLAKE", "path:/srv/flops")
            .output()
            .unwrap();
        let value =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {output:?}"));
        (
            output.status.code().unwrap(),
            value,
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn link(&self, protocol: u32) {
        std::fs::create_dir_all(self.root.join("links")).unwrap();
        std::fs::write(
            self.root.join(format!("links/fallback-worker-{protocol}")),
            "",
        )
        .unwrap();
    }

    fn linked(&self, protocol: u32) -> bool {
        self.root
            .join(format!("links/fallback-worker-{protocol}"))
            .exists()
    }

    fn worker_builds(&self) -> Vec<String> {
        self.recorded("ssh")
            .lines()
            .filter(|line| line.contains(" build --print-out-paths "))
            .map(String::from)
            .collect()
    }
}

#[test]
fn a_machine_without_a_worker_is_read_with_the_worker_of_this_revision() {
    let repo = nixos_over_ssh("fallback-missing");
    repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
    std::fs::write(repo.root.join("missing"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["status", "here"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["current"]["value"]["out"], A);
    assert_eq!(
        value["machines"][0]["worker"],
        format!("{FALLBACK}/bin/flops-worker")
    );
    assert!(
        stderr.contains("root@here.test") && stderr.contains("path:/srv/flops#flops-worker"),
        "{stderr}"
    );
    let builds = repo.worker_builds();
    assert_eq!(builds.len(), 1, "{builds:?}");
    assert!(
        builds[0].contains("'path:/srv/flops#flops-worker'"),
        "{}",
        builds[0]
    );
    assert!(repo.linked(PROTOCOL), "{}", builds[0]);
    assert!(
        repo.recorded("ssh")
            .lines()
            .last()
            .unwrap()
            .ends_with(&format!(
                "-- root@here.test exec '{FALLBACK}/bin/flops-worker' observe"
            ))
    );
}

fn system_tree(repo: &Repo) -> (PathBuf, PathBuf) {
    let fs = repo.root.join("fs");
    let system = fs.join(format!("nix/store/{}-nixos-system-here", "r".repeat(32)));
    std::fs::create_dir_all(system.join("flops")).unwrap();
    std::fs::create_dir_all(fs.join("run")).unwrap();
    std::os::unix::fs::symlink(&system, fs.join("run/current-system")).unwrap();
    (fs, system)
}

fn worker_file(path: &Path, mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
}

fn observed_through(repo: &Repo) -> String {
    let ssh = repo.recorded("ssh");
    let last = ssh.lines().last().unwrap();
    last.split_once("-- root@here.test ").unwrap().1.to_owned()
}

#[test]
fn a_worker_file_in_the_system_closure_runs_by_its_store_path() {
    let repo = nixos_over_ssh("worker-file");
    repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
    let (_, system) = system_tree(&repo);
    worker_file(&system.join("flops/worker"), 0o755);
    let (code, value, _) = repo.with_fallback(&["status", "here"]);
    assert_eq!(code, 0, "{value}");
    assert!(repo.worker_builds().is_empty());
    let worker = format!(
        "/nix/store/{}-nixos-system-here/flops/worker",
        "r".repeat(32)
    );
    assert_eq!(observed_through(&repo), format!("exec '{worker}' observe"));
}

#[test]
fn a_relative_worker_link_runs_by_the_store_path_it_resolves_to() {
    let repo = nixos_over_ssh("worker-relative");
    repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
    let (fs, system) = system_tree(&repo);
    let worker = format!("{}-flops-worker-0.1.0/bin/flops-worker", "k".repeat(32));
    worker_file(&fs.join("nix/store").join(&worker), 0o755);
    std::os::unix::fs::symlink(format!("../../{worker}"), system.join("flops/worker")).unwrap();
    let (code, value, _) = repo.with_fallback(&["status", "here"]);
    assert_eq!(code, 0, "{value}");
    assert!(repo.worker_builds().is_empty());
    assert_eq!(
        observed_through(&repo),
        format!("exec '/nix/store/{worker}' observe")
    );
}

#[test]
fn a_resolved_worker_that_is_not_a_store_executable_is_replaced() {
    let hash = "k".repeat(32);
    let cases = [
        ("outside", "opt/flops-worker".to_owned(), 0o755),
        (
            "glob",
            format!("nix/store/{hash}-flops?worker/bin/flops-worker"),
            0o755,
        ),
        (
            "plain",
            format!("nix/store/{hash}-flops-worker-0.1.0/bin/flops-worker"),
            0o644,
        ),
    ];
    for (name, path, mode) in cases {
        let repo = nixos_over_ssh(&format!("worker-{name}"));
        repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
        let (fs, system) = system_tree(&repo);
        worker_file(&fs.join(&path), mode);
        std::os::unix::fs::symlink(fs.join(&path), system.join("flops/worker")).unwrap();
        let (code, value, _) = repo.with_fallback(&["status", "here"]);
        assert_eq!(code, 0, "{name}: {value}");
        assert_eq!(repo.worker_builds().len(), 1, "{name}");
        assert_eq!(
            value["machines"][0]["worker"],
            format!("{FALLBACK}/bin/flops-worker"),
            "{name}"
        );
    }
}

#[test]
fn a_worker_of_another_protocol_is_replaced_by_the_worker_of_this_revision() {
    let repo = nixos_over_ssh("fallback-mismatch");
    repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
    std::fs::write(repo.root.join("replies/root@here.test.mismatch"), "").unwrap();
    let (code, value, _) = repo.with_fallback(&["show", "here"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["current"]["value"], A);
    assert_eq!(value["worker"], format!("{FALLBACK}/bin/flops-worker"));
    assert_eq!(repo.worker_builds().len(), 1);
}

#[test]
fn a_matching_worker_needs_no_build() {
    let repo = nixos_over_ssh("fallback-ok");
    repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
    let (code, value, stderr) = repo.with_fallback(&["status", "here"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds(), Vec::<String>::new());
    assert_eq!(value["machines"][0].get("worker"), None);
    assert_eq!(stderr, "");
}

fn trial_status(repo: &Repo, host: &str, trial: TrialStatus) {
    let mut observation = observation(&sections(&nixos(A, "", A, ""))).unwrap();
    observation.trial = trial;
    repo.worker_reply(
        host,
        &Event::Observed {
            observation: Box::new(observation),
        },
    );
}

#[test]
fn a_worker_that_cannot_read_the_trial_record_is_replaced_by_the_worker_of_this_revision() {
    let repo = nixos_over_ssh("fallback-record");
    trial_status(&repo, "root@here.test", TrialStatus::Pending);
    let (code, value, _) = repo.with_fallback(&["status", "here"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds(), Vec::<String>::new());
    trial_status(&repo, "root@here.test", TrialStatus::UnknownFormat);
    let (code, value, stderr) = repo.with_fallback(&["status", "here"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds().len(), 1);
    assert_eq!(
        value["machines"][0]["worker"],
        format!("{FALLBACK}/bin/flops-worker")
    );
    assert_eq!(
        observed_through(&repo),
        format!("exec '{FALLBACK}/bin/flops-worker' observe")
    );
    assert!(
        stderr.contains("cannot read the trial record")
            && stderr.contains("path:/srv/flops#flops-worker"),
        "{stderr}"
    );
}

#[test]
fn apply_recovers_through_the_built_worker_when_the_running_worker_cannot_read_the_record() {
    let repo = Repo::new("fallback-record-apply");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    trial_status(&repo, "root@web1.test", TrialStatus::UnknownFormat);
    let (code, value, _) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds().len(), 1);
    let ssh = repo.recorded("ssh");
    assert!(
        ssh.contains(&format!("exec '{FALLBACK}/bin/flops-worker' session"))
            && !ssh.contains(&format!("exec '{SYSTEM_WORKER}' session")),
        "{ssh}"
    );
}

#[test]
fn a_worker_of_another_protocol_starts_no_session_before_the_build() {
    let repo = Repo::new("fallback-probe");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("replies/root@web1.test.mismatch"), "").unwrap();
    let (code, value, _) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds().len(), 1);
    assert!(
        !repo.root.join("drifted-session").exists(),
        "{}",
        repo.recorded("ssh")
    );
}

#[test]
fn a_built_worker_of_another_protocol_starts_no_session() {
    let repo = Repo::new("fallback-drifted");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("missing"), "").unwrap();
    std::fs::write(repo.root.join("fallback-drifted"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1"]);
    assert!(
        !repo.root.join("drifted-session").exists(),
        "{}",
        repo.recorded("ssh")
    );
    assert_eq!(code, 2, "{value}");
    let error = &value["machines"][0]["error"];
    assert_eq!(error["code"], "protocol-mismatch", "{value}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("path:/srv/flops#flops-worker"),
        "{value}"
    );
    assert!(!stderr.contains("so flops built"), "{stderr}");
}

#[test]
fn a_switch_after_the_probe_keeps_the_probed_worker() {
    let repo = Repo::new("worker-pinned");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("switched-system"), "").unwrap();
    let (code, value) = repo.json(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["result"], "confirmed");
    assert!(
        !repo.root.join("drifted-session").exists(),
        "{}",
        repo.recorded("ssh")
    );
    assert_eq!(repo.worker_builds(), Vec::<String>::new());
}

#[test]
fn apply_builds_the_worker_once_and_runs_every_step_on_it() {
    let repo = Repo::new("fallback-apply");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("missing"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["result"], "confirmed");
    assert_eq!(repo.worker_builds().len(), 1);
    assert!(repo.linked(PROTOCOL));
    assert!(stderr.contains("Update the flops input"), "{stderr}");
    let ssh = repo.recorded("ssh");
    for sub in ["session", "observe", "plan"] {
        assert!(
            ssh.contains(&format!("exec '{FALLBACK}/bin/flops-worker' {sub}")),
            "{sub}: {ssh}"
        );
    }
}

#[test]
fn a_failed_worker_build_keeps_the_protocol_error_with_the_build_error() {
    let repo = nixos_over_ssh("fallback-failed");
    repo.reply("root@here.test", &sections(&nixos(A, "", A, "")));
    std::fs::write(repo.root.join("missing"), "").unwrap();
    let (code, value, _) = repo.with_fallback(&["show", "here"]);
    assert_eq!(code, 0, "{value}");
    std::fs::remove_file(repo.root.join("fallback")).unwrap();
    let output = repo
        .command(&["--json", "show", "here"])
        .env("FLOPS_WORKER_FLAKE", "path:/srv/flops")
        .output()
        .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(2), "{value}");
    assert_eq!(value["error"]["code"], "protocol-mismatch");
    let message = value["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("nixos-rebuild switch --target-host"),
        "{message}"
    );
    assert!(message.contains("cannot build the worker"), "{message}");
}

#[test]
fn darwin_reads_through_the_worker_of_this_revision_and_warns_to_switch() {
    let repo = Repo::new("fallback-darwin");
    repo.commit(&[("flake.nix", &flake(&[host("laptop", "darwin")]))]);
    repo.reply(
        "root@laptop.test",
        &[
            ("current", &format!("{A}\n")),
            ("current-source", ""),
            ("profile", "system-7-link\n"),
            ("generations", &format!("7 {A} \n")),
            ("failed", "PID Status Label\n"),
            (
                "listeners",
                "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\n",
            ),
        ],
    );
    std::fs::write(repo.root.join("replies/root@laptop.test.mismatch"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["show", "laptop"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["worker"], format!("{FALLBACK}/bin/flops-worker"));
    assert!(stderr.contains("darwin-rebuild switch"), "{stderr}");
}

#[test]
fn rollback_refuses_a_generation_without_a_worker() {
    let repo = Repo::new("rollback-unmanaged");
    repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let mut reply = nixos(B, "", B, "");
    reply.push(("profile", "system-5-link\n".into()));
    reply.push(("generations", format!("2 {A}\n5 {B}\n")));
    repo.reply("root@web1.test", &sections(&reply));
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::create_dir_all(repo.root.join("profiles")).unwrap();
    let (code, value) = repo.json(&["rollback", "web1"]);
    assert_eq!(code, 2, "{value}");
    let error = &value["machines"][0]["error"];
    assert_eq!(error["code"], "unmanaged-generation", "{value}");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.contains("generation 2") && message.contains("--switch-generation 2"),
        "{message}"
    );
    assert!(!repo.recorded("session").contains("prepare"));
    assert!(
        repo.recorded("ssh")
            .contains(r#"-- root@web1.test sh -c 'test -f "$1" && test -x "$1"' sh /nix/var/nix/profiles/system-2-link/flops/worker"#),
        "{}",
        repo.recorded("ssh")
    );
}

#[test]
fn rollback_probes_the_worker_through_a_posix_shell() {
    let repo = Repo::new("rollback-nushell");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let out = repo.out(&rev);
    let mut reply = nixos(B, "", B, "");
    reply.push(("profile", "system-5-link\n".into()));
    reply.push(("generations", format!("2 {out} - {rev}\n5 {B}\n")));
    repo.reply("root@web1.test", &sections(&reply));
    repo.reply_plan("root@web1.test", &planned(B, &out, ""));
    let mut trial = nixos(&out, "", B, "");
    trial.push((
        "current-model",
        "{\"firewall\":{\"enable\":false}}\n".into(),
    ));
    trial.push(("token", "fresh\n".into()));
    trial_reply(&repo, &trial);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    let worker = repo.root.join("profiles/system-2-link/flops/worker");
    std::fs::create_dir_all(worker.parent().unwrap()).unwrap();
    std::fs::write(&worker, "").unwrap();
    std::fs::set_permissions(&worker, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(repo.root.join("nushell"), "").unwrap();
    let (code, value) = repo.json(&["rollback", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert!(repo.root.join("confirmed").exists());
}

#[test]
fn rollback_refuses_a_generation_whose_worker_is_a_directory() {
    let repo = Repo::new("rollback-directory");
    repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let mut reply = nixos(B, "", B, "");
    reply.push(("profile", "system-5-link\n".into()));
    reply.push(("generations", format!("2 {A}\n5 {B}\n")));
    repo.reply("root@web1.test", &sections(&reply));
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::create_dir_all(repo.root.join("profiles/system-2-link/flops/worker")).unwrap();
    let (code, value) = repo.json(&["rollback", "web1"]);
    assert_eq!(code, 2, "{value}");
    assert_eq!(
        value["machines"][0]["error"]["code"], "unmanaged-generation",
        "{value}"
    );
    assert!(!repo.recorded("session").contains("prepare"));
}

#[test]
fn apply_removes_the_built_worker_once_the_new_system_has_a_matching_one() {
    let repo = Repo::new("fallback-settle");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("missing"), "").unwrap();
    std::fs::write(repo.root.join("installs-worker"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert!(!repo.linked(PROTOCOL), "{}", repo.recorded("ssh"));
    assert!(!stderr.contains("Update the flops input"), "{stderr}");
}

#[test]
fn apply_removes_the_built_worker_after_a_switch_through_the_system_worker() {
    let repo = Repo::new("fallback-settle-system");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    repo.link(PROTOCOL);
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds(), Vec::<String>::new());
    assert!(!repo.linked(PROTOCOL), "{}", repo.recorded("ssh"));
    assert!(!stderr.contains("Update the flops input"), "{stderr}");
}

#[test]
fn apply_keeps_the_worker_built_for_another_protocol() {
    let repo = Repo::new("fallback-settle-other");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    repo.link(PROTOCOL);
    repo.link(PROTOCOL + 1);
    let (code, value, _) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert!(!repo.linked(PROTOCOL), "{}", repo.recorded("ssh"));
    assert!(repo.linked(PROTOCOL + 1), "{}", repo.recorded("ssh"));
}

#[test]
fn apply_warns_when_the_new_system_brings_a_worker_of_another_protocol() {
    let repo = Repo::new("fallback-settle-drift");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    repo.link(PROTOCOL);
    std::fs::write(repo.root.join("installs-drift"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert!(stderr.contains("Update the flops input"), "{stderr}");
    assert!(repo.linked(PROTOCOL));
}

#[test]
fn apply_leaves_a_machine_without_a_built_worker_alone() {
    let repo = Repo::new("fallback-settle-none");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("installs-unreachable"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1"]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["machines"][0]["result"], "confirmed");
    assert!(!stderr.contains("fallback-worker"), "{stderr}");
}

#[test]
fn apply_removes_the_built_worker_on_the_host_that_built_it() {
    let repo = Repo::new("fallback-settle-host");
    let running = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let rev = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[]).replace("root@web1.test", "root@moved.test")]),
    )]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    repo.git(&["reset", "--quiet", "--hard", &running]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("missing"), "").unwrap();
    std::fs::write(repo.root.join("installs-worker"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1", "--to", &rev]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(repo.worker_builds().len(), 1);
    assert!(
        repo.recorded("ssh").contains(&format!(
            "-- root@web1.test rm -f /var/lib/flops/fallback-worker-{PROTOCOL}"
        )),
        "{}\n{stderr}",
        repo.recorded("ssh")
    );
}

#[test]
fn a_test_apply_keeps_the_built_worker() {
    let repo = Repo::new("fallback-test");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &rev]);
    trial(&repo, &rev);
    std::fs::write(repo.root.join("case"), "ok").unwrap();
    std::fs::write(repo.root.join("missing"), "").unwrap();
    std::fs::write(repo.root.join("installs-worker"), "").unwrap();
    let (code, value, stderr) = repo.with_fallback(&["apply", "web1", "--test"]);
    assert_eq!(code, 0, "{value}");
    assert!(repo.linked(PROTOCOL));
    assert!(!stderr.contains("Update the flops input"), "{stderr}");
}
