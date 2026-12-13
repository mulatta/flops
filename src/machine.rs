use std::collections::BTreeMap;
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use flops_protocol::TrialObservation;
use serde::Serialize;

use crate::compare::Model;
use crate::inventory::{Class, Machine};
use crate::listener::{self, Listener};
use crate::output::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub out: String,
    pub source: Option<String>,
    pub revision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Generation {
    pub number: u32,
    #[serde(flatten)]
    pub link: Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nixos {
    pub booted: Link,
    pub boot_parts: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct Built {
    pub model: Arc<Model>,
    pub drv: Option<String>,
}

#[derive(Debug)]
pub struct Observation {
    pub current: Link,
    pub model: Option<Built>,
    pub profile: Option<u32>,
    pub generations: Vec<Generation>,
    pub nixos: Option<Nixos>,
    pub failed_units: Vec<String>,
    pub listeners: Vec<Listener>,
}

impl Observation {
    pub fn generation(&self, path: &str) -> Option<u32> {
        self.generations
            .iter()
            .rev()
            .find(|g| g.link.out == path)
            .map(|g| g.number)
    }
}

const SCRIPT: &str = r#"s() { printf '@flops %s\n' "$1"; }
current=$(readlink /run/current-system)
s current; echo "$current"
s current-source; readlink "$current/flops/source"
s current-revision; cat "$current/flops/revision" 2>/dev/null
s profile; readlink /nix/var/nix/profiles/system
s generations
for l in /nix/var/nix/profiles/system-*-link; do
  [ -L "$l" ] || continue
  n=${l#/nix/var/nix/profiles/system-}
  f=$(readlink "$l/flops/source"); r=$(cat "$l/flops/revision" 2>/dev/null)
  printf '%s %s %s %s\n' "${n%-link}" "$(readlink "$l")" "${f:--}" "${r:--}"
done
"#;

const NIXOS: &str = r#"booted=$(readlink /run/booted-system)
s booted; echo "$booted"
s booted-source; readlink "$booted/flops/source"
s booted-revision; cat "$booted/flops/revision" 2>/dev/null
s boot-parts
for p in kernel initrd kernel-modules; do
  [ "$(readlink "$booted/$p")" = "$(readlink "$current/$p")" ] || echo "$p"
done
s failed; systemctl --failed --no-legend --plain || exit 1
s uid; id -u || exit 1
s listeners; ss -tulnpH || exit 1
s interfaces; ip -o address show | awk '$3 == "inet" || $3 == "inet6" {print $2, $4}'
"#;

const MODEL: &str = r#"if [ -f "$current/flops/model.json" ]; then
  s current-model
  cat "$current/flops/model.json" || exit 1
  echo
fi
"#;

const DERIVER: &str = r#"if [ -f "$current/flops/model.json" ]; then
  s current-deriver
  nix-store --query --deriver "$current" 2>/dev/null || :
fi
"#;

const DARWIN: &str = r#"s failed; launchctl list || exit 1
s listeners
sockets() {
  errors=$(lsof -nP +c 0 "$@" 2>&1 >&3)
  status=$?
  [ -z "$errors" ] || printf '%s\n' "$errors" >&2
  [ "$status" -eq 0 ] || { [ "$status" -eq 1 ] && [ -z "$errors" ]; }
}
sockets -iTCP -sTCP:LISTEN 3>&1 || exit 1
sockets -iUDP 3>&1 || exit 1
s interfaces; ifconfig | awk '/^[^[:space:]]/ {dev=$1; sub(/:$/, "", dev)} $1 == "inet" || $1 == "inet6" {print dev, $2}'
"#;

pub fn readlink(text: &str) -> Option<String> {
    let target = text.trim();
    (!target.is_empty()).then(|| target.to_string())
}

pub fn revision(text: &str) -> Option<String> {
    let line = text.lines().next()?.trim();
    let commit = line.strip_suffix("-dirty").unwrap_or(line);
    (!commit.is_empty() && commit.chars().all(|c| c.is_ascii_hexdigit())).then(|| line.to_string())
}

fn field(word: Option<&str>) -> Option<&str> {
    word.filter(|w| *w != "-")
}

pub fn failed_units(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(String::from)
        .collect()
}

fn failed_jobs(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let status: i32 = fields.nth(1)?.parse().ok()?;
            let label = fields.next()?;
            (status != 0 && label.starts_with("org.nixos.")).then(|| label.to_string())
        })
        .collect()
}

pub fn profile(text: &str) -> Option<u32> {
    text.trim()
        .strip_prefix("system-")?
        .strip_suffix("-link")?
        .parse()
        .ok()
}

pub fn generations(text: &str) -> Result<Vec<Generation>, String> {
    let mut generations = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut words = line.split_whitespace();
            let number = words.next().and_then(|n| n.parse().ok());
            match (number, words.next()) {
                (Some(number), Some(out)) => Ok(Generation {
                    number,
                    link: Link {
                        out: out.to_string(),
                        source: field(words.next()).map(String::from),
                        revision: field(words.next()).and_then(revision),
                    },
                }),
                _ => Err(format!("unexpected generation line '{line}'")),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    generations.sort_by_key(|g| g.number);
    Ok(generations)
}

pub struct Sections<'a>(BTreeMap<&'a str, String>);

impl<'a> Sections<'a> {
    pub fn new(text: &'a str) -> Sections<'a> {
        let mut sections = BTreeMap::new();
        let mut name = None;
        for line in text.lines() {
            if let Some(next) = line.strip_prefix("@flops ") {
                name = Some(next);
                sections.insert(next, String::new());
            } else if let Some(body) = name.and_then(|n| sections.get_mut(n)) {
                body.push_str(line);
                body.push('\n');
            }
        }
        Sections(sections)
    }

    pub fn get(&self, name: &str) -> Result<&str, String> {
        self.0
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| format!("the reply has no {name} section"))
    }
}

pub fn parse(class: Class, text: &str) -> Result<Observation, String> {
    let sections = Sections::new(text);
    let section = |name: &str| sections.get(name);
    let link = |name: &str| -> Result<Link, String> {
        Ok(Link {
            out: readlink(section(name)?).ok_or_else(|| format!("{name} has no target"))?,
            source: readlink(section(&format!("{name}-source"))?),
            revision: sections
                .get(&format!("{name}-revision"))
                .ok()
                .and_then(revision),
        })
    };
    let (nixos, failed_units, mut listeners) = match class {
        Class::Darwin => (
            None,
            failed_jobs(section("failed")?),
            listener::lsof(section("listeners")?)?,
        ),
        Class::Nixos => (
            Some(Nixos {
                booted: link("booted")?,
                boot_parts: sections
                    .get("boot-parts")
                    .ok()
                    .map(|text| text.lines().map(String::from).collect()),
            }),
            failed_units(section("failed")?),
            listener::ss(
                section("listeners")?,
                section("uid")?
                    .trim()
                    .parse()
                    .map_err(|_| "invalid remote uid")?,
            )?,
        ),
    };
    listener::name_interfaces(&mut listeners, section("interfaces").unwrap_or_default());
    let model = if let Ok(json) = section("current-model") {
        let model =
            serde_json::from_str(json).map_err(|e| format!("current flops/model.json: {e}"))?;
        let drv = section("current-deriver")
            .ok()
            .map(str::trim)
            .filter(|path| path.ends_with(".drv") && crate::reference::in_store(path))
            .map(String::from);
        Some(Built {
            model: Arc::new(model),
            drv,
        })
    } else {
        None
    };
    Ok(Observation {
        current: link("current")?,
        model,
        profile: profile(section("profile")?),
        generations: generations(section("generations")?)?,
        nixos,
        failed_units,
        listeners,
    })
}

pub fn trial(reading: TrialObservation) -> Result<Observation, String> {
    let link = |out| Link {
        out,
        source: None,
        revision: None,
    };
    let mut listeners = listener::ss(&reading.sockets, 0)?;
    listener::name_interfaces(&mut listeners, &reading.interfaces);
    let model = reading
        .model
        .as_deref()
        .map(|text| {
            serde_json::from_str(text)
                .map(|model| Built {
                    model: Arc::new(model),
                    drv: None,
                })
                .map_err(|error| format!("current flops/model.json: {error}"))
        })
        .transpose()?;
    Ok(Observation {
        current: link(reading.current),
        model,
        profile: None,
        generations: Vec::new(),
        nixos: Some(Nixos {
            booted: link(reading.booted),
            boot_parts: Some(reading.boot_parts),
        }),
        failed_units: reading.failed_units,
        listeners,
    })
}

pub const SSH_OPTIONS: [&str; 8] = [
    "-o",
    "BatchMode=yes",
    "-o",
    "ConnectTimeout=3",
    "-o",
    "ServerAliveInterval=10",
    "-o",
    "ServerAliveCountMax=3",
];

#[derive(Clone, Copy)]
pub enum Query {
    State,
    Model,
    Diff,
}

pub fn observe(
    name: &str,
    machine: &Machine,
    query: Query,
    verbose: bool,
) -> Result<Observation, Error> {
    let script = script(machine.config.class, query);
    let reply = session(name, machine, &[], &script, verbose)?;
    parse(machine.config.class, &reply.stdout)
        .map_err(|e| Error::flops("tool-failed", format!("{name}: {e}")))
}

pub fn script(class: Class, query: Query) -> String {
    let script = match class {
        Class::Nixos => NIXOS,
        Class::Darwin => DARWIN,
    };
    let mut script = format!("{SCRIPT}{script}");
    match query {
        Query::State => {}
        Query::Model => script.push_str(MODEL),
        Query::Diff => {
            script.push_str(MODEL);
            script.push_str(DERIVER);
        }
    }
    script
}

pub struct Reply {
    pub stdout: String,
    pub stderr: String,
}

pub fn session(
    name: &str,
    machine: &Machine,
    options: &[&str],
    script: &str,
    verbose: bool,
) -> Result<Reply, Error> {
    let host = machine.target_host.as_str();
    let mut words = vec!["ssh"];
    words.extend_from_slice(options);
    words.extend(SSH_OPTIONS);
    words.extend(["--", host, "sh", "-s"]);
    let output = run(&words, None, script.as_bytes(), verbose)?;
    let reply = Reply {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
    let stderr: Vec<&str> = (reply.stderr.lines())
        .filter(|line| !line.starts_with("debug1: "))
        .collect();
    let stderr = stderr.join("\n");
    match output.status.code() {
        Some(0) => Ok(reply),
        Some(255) => Err(Error::unreachable(format!("{host}: {stderr}"))),
        _ => Err(Error::flops(
            "tool-failed",
            format!(
                "{name}: {} exited with {}: {stderr}",
                words.join(" "),
                output.status,
            ),
        )),
    }
}

pub fn store_url(host: &str) -> Result<String, Error> {
    let plain = host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "@.-_:[]".contains(c));
    match plain && !host.is_empty() && !host.starts_with('-') {
        true => Ok(format!("ssh-ng://{host}")),
        false => Err(Error::usage(format!(
            "targetHost '{host}' is not a plain [user@]host, so flops cannot name it in an ssh-ng:// store URL"
        ))),
    }
}

pub fn fetch(machine: &Machine, path: &str, verbose: bool) -> Result<(), Error> {
    if !std::path::Path::new(path).exists() {
        copy(&machine.target_host, "--from", path, verbose)?;
    }
    Ok(())
}

pub fn send(machine: &Machine, path: &str, verbose: bool) -> Result<(), Error> {
    if std::path::Path::new(path).exists() {
        copy(&machine.target_host, "--to", path, verbose)?;
    }
    Ok(())
}

fn copy(host: &str, direction: &str, path: &str, verbose: bool) -> Result<(), Error> {
    let store = store_url(host)?;
    let mut words = vec![
        "nix",
        "--extra-experimental-features",
        "nix-command",
        "copy",
        direction,
        &store,
    ];
    if direction == "--to" {
        words.push("--no-check-sigs");
    }
    words.extend(["--", path]);
    let options = SSH_OPTIONS.join(" ");
    let output = run(&words, Some(("NIX_SSHOPTS", &options)), &[], verbose)?;
    match output.status.success() {
        true => Ok(()),
        false => Err(Error::flops(
            "tool-failed",
            format!(
                "nix copy {direction} {store} {path} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ),
        )),
    }
}

fn run(
    words: &[&str],
    env: Option<(&str, &str)>,
    stdin: &[u8],
    verbose: bool,
) -> Result<Output, Error> {
    if verbose {
        let env = env.map(|(k, v)| format!("{k}='{v}' ")).unwrap_or_default();
        eprintln!("+ {env}{}", words.join(" "));
    }
    let failed = |e: std::io::Error| Error::flops("tool-failed", format!("{}: {e}", words[0]));
    let mut child = Command::new(words[0])
        .args(&words[1..])
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let mut input = child.stdin.take().expect("stdin is piped");
    match input.write_all(stdin) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => return Err(failed(e)),
        _ => drop(input),
    }
    child.wait_with_output().map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nixos-system-web1-26.11";
    const B: &str = "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1-27.05";
    const S: &str = "/nix/store/ssssssssssssssssssssssssssssssss-source";

    const R: &str = "1111111111111111111111111111111111111111";

    fn link(out: &str, source: Option<&str>) -> Link {
        Link {
            out: out.into(),
            source: source.map(String::from),
            revision: None,
        }
    }

    #[test]
    fn a_revision_is_a_commit_with_an_optional_dirty_suffix() {
        assert_eq!(revision(&format!("{R}\n")).as_deref(), Some(R));
        let dirty = format!("{R}-dirty");
        assert_eq!(revision(&format!("{dirty}\n")), Some(dirty));
        assert_eq!(revision(""), None);
        assert_eq!(revision("not a commit\n"), None);
        assert_eq!(revision("{\"rev\":1}"), None);
    }

    #[test]
    fn a_generation_line_carries_its_revision_after_a_placeholder_source() {
        let text = format!("4 {A} - {R}\n5 {B} {S} -\n");
        let parsed = generations(&text).unwrap();
        assert_eq!(parsed[0].link.source, None);
        assert_eq!(parsed[0].link.revision.as_deref(), Some(R));
        assert_eq!(parsed[1].link.source.as_deref(), Some(S));
        assert_eq!(parsed[1].link.revision, None);
    }

    #[test]
    fn the_current_and_booted_revisions_are_read_when_present() {
        let text = reply(&[
            ("current", &format!("{B}\n")),
            ("current-source", &format!("{S}\n")),
            ("current-revision", &format!("{R}\n")),
            ("booted", &format!("{A}\n")),
            ("booted-source", ""),
            ("profile", "system-10-link\n"),
            ("generations", ""),
            ("failed", ""),
            ("uid", "0\n"),
            ("listeners", ""),
        ]);
        let observation = parse(Class::Nixos, &text).unwrap();
        assert_eq!(observation.current.revision.as_deref(), Some(R));
        assert_eq!(observation.nixos.unwrap().booted.revision, None);
    }

    #[test]
    fn the_boot_parts_that_differ_from_the_booted_system_are_listed() {
        let text = reply(&[
            ("current", &format!("{B}\n")),
            ("current-source", ""),
            ("booted", &format!("{A}\n")),
            ("booted-source", ""),
            ("boot-parts", "kernel\ninitrd\n"),
            ("profile", ""),
            ("generations", ""),
            ("failed", ""),
            ("uid", "0\n"),
            ("listeners", ""),
        ]);
        let nixos = parse(Class::Nixos, &text).unwrap().nixos.unwrap();
        assert_eq!(
            nixos.boot_parts,
            Some(vec!["kernel".into(), "initrd".into()])
        );
    }

    #[test]
    fn the_connection_gives_up_after_three_seconds() {
        assert!(SSH_OPTIONS.contains(&"ConnectTimeout=3"));
    }

    #[test]
    fn a_target_host_cannot_change_the_store_url() {
        assert_eq!(
            store_url("root@web1.example").unwrap(),
            "ssh-ng://root@web1.example"
        );
        for host in [
            "root@web1/x",
            "web1?remote-store=x",
            "web1#x",
            "-oProxyCommand=x",
            "a b",
            "",
        ] {
            assert_eq!(store_url(host).unwrap_err().code, "usage", "{host}");
        }
    }

    #[test]
    fn readlink_gives_the_target_or_nothing() {
        assert_eq!(readlink(&format!("{A}\n")), Some(A.to_string()));
        assert_eq!(readlink(""), None);
        assert_eq!(readlink("\n"), None);
    }

    #[test]
    fn failed_units_are_the_first_column() {
        let plain = "\
nginx.service      loaded failed failed nginx
backup.timer       loaded failed failed Daily backup
";
        assert_eq!(failed_units(plain), ["nginx.service", "backup.timer"]);
        assert!(failed_units("").is_empty());
    }

    #[test]
    fn listeners_split_the_local_address_at_its_last_colon() {
        let text = "\
tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*
tcp LISTEN 0 64 10.0.0.1%wg0:8125 0.0.0.0:*
tcp LISTEN 0 128 [::]:22 [::]:*
tcp LISTEN 0 32 [::ffff:10.0.0.2]:6000 *:*
tcp LISTEN 0 16 *:8443 *:*
";
        let parsed = listener::ss(text, 0).unwrap();
        let found: Vec<(&str, u16)> = parsed
            .iter()
            .map(|l| (l.address.as_str(), l.port))
            .collect();
        assert_eq!(
            found,
            [
                ("0.0.0.0", 22),
                ("10.0.0.1%wg0", 8125),
                ("[::]", 22),
                ("[::ffff:10.0.0.2]", 6000),
                ("*", 8443),
            ]
        );
        assert!(listener::ss("tcp LISTEN 0 128 0.0.0.0:http 0.0.0.0:*\n", 0).is_err());
    }

    #[test]
    fn the_profile_names_its_generation() {
        assert_eq!(profile("system-41-link\n"), Some(41));
        assert_eq!(profile(""), None);
        assert_eq!(profile("/nix/store/x\n"), None);
    }

    #[test]
    fn generations_are_sorted_by_number_with_their_source() {
        let text = format!("10 {B} {S}\n9 {A} \n");
        assert_eq!(
            generations(&text).unwrap(),
            [
                Generation {
                    number: 9,
                    link: link(A, None)
                },
                Generation {
                    number: 10,
                    link: link(B, Some(S))
                },
            ]
        );
        assert!(generations(&format!("x {A} \n")).is_err());
    }

    fn reply(sections: &[(&str, &str)]) -> String {
        sections
            .iter()
            .map(|(name, body)| format!("@flops {name}\n{body}"))
            .collect()
    }

    #[test]
    fn a_nixos_reply_has_every_field() {
        let text = reply(&[
            ("current", &format!("{B}\n")),
            ("current-source", &format!("{S}\n")),
            ("booted", &format!("{A}\n")),
            ("booted-source", ""),
            ("profile", "system-10-link\n"),
            ("generations", &format!("9 {A} \n10 {B} {S}\n")),
            ("failed", "nginx.service loaded failed failed nginx\n"),
            ("uid", "0\n"),
            ("listeners", "tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*\n"),
        ]);
        let observation = parse(Class::Nixos, &text).unwrap();
        assert_eq!(observation.current, link(B, Some(S)));
        assert_eq!(observation.profile, Some(10));
        assert_eq!(observation.generations.len(), 2);
        let nixos = observation.nixos.unwrap();
        assert_eq!(nixos.booted, link(A, None));
        assert_eq!(observation.failed_units, ["nginx.service"]);
        assert_eq!(observation.listeners[0].port, 22);
    }

    #[test]
    fn a_darwin_reply_has_the_subset() {
        let text = reply(&[
            ("current", &format!("{B}\n")),
            ("current-source", ""),
            ("profile", "system-3-link\n"),
            ("generations", &format!("3 {B} \n")),
            ("failed", ""),
            ("listeners", ""),
        ]);
        let observation = parse(Class::Darwin, &text).unwrap();
        assert_eq!(observation.current, link(B, None));
        assert_eq!(observation.profile, Some(3));
        assert_eq!(observation.nixos, None);
    }

    #[test]
    fn a_reply_without_a_current_system_is_an_error() {
        let text = reply(&[("current", ""), ("profile", ""), ("generations", "")]);
        assert!(parse(Class::Darwin, &text).is_err());
        let text = reply(&[("current", &format!("{B}\n"))]);
        assert!(parse(Class::Nixos, &text).is_err());
    }
}
