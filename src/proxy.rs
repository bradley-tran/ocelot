//! The proxy that all requests go through if the user has one, except for those to their own computer.

use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;

use reqwest::{NoProxy, Proxy};
use url::Url;

/// What the user can write into the settings.
const EXAMPLE: &str = "a proxy looks like socks5h://127.0.0.1:1080 or http://127.0.0.1:8080";

/// The one from the settings. It does not change while Ocelot runs, or some requests could go around it.
static CHOSEN: OnceLock<(Url, Proxy)> = OnceLock::new();

/// Reads the address of a proxy.
pub fn parse(address: &str) -> Result<(Url, Proxy), String> {
    let url = Url::parse(address).map_err(|_| EXAMPLE)?;
    let is_known = matches!(
        url.scheme(),
        "http" | "https" | "socks4" | "socks4a" | "socks5" | "socks5h"
    );
    let has_host = url.host_str().is_some_and(|host| !host.is_empty());
    if !is_known || !has_host || !matches!(url.path(), "" | "/") {
        return Err(EXAMPLE.into());
    }
    let own = "localhost, 127.0.0.0/8, ::1";
    let variables = ["NO_PROXY", "no_proxy"].iter();
    let others = variables.filter_map(|name| std::env::var(name).ok()).next();
    let direct = NoProxy::from_string(&format!("{own}, {}", others.unwrap_or_default()));
    let proxy = Proxy::all(address).map_err(|_| EXAMPLE)?;
    Ok((url, proxy.no_proxy(direct)))
}

/// Has everything go through a proxy from now on. This has to come before the first request.
pub fn choose(proxy: (Url, Proxy)) {
    // Whoever is second here has already used the first one.
    let _ = CHOSEN.set(proxy);
}

/// The one from the settings, which counts more than those that all programs know.
pub fn chosen() -> Option<Proxy> {
    CHOSEN.get().map(|(_, proxy)| proxy.clone())
}

/// All proxies that requests can go through.
fn all() -> Vec<Url> {
    const VARIABLES: [&str; 3] = ["http_proxy", "https_proxy", "all_proxy"];
    if let Some((url, _)) = CHOSEN.get() {
        return vec![url.clone()];
    }
    let names = VARIABLES
        .iter()
        .flat_map(|name| [name.to_string(), name.to_uppercase()]);
    let found = names.filter_map(|name| std::env::var(name).ok());
    found
        .filter_map(|address| from_variable(&address))
        .collect()
}

/// The first part of the address can be missing there.
fn from_variable(address: &str) -> Option<Url> {
    let start = if address.contains("://") {
        ""
    } else {
        "http://"
    };
    Url::parse(&format!("{start}{address}")).ok()
}

/// Whether there is a proxy at this name.
pub fn is_at_name(host: &str) -> bool {
    all().iter().any(|proxy| has_name(proxy, host))
}

fn has_name(proxy: &Url, host: &str) -> bool {
    let own = proxy.host_str();
    own.is_some_and(|own| own.eq_ignore_ascii_case(host))
}

/// Whether a connection that leads to this address can end at a proxy. If so, that says nothing about where the
/// server is.
pub fn is_at(address: SocketAddr) -> bool {
    all().iter().any(|proxy| may_have(proxy, address))
}

fn may_have(proxy: &Url, address: SocketAddr) -> bool {
    let is_socks = proxy.scheme().starts_with("socks");
    let usual = if is_socks { Some(1080) } else { None };
    if proxy.port_or_known_default().or(usual) != Some(address.port()) {
        return false;
    }
    let host = proxy.host_str().unwrap_or_default();
    match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(ip) => ip == address.ip(),
        // It would take too long to look up the name.
        Err(_) => true,
    }
}

/// The proxy that another program has to be told about, because it only knows those of all programs. Not all can
/// use the same ones.
pub fn for_player() -> Result<Option<String>, String> {
    tell_player(CHOSEN.get().map(|(url, _)| url), &all())
}

fn tell_player(chosen: Option<&Url>, all: &[Url]) -> Result<Option<String>, String> {
    if all.iter().any(|proxy| proxy.scheme() != "http") {
        // It would go around the proxy, and the server would learn where the user is.
        return Err("mpv can only use http:// proxies, so it would not go through yours".into());
    }
    Ok(chosen.map(Url::to_string))
}

#[cfg(test)]
mod tests;
