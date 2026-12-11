use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::fleet::{Fleet, Machine};
use crate::output::Error;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrvDiff {
    #[serde(default)]
    pub a: String,
    #[serde(default)]
    pub b: String,
    pub equal: bool,
    pub changes: Vec<Change>,
    #[serde(default)]
    pub input_drvs: Vec<serde::de::IgnoredAny>,
}

#[derive(Debug, Deserialize)]
pub struct Change {
    pub what: String,
    pub a: Option<String>,
    pub b: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Condition {
    InputDerivations,
    SourceSwap,
    OtherParts,
    LinkLine,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Equal,
    EqualModuloSource,
    Different(Vec<Condition>),
}

impl Verdict {
    pub fn same_modulo_source(&self) -> bool {
        !matches!(self, Verdict::Different(_))
    }
}

pub fn verdict(diff: &DrvDiff) -> Verdict {
    if diff.equal {
        return Verdict::Equal;
    }
    let sources = diff.changes.iter().filter(|c| c.what == "input source");
    let old: Vec<&str> = sources.clone().filter_map(|c| c.a.as_deref()).collect();
    let new: Vec<&str> = sources.filter_map(|c| c.b.as_deref()).collect();
    let text = |what: &str| what == "env" || what == "structured attrs";
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    for (a, b) in diff
        .changes
        .iter()
        .filter(|c| text(&c.what))
        .flat_map(differing_values)
    {
        let (r, d) = changed_lines(&a, &b);
        removed.extend(r.into_iter().filter(|line| !is_revision(line)));
        added.extend(d.into_iter().filter(|line| !is_revision(line)));
    }
    let link = |source: Option<&&str>| {
        source.map(|s| format!("mkdir -p $out/flops && ln -s {s} $out/flops/source"))
    };

    let mut failed = Vec::new();
    let input_drv = |c: &Change| c.what == "input drv";
    if !diff.input_drvs.is_empty() || diff.changes.iter().any(input_drv) {
        failed.push(Condition::InputDerivations);
    }
    let swap = match (&old[..], &new[..]) {
        ([], []) => true,
        ([a], [b]) => a.ends_with("-source") && b.ends_with("-source"),
        _ => false,
    };
    if !swap {
        failed.push(Condition::SourceSwap);
    }
    if !diff
        .changes
        .iter()
        .all(|c| c.what == "input source" || input_drv(c) || text(&c.what))
    {
        failed.push(Condition::OtherParts);
    }
    let expected = |source: Option<&&str>| link(source).into_iter().collect::<Vec<_>>();
    if removed != expected(old.first()) || added != expected(new.first()) {
        failed.push(Condition::LinkLine);
    }
    match failed.is_empty() {
        true => Verdict::EqualModuloSource,
        false => Verdict::Different(failed),
    }
}

fn is_revision(line: &str) -> bool {
    line.strip_prefix("mkdir -p $out/flops && printf '%s\\n' ")
        .and_then(|rest| rest.strip_suffix(" > $out/flops/revision"))
        .map(|token| token.trim_matches('\''))
        .is_some_and(|rev| {
            !rev.is_empty()
                && rev
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        })
}

type Value = Option<serde_json::Value>;

fn differing_values(change: &Change) -> Vec<(Value, Value)> {
    let parse = |side: &Option<String>| -> Option<serde_json::Map<String, serde_json::Value>> {
        serde_json::from_str(side.as_deref()?).ok()
    };
    if change.what == "structured attrs"
        && let (Some(a), Some(b)) = (parse(&change.a), parse(&change.b))
    {
        let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        return keys
            .into_iter()
            .map(|k| (a.get(k).cloned(), b.get(k).cloned()))
            .filter(|(x, y)| x != y)
            .collect();
    }
    let string = |side: &Option<String>| side.clone().map(serde_json::Value::String);
    vec![(string(&change.a), string(&change.b))]
}

fn changed_lines(a: &Value, b: &Value) -> (Vec<String>, Vec<String>) {
    let lines = |v: &Value| -> Vec<String> {
        match v {
            Some(serde_json::Value::String(s)) => s.split('\n').map(String::from).collect(),
            other => vec![serde_json::to_string(other).expect("a JSON value serializes")],
        }
    };
    let mut removed = lines(a);
    let mut added = Vec::new();
    for line in lines(b) {
        match removed.iter().position(|old| *old == line) {
            Some(i) => {
                removed.remove(i);
            }
            None => added.push(line),
        }
    }
    (removed, added)
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    #[serde(default)]
    pub units: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub firewall: Firewall,
    #[serde(default)]
    pub vhosts: Vec<String>,
    #[serde(default)]
    pub state_dirs: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Firewall {
    #[serde(default)]
    pub enable: bool,
    #[serde(flatten)]
    pub ports: Ports,
    #[serde(default)]
    pub interfaces: BTreeMap<String, Ports>,
    #[serde(default)]
    pub trusted_interfaces: Vec<String>,
    #[serde(default)]
    pub unmodeled: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ports {
    #[serde(default)]
    pub tcp: Vec<u16>,
    #[serde(default)]
    pub udp: Vec<u16>,
    #[serde(default)]
    pub tcp_ranges: Vec<Range>,
    #[serde(default)]
    pub udp_ranges: Vec<Range>,
}

#[derive(Debug, Deserialize)]
pub struct Range {
    pub from: u16,
    pub to: u16,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Changes {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct UnitChanges {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Both<T> {
    pub from: T,
    pub to: T,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct FirewallChanges {
    pub enable: Both<bool>,
    pub opens: Vec<String>,
    pub closes: Vec<String>,
    pub unmodeled: Vec<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDiff {
    pub units: UnitChanges,
    pub firewall: FirewallChanges,
    pub vhosts: Changes,
    pub state_dirs: Changes,
}

pub fn units(from: &Model, to: &Model) -> UnitChanges {
    let only = |a: &Model, b: &Model| {
        (a.units.keys())
            .filter(|name| !b.units.contains_key(*name))
            .cloned()
            .collect()
    };
    UnitChanges {
        added: only(to, from),
        removed: only(from, to),
        changed: (from.units.iter())
            .filter(|(name, unit)| to.units.get(*name).is_some_and(|other| other != *unit))
            .map(|(name, _)| name.clone())
            .collect(),
    }
}

pub fn model(from: &Model, to: &Model) -> ModelDiff {
    let (open_before, open_after) = (open_ports(&from.firewall), open_ports(&to.firewall));
    let unmodeled: BTreeSet<&String> = (from.firewall.unmodeled.iter())
        .chain(&to.firewall.unmodeled)
        .collect();
    ModelDiff {
        units: units(from, to),
        firewall: FirewallChanges {
            enable: Both {
                from: from.firewall.enable,
                to: to.firewall.enable,
            },
            opens: open_after.difference(&open_before).cloned().collect(),
            closes: open_before.difference(&open_after).cloned().collect(),
            unmodeled: unmodeled.into_iter().cloned().collect(),
        },
        vhosts: changes(&from.vhosts, &to.vhosts),
        state_dirs: changes(&from.state_dirs, &to.state_dirs),
    }
}

fn open_ports(firewall: &Firewall) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let interfaces = firewall
        .interfaces
        .iter()
        .map(|(name, ports)| (format!("{name} "), ports));
    for (prefix, ports) in std::iter::once((String::new(), &firewall.ports)).chain(interfaces) {
        for (proto, singles, ranges) in [
            ("tcp", &ports.tcp, &ports.tcp_ranges),
            ("udp", &ports.udp, &ports.udp_ranges),
        ] {
            set.extend(singles.iter().map(|p| format!("{prefix}{proto}/{p}")));
            set.extend(
                ranges
                    .iter()
                    .map(|r| format!("{prefix}{proto}/{}-{}", r.from, r.to)),
            );
        }
    }
    set.extend(
        firewall
            .trusted_interfaces
            .iter()
            .map(|name| format!("{name} all")),
    );
    set
}

fn changes(from: &[String], to: &[String]) -> Changes {
    let (from, to): (BTreeSet<&String>, BTreeSet<&String>) =
        (from.iter().collect(), to.iter().collect());
    Changes {
        added: to.difference(&from).map(|s| s.to_string()).collect(),
        removed: from.difference(&to).map(|s| s.to_string()).collect(),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Impact<T> {
    pub changed: BTreeMap<String, T>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

pub fn impact<T>(
    from: &Fleet,
    to: &Fleet,
    selected: &BTreeSet<String>,
    mut compare: impl FnMut(&str, &Machine, &Machine) -> Result<Option<T>, Error>,
) -> Result<Impact<T>, Error> {
    let mut result = Impact {
        changed: BTreeMap::new(),
        added: Vec::new(),
        removed: Vec::new(),
    };
    for name in selected {
        match (from.machines.get(name), to.machines.get(name)) {
            (Some(a), Some(b)) => {
                if let Some(change) = compare(name, a, b)? {
                    result.changed.insert(name.clone(), change);
                }
            }
            (None, Some(_)) => result.added.push(name.clone()),
            (Some(_), None) => result.removed.push(name.clone()),
            (None, None) => {}
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(name: &str) -> DrvDiff {
        let path = format!(
            "{}/tests/fixtures/diff/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn model_fixture(name: &str) -> Model {
        let path = format!(
            "{}/tests/fixtures/model/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_source_swap_and_the_link_line_are_equal_modulo_source() {
        assert_eq!(verdict(&diff("source-only")), Verdict::EqualModuloSource);
    }

    #[test]
    fn the_link_line_inside_structured_attrs_is_equal_modulo_source() {
        assert_eq!(
            verdict(&diff("source-only-structured")),
            Verdict::EqualModuloSource
        );
    }

    #[test]
    fn the_revision_line_beside_the_link_line_is_equal_modulo_source() {
        assert_eq!(verdict(&diff("revision")), Verdict::EqualModuloSource);
    }

    #[test]
    fn an_added_revision_line_is_equal_modulo_source() {
        assert_eq!(verdict(&diff("revision-added")), Verdict::EqualModuloSource);
    }

    #[test]
    fn another_commit_without_a_source_link_is_equal_modulo_source() {
        assert_eq!(
            verdict(&diff("revision-unlinked")),
            Verdict::EqualModuloSource
        );
    }

    #[test]
    fn the_same_source_under_another_commit_is_equal_modulo_source() {
        assert_eq!(verdict(&diff("revision-only")), Verdict::EqualModuloSource);
    }

    #[test]
    fn another_line_beside_the_revision_line_is_a_real_change() {
        assert_eq!(
            verdict(&diff("revision-beside-other")),
            Verdict::Different(vec![Condition::LinkLine])
        );
    }

    #[test]
    fn identical_derivations_are_equal() {
        assert_eq!(verdict(&diff("equal")), Verdict::Equal);
    }

    #[test]
    fn another_use_of_the_source_is_a_real_change() {
        assert_eq!(
            verdict(&diff("banner")),
            Verdict::Different(vec![Condition::LinkLine])
        );
    }

    #[test]
    fn a_differing_input_derivation_is_a_real_change() {
        assert_eq!(
            verdict(&diff("input-drv")),
            Verdict::Different(vec![Condition::InputDerivations])
        );
    }

    #[test]
    fn an_added_input_derivation_is_a_differing_input_derivation() {
        assert_eq!(
            verdict(&diff("input-drv-added")),
            Verdict::Different(vec![Condition::InputDerivations])
        );
    }

    #[test]
    fn a_swapped_input_that_is_not_a_flake_source_is_a_real_change() {
        assert_eq!(
            verdict(&diff("other-swap")),
            Verdict::Different(vec![Condition::SourceSwap])
        );
    }

    #[test]
    fn a_differing_builder_argument_or_output_is_a_real_change() {
        for part in ["builder", "args", "output"] {
            assert_eq!(
                verdict(&diff(part)),
                Verdict::Different(vec![Condition::OtherParts]),
                "{part}"
            );
        }
    }

    #[test]
    fn a_second_input_source_is_a_real_change() {
        assert_eq!(
            verdict(&diff("two-sources")),
            Verdict::Different(vec![Condition::SourceSwap])
        );
    }

    #[test]
    fn the_model_difference_names_each_change() {
        let diff = model(&model_fixture("from"), &model_fixture("to"));
        let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            diff,
            ModelDiff {
                units: UnitChanges {
                    added: strings(&["new.service"]),
                    removed: strings(&["old.service"]),
                    changed: strings(&["telegraf.service"]),
                },
                firewall: FirewallChanges {
                    enable: Both {
                        from: true,
                        to: true
                    },
                    opens: strings(&["tcp/443", "tcp/8000-8100", "wg1 all"]),
                    closes: strings(&["tcp/80", "udp/60000-61000", "wg0 all", "wg0 tcp/9100"]),
                    unmodeled: strings(&["networking.firewall.extraInputRules"]),
                },
                vhosts: Changes {
                    added: strings(&["c.example"]),
                    removed: strings(&["b.example"]),
                },
                state_dirs: Changes {
                    added: strings(&["/var/lib/new"]),
                    removed: vec![],
                },
            }
        );
    }

    #[test]
    fn a_darwin_model_is_empty_except_its_class() {
        let darwin = model_fixture("darwin");
        let diff = model(&darwin, &darwin);
        assert_eq!(diff.units, UnitChanges::default());
        assert!(diff.firewall.opens.is_empty() && diff.firewall.closes.is_empty());
    }

    fn fleet(machines: &[(&str, &str)]) -> Fleet {
        let machines = machines
            .iter()
            .map(|(name, attr)| {
                let path = serde_json::json!(["nixosConfigurations", attr]);
                (
                    name.to_string(),
                    serde_json::json!({ "attrPath": path, "class": "nixos" }),
                )
            })
            .collect::<serde_json::Map<_, _>>();
        serde_json::from_value(serde_json::json!({ "machines": machines, "tags": {} })).unwrap()
    }

    #[test]
    fn impact_reports_added_removed_and_moved_machines() {
        let from = fleet(&[("web1", "web1"), ("old", "old"), ("moved", "moved")]);
        let to = fleet(&[("web1", "web1"), ("new", "new"), ("moved", "elsewhere")]);
        let selected = ["web1", "old", "new", "moved"].map(String::from).into();
        let mut compared = Vec::new();
        let result = impact(&from, &to, &selected, |name, a, b| {
            compared.push((
                name.to_string(),
                a.attr_path[1].clone(),
                b.attr_path[1].clone(),
            ));
            Ok((name == "moved").then_some(()))
        })
        .unwrap();
        assert_eq!(
            result,
            Impact {
                changed: [("moved".to_string(), ())].into(),
                added: vec!["new".to_string()],
                removed: vec!["old".to_string()],
            }
        );
        compared.sort();
        assert_eq!(
            compared,
            [("moved", "moved", "elsewhere"), ("web1", "web1", "web1")].map(|(n, a, b)| (
                n.to_string(),
                a.to_string(),
                b.to_string()
            ))
        );
    }

    #[test]
    fn impact_skips_machines_outside_the_selection() {
        let from = fleet(&[("web1", "web1"), ("old", "old")]);
        let to = fleet(&[("web1", "web1"), ("new", "new")]);
        let selected = ["web1"].map(String::from).into();
        let result = impact(&from, &to, &selected, |_, _, _| Ok(Some(()))).unwrap();
        assert_eq!(result.changed.keys().collect::<Vec<_>>(), ["web1"]);
        assert!(result.added.is_empty() && result.removed.is_empty());
    }

    #[test]
    fn impact_stops_at_the_first_error() {
        let fleet = fleet(&[("web1", "web1")]);
        let selected = ["web1"].map(String::from).into();
        let error = impact::<()>(&fleet, &fleet, &selected, |_, _, _| {
            Err(Error::usage("boom"))
        });
        assert_eq!(error.unwrap_err().message, "boom");
    }
}
