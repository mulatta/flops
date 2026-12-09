use serde::Serialize;

use crate::fleet::Machine;
use crate::machine::{self, Sections};
use crate::output::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Switch,
    Boot,
    Test,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bindings {
    pub host_key: Option<String>,
    pub current: String,
    pub profile: Option<String>,
    pub gc_root: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Prediction {
    pub stop: Vec<String>,
    pub restart: Vec<String>,
    pub reload: Vec<String>,
    pub start: Vec<String>,
    pub other: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    pub bindings: Bindings,
    pub predict: Prediction,
}

const GC_ROOTS: &str = "/nix/var/nix/gcroots/flops";

pub fn gc_root(out: &str) -> String {
    let name = out.rsplit('/').next().unwrap_or(out);
    format!("{GC_ROOTS}/{name}")
}

pub fn predict(text: &str) -> Prediction {
    let mut prediction = Prediction::default();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let units = |verb: &str| {
            line.strip_prefix("would ")?
                .strip_prefix(verb)?
                .strip_prefix(" the following units: ")
        };
        let list = [
            (units("stop"), &mut prediction.stop),
            (units("restart"), &mut prediction.restart),
            (units("reload"), &mut prediction.reload),
            (units("start"), &mut prediction.start),
        ]
        .into_iter()
        .find_map(|(units, list)| Some((units?, list)));
        match list {
            Some((units, list)) => list.extend(units.split(", ").map(String::from)),
            None => prediction.other.push(line.to_string()),
        }
    }
    prediction
}

pub fn host_key(stderr: &str) -> Option<String> {
    stderr
        .lines()
        .filter_map(|line| {
            (line.strip_prefix("debug1: Server host key: "))
                .or_else(|| line.strip_prefix("debug1: Server host certificate: "))
        })
        .filter_map(|line| line.split_whitespace().find(|w| w.starts_with("SHA256:")))
        .next_back()
        .map(|word| word.trim_end_matches(',').to_string())
}

pub fn parse(out: &str, host_key: Option<String>, text: &str) -> Result<Reading, String> {
    let (head, dry_activate) = text
        .split_once("\n@flops dry-activate\n")
        .ok_or("the reply has no dry-activate section")?;
    let sections = Sections::new(head);
    let status = sections.get("dry-activate-status")?.trim();
    if status != "0" {
        return Err(format!(
            "switch-to-configuration dry-activate exited with {status}: {}",
            dry_activate.trim_end()
        ));
    }
    Ok(Reading {
        bindings: Bindings {
            host_key,
            current: machine::readlink(sections.get("current")?).ok_or("current has no target")?,
            profile: machine::readlink(sections.get("profile")?),
            gc_root: gc_root(out),
        },
        predict: predict(dry_activate),
    })
}

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

pub fn script(out: &str, current: &str) -> String {
    let root = quote(&gc_root(out));
    let switch = quote(&format!("{out}/bin/switch-to-configuration"));
    let (out, current) = (quote(out), quote(current));
    format!(
        r#"s() {{ printf '@flops %s\n' "$1"; }}
[ "$(id -u)" = 0 ] || {{ echo "flops plan needs root on the machine" >&2; exit 1; }}
s current; current=$(readlink /run/current-system); echo "$current"
[ "$current" = {current} ] || exit 0
s profile; readlink -e /nix/var/nix/profiles/system
kept=; [ -L {root} ] && kept=1
s gc-root; mkdir -p {GC_ROOTS} && nix-store --realise {out} --add-root {root} || exit 1
output=$({switch} dry-activate 2>&1); status=$?
[ "$status" = 0 ] || [ -n "$kept" ] || rm -f {root}
s dry-activate-status; echo "$status"
s dry-activate; printf '%s\n' "$output"
"#
    )
}

pub fn read(
    name: &str,
    machine: &Machine,
    out: &str,
    current: &str,
    verbose: bool,
) -> Result<Reading, Error> {
    let failed = |message: String| Error::flops("tool-failed", format!("{name}: {message}"));
    if !crate::reference::in_store(out) {
        return Err(failed(format!("the target {out} is not a store path")));
    }
    let options = ["-v", "-o", "ControlPath=none"];
    let reply = machine::session(name, machine, &options, &script(out, current), verbose)?;
    let head = (reply.stdout.split_once("\n@flops dry-activate\n"))
        .map_or(reply.stdout.as_str(), |(head, _)| head);
    let now = Sections::new(head)
        .get("current")
        .map(machine::readlink)
        .map_err(failed)?;
    if now.as_deref() != Some(current) {
        return Err(Error::flops(
            "binding-changed",
            format!(
                "{name}: current changed from {current} to {} while flops planned",
                now.unwrap_or_default()
            ),
        ));
    }
    let host_key = match (&machine.target_host, host_key(&reply.stderr)) {
        (Some(host), None) => {
            return Err(failed(format!(
                "ssh -v reported no host key fingerprint for {host}"
            )));
        }
        (_, key) => key,
    };
    parse(out, host_key, &reply.stdout).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1";
    const CURRENT: &str = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nixos-system-web1";
    const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn reply(dry_activate: &str) -> String {
        format!(
            "@flops current\n{CURRENT}\n\
             @flops profile\n{CURRENT}\n\
             @flops gc-root\n\
             @flops dry-activate-status\n0\n\
             @flops dry-activate\n{dry_activate}"
        )
    }

    #[test]
    fn the_parser_puts_lines_that_are_not_unit_lists_in_other() {
        let text = "\
would stop the following units: b.service
would NOT stop the following changed units: c.service
would activate the configuration...
setting up /etc...
would restart systemd
would reload the following units: d.service
would restart the following units: a.service, e.service
would start the following units: f.service
would stop the following user units: g.service

";
        assert_eq!(
            predict(text),
            Prediction {
                stop: vec!["b.service".into()],
                restart: vec!["a.service".into(), "e.service".into()],
                reload: vec!["d.service".into()],
                start: vec!["f.service".into()],
                other: vec![
                    "would NOT stop the following changed units: c.service".into(),
                    "would activate the configuration...".into(),
                    "setting up /etc...".into(),
                    "would restart systemd".into(),
                    "would stop the following user units: g.service".into(),
                ],
            }
        );
    }

    #[test]
    fn a_reading_binds_the_host_key_current_profile_and_gc_root() {
        let reading = parse(
            OUT,
            Some(KEY.into()),
            &reply("would restart the following units: a.service\n"),
        )
        .unwrap();
        assert_eq!(
            reading.bindings,
            Bindings {
                host_key: Some(KEY.into()),
                current: CURRENT.into(),
                profile: Some(CURRENT.into()),
                gc_root:
                    "/nix/var/nix/gcroots/flops/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1"
                        .into(),
            }
        );
        assert_eq!(reading.predict.restart, ["a.service"]);
    }

    #[test]
    fn dry_activate_output_that_looks_like_a_section_stays_in_other() {
        let text = reply("@flops profile\nsetting up /etc...\n");
        let reading = parse(OUT, None, &text).unwrap();
        assert_eq!(
            reading.predict.other,
            ["@flops profile", "setting up /etc..."]
        );
        assert_eq!(reading.bindings.profile, Some(CURRENT.into()));
    }

    #[test]
    fn the_gc_root_is_named_by_the_target_path() {
        assert_eq!(
            gc_root(OUT),
            "/nix/var/nix/gcroots/flops/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1"
        );
    }

    #[test]
    fn a_machine_without_a_profile_binds_none() {
        let text = reply("").replace(&format!("@flops profile\n{CURRENT}\n"), "@flops profile\n");
        assert_eq!(parse(OUT, None, &text).unwrap().bindings.profile, None);
    }

    #[test]
    fn the_host_key_is_the_one_ssh_verified() {
        let key = |stderr: &str| host_key(stderr);
        assert_eq!(
            key(&format!(
                "debug1: kex: algorithm: x\ndebug1: Server host key: ssh-ed25519 {KEY}\n"
            )),
            Some(KEY.into())
        );
        assert_eq!(
            key(&format!(
                "debug1: Server host certificate: ssh-ed25519-cert-v01@openssh.com {KEY}, serial 0 ID \"web1\" CA ssh-ed25519 SHA256:BBBB valid forever\n"
            )),
            Some(KEY.into())
        );
        assert_eq!(key("debug1: Connecting to web1 port 22.\n"), None);
        let jump = "debug1: Server host key: ssh-ed25519 SHA256:JUMP\n";
        assert_eq!(
            key(&format!(
                "{jump}debug1: Server host key: ssh-ed25519 {KEY}\n"
            )),
            Some(KEY.into())
        );
    }

    #[test]
    fn a_failed_dry_activation_is_an_error_with_its_output() {
        let text = reply("activation script failed\n")
            .replace("dry-activate-status\n0\n", "dry-activate-status\n1\n");
        let error = parse(OUT, None, &text).unwrap_err();
        assert!(error.contains("activation script failed"), "{error}");
    }

    #[test]
    fn the_script_realises_the_target_into_its_gc_root_before_the_dry_activation() {
        let script = script(OUT, CURRENT);
        let realise = script.find(&format!("--add-root '{}'", gc_root(OUT)));
        let dry = script.find(&format!("'{OUT}/bin/switch-to-configuration' dry-activate"));
        assert!(
            matches!((realise, dry), (Some(r), Some(d)) if r < d),
            "{script}"
        );
    }
}
