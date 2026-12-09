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
    pub host_key: String,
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

pub fn parse(out: &str, text: &str) -> Result<Reading, String> {
    let sections = Sections::new(text);
    let dry_activate = sections.get("dry-activate")?;
    if sections.has("dry-activate-failed") {
        return Err(format!(
            "switch-to-configuration dry-activate failed: {}",
            dry_activate.trim_end()
        ));
    }
    let host_key = (sections.get("host-key")?.split_whitespace())
        .find(|word| word.starts_with("SHA256:"))
        .ok_or("the reply has no SHA256 host key fingerprint")?;
    Ok(Reading {
        bindings: Bindings {
            host_key: host_key.to_string(),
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

pub fn script(out: &str) -> String {
    let root = quote(&gc_root(out));
    let switch = quote(&format!("{out}/bin/switch-to-configuration"));
    let out = quote(out);
    format!(
        r#"s() {{ printf '@flops %s\n' "$1"; }}
[ "$(id -u)" = 0 ] || {{ echo "flops plan needs root on the machine" >&2; exit 1; }}
s host-key; ssh-keygen -l -E sha256 -f /etc/ssh/ssh_host_ed25519_key.pub || exit 1
s current; readlink /run/current-system
s profile; readlink -f /nix/var/nix/profiles/system
s gc-root; mkdir -p {GC_ROOTS} && nix-store --realise {out} --add-root {root} || exit 1
s dry-activate; {switch} dry-activate 2>&1 || {{ status=$?; s dry-activate-failed; echo "$status"; }}
"#
    )
}

pub fn read(name: &str, machine: &Machine, out: &str, verbose: bool) -> Result<Reading, Error> {
    let text = machine::session(name, machine, &script(out), verbose)?;
    parse(out, &text).map_err(|e| Error::flops("tool-failed", format!("{name}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1";
    const CURRENT: &str = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nixos-system-web1";
    const KEY: &str = "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn reply(dry_activate: &str) -> String {
        format!(
            "@flops host-key\n256 {KEY} root@web1 (ED25519)\n\
             @flops current\n{CURRENT}\n\
             @flops profile\n{CURRENT}\n\
             @flops gc-root\n\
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
            &reply("would restart the following units: a.service\n"),
        )
        .unwrap();
        assert_eq!(
            reading.bindings,
            Bindings {
                host_key: KEY.into(),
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
    fn the_gc_root_is_named_by_the_target_path() {
        assert_eq!(
            gc_root(OUT),
            "/nix/var/nix/gcroots/flops/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1"
        );
    }

    #[test]
    fn a_machine_without_a_profile_binds_none() {
        let text = reply("").replace(&format!("@flops profile\n{CURRENT}\n"), "@flops profile\n");
        assert_eq!(parse(OUT, &text).unwrap().bindings.profile, None);
    }

    #[test]
    fn a_reply_without_a_host_key_or_with_a_failed_dry_activation_is_an_error() {
        let text = reply("").replace(&format!("256 {KEY} root@web1 (ED25519)\n"), "");
        assert!(parse(OUT, &text).unwrap_err().contains("host key"));
        let text = reply("activation script failed\n@flops dry-activate-failed\n1\n");
        let error = parse(OUT, &text).unwrap_err();
        assert!(error.contains("activation script failed"), "{error}");
    }

    #[test]
    fn the_script_realises_the_target_into_its_gc_root_before_the_dry_activation() {
        let script = script(OUT);
        let realise = script.find(&format!("--add-root '{}'", gc_root(OUT)));
        let dry = script.find(&format!("'{OUT}/bin/switch-to-configuration' dry-activate"));
        assert!(
            matches!((realise, dry), (Some(r), Some(d)) if r < d),
            "{script}"
        );
    }
}
