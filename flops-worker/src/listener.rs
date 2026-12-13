use std::collections::BTreeMap;
use std::net::IpAddr;

use flops_protocol::{Listener, Owner, Protocol};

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

pub fn is_loopback(listener: &Listener) -> bool {
    matches!(listener.interface.as_deref(), Some("lo" | "lo0"))
        || address_parts(&listener.address)
            .0
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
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
                None
            } else {
                Some(users)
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
            owners: Some(vec![owner]),
        });
    }
    Ok(listeners)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listeners_split_the_local_address_at_its_last_colon() {
        let text = "\
tcp LISTEN 0 128 0.0.0.0:22 0.0.0.0:*
tcp LISTEN 0 64 10.0.0.1%wg0:8125 0.0.0.0:*
tcp LISTEN 0 128 [::]:22 [::]:*
tcp LISTEN 0 32 [::ffff:10.0.0.2]:6000 *:*
tcp LISTEN 0 16 *:8443 *:*
";
        let parsed = ss(text, 0).unwrap();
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
        assert!(ss("tcp LISTEN 0 128 0.0.0.0:http 0.0.0.0:*\n", 0).is_err());
    }
}
