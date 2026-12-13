use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::cli::Target;
use crate::output::Error;
use crate::reference::Selector;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Inventory<M> {
    pub machines: BTreeMap<String, M>,
    pub tags: BTreeMap<String, Tag>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    #[serde(flatten)]
    pub config: Configuration,
    #[serde(deserialize_with = "target_host")]
    pub target_host: String,
    #[serde(default, skip_serializing)]
    pub build_host: Option<String>,
}

impl Machine {
    pub fn build_host(&self) -> &str {
        self.build_host.as_deref().unwrap_or(&self.target_host)
    }
}

fn target_host<'de, D: serde::Deserializer<'de>>(data: D) -> Result<String, D::Error> {
    Option::<String>::deserialize(data)?.ok_or_else(|| {
        serde::de::Error::custom("expected an SSH destination for targetHost, got null")
    })
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Configuration {
    #[serde(skip_serializing)]
    pub attr_path: Vec<String>,
    pub system: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub class: Class,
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
    pub fn resolve<M>(&self, inventories: &[&Inventory<M>]) -> Result<BTreeSet<String>, Error> {
        match self {
            Target::All => select(inventories, &[]),
            Target::Hosts(selectors) => select(inventories, selectors),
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
                if !inventories
                    .iter()
                    .any(|inventory| inventory.machines.contains_key(&name))
                {
                    return Err(Error::usage(format!(
                        "no machine in the inventory matches hostname '{name}'. Specify HOST or use --all with status, diff, or plan"
                    )));
                }
                Ok(BTreeSet::from([name]))
            }
        }
    }

    pub fn one(&self, inventory: &Inventory<Machine>) -> Result<String, Error> {
        let mut names = self.resolve(&[inventory])?;
        if names.len() != 1 {
            return Err(Error::usage("select exactly one machine"));
        }
        Ok(names.pop_first().unwrap())
    }
}

pub fn select<M>(
    inventories: &[&Inventory<M>],
    selectors: &[Selector],
) -> Result<BTreeSet<String>, Error> {
    if selectors.is_empty() {
        return Ok(inventories
            .iter()
            .flat_map(|inventory| inventory.machines.keys().cloned())
            .collect());
    }
    let mut selected = BTreeSet::new();
    for selector in selectors {
        match selector {
            Selector::Machine(name) => {
                if !inventories
                    .iter()
                    .any(|inventory| inventory.machines.contains_key(name))
                {
                    return Err(Error::usage(format!(
                        "the inventory declares no machine '{name}'"
                    )));
                }
                selected.insert(name.clone());
            }
            Selector::Tag(tag) => {
                let tags: Vec<&Tag> = inventories
                    .iter()
                    .filter_map(|inventory| inventory.tags.get(tag))
                    .collect();
                if tags.is_empty() {
                    return Err(Error::usage(format!(
                        "the inventory declares no tag '@{tag}'"
                    )));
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

    fn inventory(json: &str) -> Inventory<Configuration> {
        serde_json::from_str(json).unwrap()
    }

    fn a() -> Inventory<Configuration> {
        inventory(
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

    fn b() -> Inventory<Configuration> {
        inventory(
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
    fn no_selector_selects_every_machine_of_every_inventory() {
        assert_eq!(
            select(&[&a(), &b()], &[]),
            Ok(names(&["laptop", "web1", "web2"]))
        );
    }

    #[test]
    fn a_tag_selects_its_machines_in_each_inventory() {
        let selectors = [Selector::Tag("server".into())];
        assert_eq!(
            select(&[&a(), &b()], &selectors),
            Ok(names(&["web1", "web2"]))
        );
    }

    #[test]
    fn a_tag_one_inventory_declares_is_known() {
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
