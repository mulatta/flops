use flops_protocol::{Owner, Protocol};
use serde::Serialize;

use crate::output::{Obtained, observed};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listener {
    pub protocol: Protocol,
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    pub port: u16,
    pub owners: Obtained<Vec<Owner>>,
}

impl From<flops_protocol::Listener> for Listener {
    fn from(listener: flops_protocol::Listener) -> Self {
        Self {
            protocol: listener.protocol,
            address: listener.address,
            interface: listener.interface,
            port: listener.port,
            owners: listener.owners.map_or_else(
                || Obtained::unknown("needs-root"),
                |owners| Obtained::Known(observed(owners)),
            ),
        }
    }
}
impl Listener {
    pub fn is_loopback(&self) -> bool {
        matches!(self.interface.as_deref(), Some("lo" | "lo0"))
            || self
                .address
                .trim_matches(['[', ']'])
                .split('%')
                .next()
                .and_then(|ip| ip.parse::<std::net::IpAddr>().ok())
                .is_some_and(|ip| ip.to_canonical().is_loopback())
    }
}
