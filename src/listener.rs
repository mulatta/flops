use serde::Serialize;

use crate::output::{Obtained, observed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Tcp,
    Udp,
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
    pub port: u16,
    pub owners: Obtained<Vec<Owner>>,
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
            port,
            owners: Obtained::Known(observed(vec![owner])),
        });
    }
    Ok(listeners)
}
