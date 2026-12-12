use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::compare::DrvDiff;
use crate::inventory::{Configuration, Inventory, Machine};
use crate::output::{AssertionFailure, Error, Source as ErrorSource};
use crate::reference::Ref;

pub struct Flake {
    root: PathBuf,
    dir: String,
    git: bool,
}

#[derive(Debug, Clone)]
pub struct Source {
    pub reference: Ref,
    pub rev: Option<String>,
    pub dirty: bool,
    url: String,
}

impl Source {
    pub fn tree(reference: Ref, dir: &str) -> Source {
        Source {
            reference,
            rev: None,
            dirty: false,
            url: format!("path:{}", percent_encode(dir)),
        }
    }

    pub fn installable(&self, attr_path: &[String]) -> String {
        let path: Vec<String> = attr_path.iter().map(|a| quote(a)).collect();
        format!("{}#.{}", self.url, path.join("."))
    }
}

fn quote(attr: &str) -> String {
    let plain = attr
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && attr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_'-".contains(c));
    match plain {
        true => attr.to_string(),
        false => serde_json::to_string(attr).expect("a string serializes"),
    }
}

fn percent_encode(path: &str) -> String {
    path.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn git(dir: &Path, args: &[&str]) -> Result<Output, Error> {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| Error::flops("tool-failed", format!("cannot run git: {e}")))
}

fn stdout(output: Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_string()
}

impl Flake {
    pub fn checkout(&self) -> Option<&Path> {
        self.git.then_some(self.root.as_path())
    }

    pub fn has_commit(&self, rev: &str) -> bool {
        let spec = format!("{rev}^{{commit}}");
        self.git && git(&self.root, &["cat-file", "-e", &spec]).is_ok_and(|o| o.status.success())
    }

    pub fn at_commit(&self, reference: &Ref, rev: &str) -> Result<Source, Error> {
        let source = self.resolve(&Ref::Rev(rev.to_string()))?;
        Ok(Source {
            reference: reference.clone(),
            ..source
        })
    }

    pub fn open(path: &Path) -> Result<Flake, Error> {
        let output = git(path, &["rev-parse", "--show-toplevel", "--show-prefix"])?;
        if output.status.success() {
            let text = stdout(output);
            let mut lines = text.lines();
            let root = PathBuf::from(lines.next().unwrap_or_default());
            let dir = lines
                .next()
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_string();
            return Ok(Flake {
                root,
                dir,
                git: true,
            });
        }
        let root = path
            .canonicalize()
            .map_err(|e| Error::usage(format!("{}: {e}", path.display())))?;
        eprintln!(
            "flops: warning: {} is not inside a git repository. Its systems include untracked files and differ from the ones CI builds from git.",
            root.display()
        );
        Ok(Flake {
            root,
            dir: String::new(),
            git: false,
        })
    }

    pub fn resolve(&self, reference: &Ref) -> Result<Source, Error> {
        let root = percent_encode(&self.root.to_string_lossy());
        let dir = match self.dir.as_str() {
            "" => String::new(),
            dir => format!("dir={}", percent_encode(dir)),
        };
        let query = |params: &[&str]| {
            let params: Vec<&str> = params.iter().copied().filter(|p| !p.is_empty()).collect();
            match params.is_empty() {
                true => String::new(),
                false => format!("?{}", params.join("&")),
            }
        };
        match reference {
            Ref::Rev(name) if self.git => {
                let spec = format!("{name}^{{commit}}");
                let output = git(
                    &self.root,
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        "--end-of-options",
                        &spec,
                    ],
                )?;
                if !output.status.success() {
                    return Err(Error::usage(format!("'{name}' names no commit")));
                }
                let rev = stdout(output);
                Ok(Source {
                    reference: reference.clone(),
                    url: format!("git+file://{root}{}", query(&[&format!("rev={rev}"), &dir])),
                    rev: Some(rev),
                    dirty: false,
                })
            }
            Ref::Rev(name) => Err(Error::usage(format!(
                "'{name}' is a git revision, and {} is not inside a git repository",
                self.root.display()
            ))),
            Ref::WorkTree if self.git => {
                let status = git(
                    &self.root,
                    &["status", "--porcelain", "--untracked-files=no"],
                )?;
                if !status.status.success() {
                    return Err(Error::flops(
                        "tool-failed",
                        format!(
                            "git status failed in {}: {}",
                            self.root.display(),
                            String::from_utf8_lossy(&status.stderr).trim_end()
                        ),
                    ));
                }
                Ok(Source {
                    reference: reference.clone(),
                    url: format!("git+file://{root}{}", query(&[&dir])),
                    rev: None,
                    dirty: !stdout(status).is_empty(),
                })
            }
            Ref::WorkTree => Ok(Source {
                reference: reference.clone(),
                url: format!("path:{root}"),
                rev: None,
                dirty: false,
            }),
            other => Err(Error::usage(format!(
                "'{other}' names a system path, not a tree"
            ))),
        }
    }
}

pub struct Iets {
    pub impure: bool,
    pub verbose: bool,
    pub batch: Cell<usize>,
    pub evaluated: RefCell<HashMap<String, Vec<u8>>>,
    pub drvs: RefCell<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct Declaration<M> {
    #[serde(flatten)]
    inventory: Inventory<M>,
    #[serde(default)]
    assertions: Vec<AssertionFailure>,
}

#[derive(Deserialize)]
struct Record {
    action: String,
    level: Option<u8>,
    code: Option<String>,
    raw_msg: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    attr_path: Vec<String>,
    drv_path: Option<String>,
    outputs: Option<BTreeMap<String, Option<String>>>,
    extra_value: Option<Extra>,
}

#[derive(Deserialize)]
struct Extra {
    model: serde_json::Value,
}

impl Iets {
    fn run(&self, args: &[&str]) -> Result<Output, Error> {
        let mut args = args.to_vec();
        args.splice(1..1, ["--option", "allow-import-from-derivation", "false"]);
        if self.impure {
            args.insert(1, "--impure");
        }
        let args = args.as_slice();
        if self.verbose {
            let words: Vec<String> = args.iter().map(|a| shell_word(a)).collect();
            eprintln!("+ iets {}", words.join(" "));
        }
        Command::new("iets")
            .args(args)
            .output()
            .map_err(|e| Error::flops("tool-failed", format!("cannot run iets: {e}")))
    }

    fn error(output: &Output) -> Error {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut error = None;
        for line in stderr.lines() {
            let Some(record) = line
                .strip_prefix("@nix ")
                .and_then(|json| serde_json::from_str::<Record>(json).ok())
            else {
                eprintln!("{line}");
                continue;
            };
            match (record.action.as_str(), record.level, record.raw_msg) {
                ("msg", Some(0), Some(message)) => {
                    error = Some(Error {
                        code: record.code.unwrap_or_else(|| "eval".into()),
                        source: ErrorSource::Iets,
                        message,
                        failures: Vec::new(),
                    })
                }
                ("msg", Some(1), Some(message)) => eprintln!("iets: warning: {message}"),
                _ => {}
            }
        }
        error.unwrap_or_else(|| {
            Error::flops(
                "tool-failed",
                format!("iets exited with {} and reported no error", output.status),
            )
        })
    }

    pub fn eval<T: DeserializeOwned>(&self, installable: &str) -> Result<T, Error> {
        let cached = self.evaluated.borrow().get(installable).cloned();
        let stdout = match cached {
            Some(stdout) => stdout,
            None => {
                let output = self.run(&[
                    "eval",
                    "--json",
                    "--log-format",
                    "internal-json",
                    installable,
                ])?;
                if !output.status.success() {
                    return Err(Self::error(&output));
                }
                let stdout = output.stdout;
                self.evaluated
                    .borrow_mut()
                    .insert(installable.to_string(), stdout.clone());
                stdout
            }
        };
        serde_json::from_slice(&stdout).map_err(|e| {
            Error::flops(
                "tool-failed",
                format!("{installable} is not what flops expects: {e}"),
            )
        })
    }

    pub fn targets(&self, flake: &Flake) -> Result<Inventory<Machine>, Error> {
        self.inventory(&flake.resolve(&Ref::WorkTree)?)
    }

    pub fn inventory<M: DeserializeOwned>(&self, source: &Source) -> Result<Inventory<M>, Error> {
        let data: Declaration<M> =
            self.eval(&source.installable(&["flops".into(), "data".into()]))?;
        if !data.assertions.is_empty() {
            return Err(Error::inventory_assertion(data.assertions));
        }
        Ok(data.inventory)
    }

    pub fn historical_inventory(
        &self,
        source: &Source,
    ) -> Result<Option<Inventory<Configuration>>, Error> {
        match self.inventory(source) {
            Ok(inventory) => Ok(Some(inventory)),
            Err(error)
                if error.source == ErrorSource::Iets
                    && error.code == "missing-attr"
                    && error
                        .message
                        .ends_with("does not provide attribute 'flops.data'") =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub fn batch(&self, source: &Source, machines: &[&[String]]) {
        let size = self.batch.get();
        if size == 0 {
            return;
        }
        let value = "c.config.system.build.toplevel // { flopsModel = c.config.flops.model; }";
        for chunk in machines.chunks(size) {
            if self.batch.get() == 0 {
                return;
            }
            let jobs: BTreeMap<String, &[String]> = chunk
                .iter()
                .enumerate()
                .map(|(index, path)| (index.to_string(), *path))
                .collect();
            let jobs = serde_json::to_string(&jobs).expect("attribute paths serialize");
            let select = format!(
                "f: builtins.mapAttrs (_: path: let c = builtins.foldl' (v: k: v.${{k}}) f.outputs path; in {value}) (builtins.fromJSON {})",
                nix_string(&jobs)
            );
            match self.run(&[
                "eval-jobs",
                "--flake",
                &source.url,
                "--max-memory-size",
                "0",
                "--select",
                &select,
                "--apply",
                "d: { model = d.flopsModel; }",
            ]) {
                Ok(output) => {
                    self.record(source, chunk, &output.stdout);
                    if !output.status.success() {
                        self.batch.set(0);
                    }
                }
                Err(_) => self.batch.set(0),
            }
        }
    }

    fn record(&self, source: &Source, machines: &[&[String]], stdout: &[u8]) {
        for line in stdout.split(|b| *b == b'\n') {
            let Ok(job) = serde_json::from_slice::<Job>(line) else {
                continue;
            };
            let machine = job
                .attr_path
                .first()
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|index| machines.get(index));
            let (Some(machine), Some(drv)) = (machine, job.drv_path) else {
                continue;
            };
            let installable = |rest: &[&str]| {
                let rest = rest.iter().map(|s| s.to_string());
                source.installable(&machine.iter().cloned().chain(rest).collect::<Vec<_>>())
            };
            let mut evaluated = self.evaluated.borrow_mut();
            let mut record = |rest: &[&str], value: serde_json::Value| {
                evaluated.insert(installable(rest), value.to_string().into());
            };
            record(
                &["config", "system", "build", "toplevel", "drvPath"],
                drv.clone().into(),
            );
            if let Some(out) = job.outputs.and_then(|mut o| o.remove("out").flatten()) {
                record(
                    &["config", "system", "build", "toplevel", "outPath"],
                    out.into(),
                );
            }
            if let Some(extra) = job.extra_value {
                record(&["config", "flops", "model"], extra.model);
            }
            let toplevel = installable(&["config", "system", "build", "toplevel"]);
            self.drvs.borrow_mut().insert(toplevel, drv);
        }
    }

    pub fn diff(&self, a: &str, b: &str) -> Result<DrvDiff, Error> {
        let drv = |installable: &str| self.drvs.borrow().get(installable).cloned();
        let (x, y) = (drv(a), drv(b));
        if (x.is_some() || y.is_some())
            && let Ok(diff) = self.compare(x.as_deref().unwrap_or(a), y.as_deref().unwrap_or(b))
        {
            return Ok(diff);
        }
        self.compare(a, b)
    }

    fn compare(&self, a: &str, b: &str) -> Result<DrvDiff, Error> {
        let output = self.run(&[
            "diff",
            "--json",
            "--depth",
            "0",
            "--log-format",
            "internal-json",
            a,
            b,
        ])?;
        if !matches!(output.status.code(), Some(0 | 1)) {
            return Err(Self::error(&output));
        }
        serde_json::from_slice(&output.stdout).map_err(|e| {
            Error::flops(
                "tool-failed",
                format!("iets diff printed unexpected JSON: {e}"),
            )
        })
    }
}

fn nix_string(text: &str) -> String {
    let text = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace("${", "\\${");
    format!("\"{text}\"")
}

fn shell_word(word: &str) -> String {
    match word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./:=+@%,".contains(c))
    {
        true => word.to_string(),
        false => format!("'{}'", word.replace('\'', r"'\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(url: &str) -> Source {
        Source {
            reference: Ref::WorkTree,
            rev: None,
            dirty: false,
            url: url.into(),
        }
    }

    fn iets() -> Iets {
        Iets {
            impure: false,
            verbose: false,
            batch: Cell::new(6),
            evaluated: Default::default(),
            drvs: Default::default(),
        }
    }

    #[test]
    fn a_batch_records_each_job_under_the_installables_of_its_machine() {
        let source = source("path:/nonexistent/flops-batch");
        let machines =
            ["web1", "web2", "web3"].map(|name| ["nixosConfigurations", name].map(String::from));
        let machines: Vec<&[String]> = machines.iter().map(|m| m.as_slice()).collect();
        let stdout = [
            r#"{"attrPath":["2"],"drvPath":"/nix/store/c-web3.drv","outputs":{"out":"/nix/store/c-web3"},"extraValue":{"model":{"class":"darwin"}}}"#,
            r#"{"attrPath":["1"],"error":"boom","fatal":false}"#,
            r#"{"attrPath":["0"],"drvPath":"/nix/store/a-web1.drv","outputs":{"out":"/nix/store/a-web1"},"extraValue":{"model":{"class":"nixos"}}}"#,
        ]
        .join("\n");
        let iets = iets();
        iets.record(&source, &machines, stdout.as_bytes());

        let at = |name: &str, rest: &[&str]| {
            let path = ["nixosConfigurations", name]
                .into_iter()
                .chain(rest.iter().copied());
            source.installable(&path.map(|s| s.to_string()).collect::<Vec<_>>())
        };
        let toplevel = ["config", "system", "build", "toplevel"];
        let drv_path = [&toplevel[..], &["drvPath"]].concat();
        let out_path = [&toplevel[..], &["outPath"]].concat();
        for (name, hash, class) in [("web1", "a", "nixos"), ("web3", "c", "darwin")] {
            let drv = format!("/nix/store/{hash}-{name}.drv");
            assert_eq!(iets.eval::<String>(&at(name, &drv_path)).unwrap(), drv);
            assert_eq!(
                iets.eval::<String>(&at(name, &out_path)).unwrap(),
                format!("/nix/store/{hash}-{name}")
            );
            assert_eq!(
                iets.eval::<serde_json::Value>(&at(name, &["config", "flops", "model"]))
                    .unwrap(),
                serde_json::json!({ "class": class })
            );
            assert_eq!(iets.drvs.borrow().get(&at(name, &toplevel)), Some(&drv));
        }
        assert_eq!(iets.drvs.borrow().get(&at("web2", &toplevel)), None);
        assert!(iets.eval::<String>(&at("web2", &drv_path)).is_err());
    }

    #[test]
    fn a_nix_string_reads_back_as_the_text_it_quotes() {
        let text = "a \"quote\", a \\ backslash, ${interpolation}, $${x},\na newline";
        let output = iets()
            .run(&["eval", "--json", "-E", &nix_string(text)])
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let read: String = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(read, text);
    }

    #[test]
    fn an_installable_names_the_whole_attribute_path() {
        let path = ["nixosConfigurations", "web1", "config"].map(String::from);
        assert_eq!(
            source("git+file:///src").installable(&path),
            "git+file:///src#.nixosConfigurations.web1.config"
        );
    }

    #[test]
    fn an_attribute_that_is_not_an_identifier_is_quoted() {
        let path = ["nixosConfigurations", "web1.example", "2x"].map(String::from);
        assert_eq!(
            source("path:/src").installable(&path),
            r#"path:/src#.nixosConfigurations."web1.example"."2x""#
        );
    }

    #[test]
    fn an_iets_failure_without_an_error_record_is_tool_failed() {
        use std::os::unix::process::ExitStatusExt;
        for status in [1 << 8, 9].map(std::process::ExitStatus::from_raw) {
            let output = Output {
                status,
                stdout: Vec::new(),
                stderr: b"something broke\n".to_vec(),
            };
            let error = Iets::error(&output);
            assert_eq!(
                (error.code.as_str(), &error.source),
                ("tool-failed", &ErrorSource::Flops),
                "{status}"
            );
        }
    }

    #[test]
    fn a_failing_git_status_is_an_error_not_a_clean_tree() {
        let root = std::env::temp_dir().join(format!("flops-status-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let flake = Flake {
            root,
            dir: String::new(),
            git: true,
        };
        let error = flake.resolve(&Ref::WorkTree).unwrap_err();
        assert_eq!(error.code, "tool-failed");
    }
}
