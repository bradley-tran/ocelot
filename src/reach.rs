//! Tells the user's own computer and network from the internet.
//!
//! Routers and programs there often trust everyone who can reach them, so pages on the internet must
//! not be able to.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use url::{Host, Url};

/// The reason why a request did not go to the user's own network.
#[derive(Debug)]
pub struct OwnNetwork;

impl fmt::Display for OwnNetwork {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("pages on the internet cannot reach your own network")
    }
}

impl std::error::Error for OwnNetwork {}

impl OwnNetwork {
    pub fn is_reason_for(error: &reqwest::Error) -> bool {
        let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(error);
        while let Some(error) = cause {
            if error.is::<Self>() {
                return true;
            }
            cause = error.source();
        }
        false
    }
}

/// Whether an address obviously leads to the user's own computer or network. [`Internet`] finds
/// the ones that only look like they do not.
pub fn is_local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(Host::Ipv4(ip)) => is_local_ip(ip.into()),
        Some(Host::Ipv6(ip)) => is_local_ip(ip.into()),
        None => true,
    }
}

pub fn is_local_ip(ip: IpAddr) -> bool {
    let is_local_v4 = |ip: Ipv4Addr| {
        let [a, b, ..] = ip.octets();
        ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
            || ip.is_broadcast()
            || ip.is_multicast()
            || a == 0
            // Shared by the customers of a provider, and by the computers of some private networks.
            || (a == 100 && b & 0b1100_0000 == 64)
    };
    match ip {
        IpAddr::V4(ip) => is_local_v4(ip),
        IpAddr::V6(ip) => {
            // Several kinds of addresses have an older one inside.
            let inner = match ip.segments() {
                [0, 0, 0, 0, 0, 0 | 0xffff, a, b] | [0x64, 0xff9b, 0, 0, 0, 0, a, b]
                    if ip != Ipv6Addr::LOCALHOST =>
                {
                    Some(Ipv4Addr::from(u32::from(a) << 16 | u32::from(b)))
                }
                _ => None,
            };
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || inner.is_some_and(is_local_v4)
        }
    }
}

/// Looks up the addresses of servers, but refuses the ones in the user's own network. Anybody can
/// give a name to those.
pub struct Internet;

impl Resolve for Internet {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str();
            let found = tokio::net::lookup_host((host, 0)).await?;
            let is_proxy = is_proxy(host);
            let found: Vec<SocketAddr> = found
                .filter(|address| is_proxy || !is_local_ip(address.ip()))
                .collect();
            if found.is_empty() {
                return Err(OwnNetwork.into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// Whether the user has set up a proxy there, which everything has to go through.
fn is_proxy(host: &str) -> bool {
    const VARIABLES: [&str; 3] = ["http_proxy", "https_proxy", "all_proxy"];
    // Pages cannot ask for this name, so it can only be one.
    host == "localhost"
        || VARIABLES
            .iter()
            .flat_map(|name| [std::env::var(name), std::env::var(name.to_uppercase())])
            .flatten()
            .any(|proxy| leads_to(&proxy, host))
}

/// Whether the address of a proxy, which can lack its first part, has this host.
fn leads_to(proxy: &str, host: &str) -> bool {
    let start = if proxy.contains("://") { "" } else { "http://" };
    let proxy = Url::parse(&format!("{start}{proxy}"));
    proxy.is_ok_and(|proxy| proxy.host_str() == Some(host))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{Client, Jar};

    #[test]
    fn local_names_are_found_out_when_they_are_looked_up() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let look_up = |name: &str| runtime.block_on(Internet.resolve(name.parse().unwrap()));
        assert!(look_up("ip6-localhost").is_err());
        assert!(look_up("localhost").is_ok());
    }

    #[test]
    fn proxies_are_recognized() {
        for proxy in [
            "http://proxy.lan:3128",
            "proxy.lan:3128",
            "socks5://me:x@proxy.lan",
        ] {
            assert!(leads_to(proxy, "proxy.lan"), "{proxy}");
            assert!(!leads_to(proxy, "router.lan"), "{proxy}");
        }
        assert!(!leads_to("", "proxy.lan"));
    }

    #[test]
    fn the_user_can_go_where_pages_cannot() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let client = Client::new(Jar::default()).unwrap();
        // Nothing listens there, but that is only known to who may try.
        let url = Url::parse("http://ip6-localhost:1/").unwrap();
        let is_refused = |may_be_local| {
            let request = reqwest::Request::new(reqwest::Method::GET, url.clone());
            let result = runtime.block_on(client.send(request, may_be_local));
            OwnNetwork::is_reason_for(&result.unwrap_err())
        };
        assert!(is_refused(false));
        assert!(!is_refused(true));
    }

    #[test]
    fn local_addresses_are_recognized() {
        let is_local = |ip: &str| is_local_ip(ip.parse().unwrap());
        for ip in [
            "127.0.0.1",
            "127.9.9.9",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::7f00:1",
            "64:ff9b::a00:1",
        ] {
            assert!(is_local(ip), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "172.32.0.1",
            "192.169.0.1",
            "100.128.0.1",
            "93.184.216.34",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
            "64:ff9b::101:101",
        ] {
            assert!(!is_local(ip), "{ip}");
        }
    }
}
