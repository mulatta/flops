use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::cli::Target;
use crate::output::Error;
use crate::reference::Selector;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Fleet {
    pub machines: BTreeMap<String, Machine>,
    pub tags: BTreeMap<String, Tag>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    #[serde(skip_serializing)]
    pub attr_path: Vec<String>,
    pub system: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub class: Class,
    pub target_host: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Nixos,
    Darwin,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Tag {
    pub machines: Vec<String>,
}

impl Target {
    pub fn resolve(&self, fleets: &[&Fleet]) -> Result<BTreeSet<String>, Error> {
        match self {
            Target::All => select(fleets, &[]),
            Target::Hosts(selectors) => select(fleets, selectors),
            Target::Here => {
                let output = std::process::Command::new("uname")
                    .arg("-n")
                    .output()
                    .map_err(|e| {
                        Error::flops("tool-failed", format!("cannot read hostname: {e}"))
                    })?;
                if !output.status.success() {
                    return Err(Error::flops("tool-failed", "uname -n failed"));
                }
                let name = String::from_utf8_lossy(&output.stdout)
                    .trim_end()
                    .to_string();
                if !fleets
                    .iter()
                    .any(|fleet| fleet.machines.contains_key(&name))
                {
                    return Err(Error::usage(format!(
                        "no fleet machine matches hostname '{name}'; specify HOST or use --all for fleet commands"
                    )));
                }
                Ok(BTreeSet::from([name]))
            }
        }
    }

    pub fn one(&self, fleet: &Fleet) -> Result<String, Error> {
        let mut names = self.resolve(&[fleet])?;
        if names.len() != 1 {
            return Err(Error::usage("select exactly one machine"));
        }
        Ok(names.pop_first().unwrap())
    }
}

pub fn select(fleets: &[&Fleet], selectors: &[Selector]) -> Result<BTreeSet<String>, Error> {
    if selectors.is_empty() {
        return Ok(fleets
            .iter()
            .flat_map(|fleet| fleet.machines.keys().cloned())
            .collect());
    }
    let mut selected = BTreeSet::new();
    for selector in selectors {
        match selector {
            Selector::Machine(name) => {
                if !fleets.iter().any(|fleet| fleet.machines.contains_key(name)) {
                    return Err(Error::usage(format!(
                        "the fleet declares no machine '{name}'"
                    )));
                }
                selected.insert(name.clone());
            }
            Selector::Tag(tag) => {
                let tags: Vec<&Tag> = fleets
                    .iter()
                    .filter_map(|fleet| fleet.tags.get(tag))
                    .collect();
                if tags.is_empty() {
                    return Err(Error::usage(format!("the fleet declares no tag '@{tag}'")));
                }
                selected.extend(tags.iter().flat_map(|t| t.machines.iter().cloned()));
            }
        }
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fleet(json: &str) -> Fleet {
        serde_json::from_str(json).unwrap()
    }

    fn a() -> Fleet {
        fleet(
            r#"{
              "machines": {
                "web1": { "attrPath": ["nixosConfigurations", "web1"], "class": "nixos" },
                "laptop": { "attrPath": ["darwinConfigurations", "laptop"], "class": "darwin" }
              },
              "tags": {
                "all": { "machines": ["laptop", "web1"] },
                "server": { "machines": ["web1"] }
              }
            }"#,
        )
    }

    fn b() -> Fleet {
        fleet(
            r#"{
              "machines": {
                "web2": { "attrPath": ["nixosConfigurations", "web2"], "class": "nixos" }
              },
              "tags": {
                "all": { "machines": ["web2"] },
                "server": { "machines": ["web2"] },
                "db": { "machines": [] }
              }
            }"#,
        )
    }

    fn names(list: &[&str]) -> BTreeSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_selector_selects_every_machine_of_every_fleet() {
        assert_eq!(
            select(&[&a(), &b()], &[]),
            Ok(names(&["laptop", "web1", "web2"]))
        );
    }

    #[test]
    fn a_tag_selects_its_machines_in_each_fleet() {
        let selectors = [Selector::Tag("server".into())];
        assert_eq!(
            select(&[&a(), &b()], &selectors),
            Ok(names(&["web1", "web2"]))
        );
    }

    #[test]
    fn a_tag_one_fleet_declares_is_known() {
        let selectors = [Selector::Tag("db".into())];
        assert_eq!(select(&[&a(), &b()], &selectors), Ok(names(&[])));
    }

    #[test]
    fn an_unknown_tag_is_a_usage_error() {
        let error = select(&[&a(), &b()], &[Selector::Tag("typo".into())]).unwrap_err();
        assert_eq!((error.code.as_str(), error.exit_code()), ("usage", 2));
    }

    #[test]
    fn an_unknown_machine_is_a_usage_error() {
        let error = select(&[&a()], &[Selector::Machine("web2".into())]).unwrap_err();
        assert_eq!((error.code.as_str(), error.exit_code()), ("usage", 2));
    }
}
