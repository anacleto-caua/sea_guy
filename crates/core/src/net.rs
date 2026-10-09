//! Network interface checks for the VPN guard.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub addrs: Vec<String>,
}

/// Non-loopback interfaces that have at least one address, for the settings UI.
pub fn list_interfaces() -> Vec<Interface> {
    let mut out: Vec<Interface> = Vec::new();
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if i.is_loopback() {
            continue;
        }
        let addr = i.ip().to_string();
        match out.iter_mut().find(|x| x.name == i.name) {
            Some(x) => x.addrs.push(addr),
            None => out.push(Interface { name: i.name, addrs: vec![addr] }),
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// True if an interface with this name (case-insensitive) is up with an address.
pub fn interface_up(name: &str) -> bool {
    if_addrs::get_if_addrs()
        .map(|all| all.iter().any(|i| !i.is_loopback() && i.name.eq_ignore_ascii_case(name)))
        .unwrap_or(false)
}
