use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

struct Repo {
    dir: PathBuf,
    cache: PathBuf,
}

impl Repo {
    fn new(name: &str) -> Repo {
        let root = std::env::temp_dir().join(format!("flops-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("repo");
        std::fs::create_dir_all(&dir).unwrap();
        let repo = Repo {
            dir,
            cache: root.join("cache"),
        };
        repo.git(&["init", "--quiet"]);
        repo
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
        Command::new(env!("CARGO_BIN_EXE_flops"))
            .arg("--flake")
            .arg(&self.dir)
            .args(args)
            .env("XDG_CACHE_HOME", &self.cache)
            .current_dir(Path::new("/"))
            .output()
            .unwrap()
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
        machines.{name}.attrPath = [ "nixosConfigurations" "{attr}" ];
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
          buildCommand = "mkdir $out\nln -s ${{self}} $out/flake\n${{text}}";
        }};
        config.flops.model = {{ class = "nixos"; inherit units; }};
      }};
      fleet = {{ {} }};
    in
    {{
      nixosConfigurations = fleet.configurations;
      flops.data = {{
        machines = fleet.machines;
        tags.all.machines = builtins.attrNames fleet.machines;
      }};
    }};
}}
"#,
        machines.concat()
    )
}

#[test]
fn impact_compares_each_machine_of_two_revisions() {
    let repo = Repo::new("impact");
    let first = repo.commit(&[
        ("README.md", "one\n"),
        (
            "flake.nix",
            &flake(&[
                machine("web1", "web1", &[("nginx.service", "a")]),
                machine("old", "old", &[]),
                machine("moved", "moved", &[]),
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

    let (code, value) = repo.json(&["impact", "--from", &first, "--to", &docs]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["result"]["changed"]["value"], json!([]));
    assert_eq!(value["result"]["added"]["value"], json!([]));
    assert_eq!(value["result"]["removed"]["value"], json!([]));

    let (code, value) = repo.json(&["impact", "--from", &docs, "--to", &last]);
    assert_eq!(code, 1, "{value}");
    let result = &value["result"];
    assert_eq!(result["from"]["rev"], json!(docs));
    assert_eq!(result["to"]["rev"], json!(last));
    assert_eq!(
        result["changed"],
        json!({ "value": ["web1"], "evidence": "computed" })
    );
    assert_eq!(result["added"]["value"], json!(["new"]));
    assert_eq!(result["removed"]["value"], json!(["old"]));
    assert_eq!(
        result["units"]["value"]["web1"],
        json!({ "added": [], "removed": [], "changed": ["nginx.service"] })
    );
}

#[test]
fn impact_text_marks_each_line_as_computed() {
    let repo = Repo::new("text");
    let first = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let last = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("nginx.service", "a")])]),
    )]);
    let output = repo.flops(&["impact", "--from", &first, "--to", &last]);
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "= computed  ~ observed  ! proven");
    assert_eq!(lines[2], "= changed web1: units added nginx.service");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn diff_reports_the_model_difference_of_one_machine() {
    let repo = Repo::new("diff");
    let first = repo.commit(&[(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("a.service", "1")])]),
    )]);
    let docs = repo.commit(&[("README.md", "docs\n")]);
    repo.write(
        "flake.nix",
        &flake(&[machine("web1", "web1", &[("a.service", "2")])]),
    );

    let (code, value) = repo.json(&["diff", "web1", "--from", &first, "--to", &docs]);
    assert_eq!(code, 0, "{value}");
    assert_eq!(value["result"]["sameModuloSource"]["value"], json!(true));

    let (code, value) = repo.json(&["diff", "web1", "--from", &docs, "--to", "wt"]);
    assert_eq!(code, 1, "{value}");
    let result = &value["result"];
    assert_eq!(result["to"]["dirty"], json!(true));
    assert_eq!(result["to"]["rev"], json!(null));
    assert!(
        result["to"]["out"]
            .as_str()
            .unwrap()
            .starts_with("/nix/store/")
    );
    assert_eq!(result["units"]["value"]["changed"], json!(["a.service"]));
}

#[test]
fn an_unknown_tag_exits_two() {
    let repo = Repo::new("tag");
    let rev = repo.commit(&[("flake.nix", &flake(&[machine("web1", "web1", &[])]))]);
    let (code, value) = repo.json(&["impact", "@typo", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 2);
    assert_eq!(value["error"]["code"], json!("usage"));
    assert_eq!(value["result"], json!(null));
}

#[test]
fn an_evaluation_error_keeps_the_code_of_iets() {
    let repo = Repo::new("eval");
    let rev = repo.commit(&[("flake.nix", "{ outputs = _: { }; }\n")]);
    let (code, value) = repo.json(&["impact", "--from", &rev, "--to", &rev]);
    assert_eq!(code, 2);
    assert_eq!(value["error"]["code"], json!("missing-attr"));
    assert_eq!(value["error"]["source"], json!("iets"));
}

#[test]
fn a_bad_command_line_with_json_prints_the_error_envelope() {
    let repo = Repo::new("usage");
    let (code, value) = repo.json(&["diff", "web1"]);
    assert_eq!(code, 2);
    assert_eq!(value["command"], json!("diff"));
    assert_eq!(value["error"]["code"], json!("usage"));
    assert_eq!(value["result"], json!(null));
}
