use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;

use serde::Serialize;

use crate::output::{Obtained, observed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Tcp,
    Udp,
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Owner {
    pub name: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listener {
    pub protocol: Protocol,
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    pub port: u16,
    pub owners: Obtained<Vec<Owner>>,
}

fn address_parts(address: &str) -> (&str, Option<&str>) {
    let (ip, interface) = address
        .split_once('%')
        .map_or((address, None), |(ip, interface)| {
            (ip, Some(interface.trim_end_matches(']')))
        });
    (ip.trim_matches(['[', ']']), interface)
}

pub fn name_interfaces(listeners: &mut [Listener], text: &str) {
    let mut interfaces = BTreeMap::new();
    for line in text.lines() {
        let Some((interface, address)) = line.split_once(' ') else {
            continue;
        };
        let address = address
            .split_once('/')
            .map_or(address, |(address, _)| address);
        let Ok(ip) = address_parts(address).0.parse::<IpAddr>() else {
            continue;
        };
        let name = interface
            .split_once('@')
            .map_or(interface, |(name, _)| name);
        let entry = interfaces.entry(ip.to_canonical()).or_insert(Some(name));
        if *entry != Some(name) {
            *entry = None;
        }
    }
    for listener in listeners {
        let (address, interface) = address_parts(&listener.address);
        listener.interface = interface
            .or_else(|| {
                let ip = address.parse::<IpAddr>().ok()?.to_canonical();
                interfaces.get(&ip).copied().flatten()
            })
            .map(String::from);
    }
}

impl Listener {
    pub fn reachable_scope(&self) -> Option<&str> {
        let address = address_parts(&self.address).0;
        let ip = address.parse::<IpAddr>().ok().map(|ip| ip.to_canonical());
        match self.interface.as_deref() {
            Some("lo" | "lo0") => None,
            _ if ip.is_some_and(|ip| ip.is_loopback()) => None,
            Some(interface) => Some(interface),
            None if address == "*" || ip.is_some_and(|ip| ip.is_unspecified()) => Some("all"),
            None => Some(address),
        }
    }
}

fn endpoint(local: &str) -> Option<(String, u16)> {
    let (address, port) = local.rsplit_once(':')?;
    Some((address.to_string(), port.parse().ok()?))
}

fn ss_owners(users: &str) -> Option<Vec<Owner>> {
    users
        .strip_prefix("((")?
        .strip_suffix("))")?
        .split("),(")
        .map(|entry| {
            let (name, fields) = entry.strip_prefix('"')?.rsplit_once("\",pid=")?;
            let (pid, _) = fields.split_once(',')?;
            Some(Owner {
                name: name.into(),
                pid: pid.parse().ok()?,
            })
        })
        .collect()
}

pub fn ss(text: &str, uid: u32) -> Result<Vec<Listener>, String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let invalid = || format!("unexpected ss line '{line}'");
            let (socket, users) = match line.split_once("users:") {
                Some((socket, users)) => (socket, ss_owners(users.trim()).ok_or_else(invalid)?),
                None => (line, Vec::new()),
            };
            let mut words = socket.split_whitespace();
            let protocol = match words.next() {
                Some("tcp") => Protocol::Tcp,
                Some("udp") => Protocol::Udp,
                _ => return Err(invalid()),
            };
            let (address, port) = words.nth(3).and_then(endpoint).ok_or_else(invalid)?;
            let owners = if users.is_empty() && uid != 0 {
                Obtained::unknown("needs-root")
            } else {
                Obtained::Known(observed(users))
            };
            Ok(Listener {
                protocol,
                address,
                interface: None,
                port,
                owners,
            })
        })
        .collect()
}

pub fn lsof(text: &str) -> Result<Vec<Listener>, String> {
    let mut listeners = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let invalid = || format!("unexpected lsof line '{line}'");
        let mut fields = line.split_whitespace();
        let name = fields.next().ok_or_else(invalid)?;
        let pid = fields.next().ok_or_else(invalid)?;
        if (name, pid) == ("COMMAND", "PID") {
            continue;
        }
        let protocol = match fields.nth(5) {
            Some("TCP") => Protocol::Tcp,
            Some("UDP") => Protocol::Udp,
            _ => return Err(invalid()),
        };
        let local = fields.next().ok_or_else(invalid)?;
        if protocol == Protocol::Udp && (local.contains("->") || local.ends_with(":*")) {
            continue;
        }
        let (address, port) = endpoint(local).ok_or_else(invalid)?;
        let owner = Owner {
            name: name.into(),
            pid: pid.parse().map_err(|_| invalid())?,
        };
        listeners.push(Listener {
            protocol,
            address,
            interface: None,
            port,
            owners: Obtained::Known(observed(vec![owner])),
        });
    }
    Ok(listeners)
}
