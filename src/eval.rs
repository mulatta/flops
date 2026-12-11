use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::compare::DrvDiff;
use crate::output::{Error, Source as ErrorSource};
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
    pub evaluated: RefCell<HashMap<String, Vec<u8>>>,
}

#[derive(Deserialize)]
struct Record {
    action: String,
    level: Option<u8>,
    code: Option<String>,
    raw_msg: Option<String>,
}

impl Iets {
    fn run(&self, args: &[&str]) -> Result<Output, Error> {
        let mut args = args.to_vec();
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

    pub fn diff(&self, a: &str, b: &str) -> Result<DrvDiff, Error> {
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
