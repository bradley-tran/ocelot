use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::mpsc::{self, Receiver};

use blitz_traits::net::Request;
use tokio::runtime::Runtime;

use super::*;
use crate::blocker::Blocker;
use crate::cache::Cache;
use crate::net::{Client, Jar};
use crate::policy::{Asker, Gate};
use crate::reach::OwnNetwork;
use crate::storage::Sites;
use crate::tests::serve_with;
use crate::wire::{Credentials, Fetch, Kind, Purpose, Reuse};

#[test]
fn proxies_are_recognized() {
    let from = |address| from_variable(address).unwrap();
    for proxy in [
        "http://proxy.lan:3128",
        "Proxy.lan:3128",
        "socks5://me:x@proxy.lan:3128",
    ] {
        assert!(has_name(&from(proxy), "proxy.lan"), "{proxy}");
        assert!(!has_name(&from(proxy), "router.lan"), "{proxy}");
        assert!(may_have(&from(proxy), "192.168.1.2:3128".parse().unwrap()));
        assert!(!may_have(&from(proxy), "192.168.1.2:80".parse().unwrap()));
    }
    assert!(from_variable("").is_none());
    for (proxy, address, expected) in [
        ("socks5h://127.0.0.1", "127.0.0.1:1080", true),
        ("socks5h://127.0.0.1:9050", "127.0.0.1:9050", true),
        ("socks5h://127.0.0.1:9050", "127.0.0.2:9050", false),
        ("socks5h://[::1]:9050", "[::1]:9050", true),
        ("http://10.0.0.1", "10.0.0.1:80", true),
        ("http://10.0.0.1:8080", "10.0.0.1:80", false),
    ] {
        let is_there = may_have(&from(proxy), address.parse().unwrap());
        assert_eq!(is_there, expected, "{proxy} {address}");
    }
}

#[test]
fn only_proxies_are_accepted() {
    for address in [
        "socks5h://127.0.0.1:9050",
        "http://me:x@proxy.lan:3128/",
        "socks4://[::1]",
    ] {
        assert!(parse(address).is_ok(), "{address}");
    }
    for address in [
        "",
        "127.0.0.1:9050",
        "proxy.lan",
        "ftp://a",
        "socks5h://",
        "http://a/b",
    ] {
        assert_eq!(parse(address).unwrap_err(), EXAMPLE, "{address}");
    }
}

#[test]
fn the_player_does_not_go_around_a_proxy() {
    let url = |address: &str| Url::parse(address).unwrap();
    let (http, socks) = (url("http://a.test:80"), url("socks5h://a.test"));
    let tell = |chosen: Option<&Url>, all: &[Url]| tell_player(chosen, all);
    assert_eq!(tell(None, &[]), Ok(None));
    // It knows these itself.
    assert_eq!(tell(None, std::slice::from_ref(&http)), Ok(None));
    let told = tell(Some(&http), std::slice::from_ref(&http));
    assert_eq!(told, Ok(Some("http://a.test/".into())));
    assert!(tell(Some(&socks), std::slice::from_ref(&socks)).is_err());
    assert!(tell(None, &[http, socks]).is_err());
}

/// A SOCKS proxy that leads to the same server from everywhere. Wants a login, and tells where it was asked to go.
fn serve_socks(server: Url) -> (u16, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, asked) = mpsc::channel();
    let read = |stream: &mut TcpStream, count: usize| {
        let mut bytes = vec![0; count];
        stream.read_exact(&mut bytes).unwrap();
        bytes
    };
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let count = read(&mut client, 2)[1];
            assert!(read(&mut client, count.into()).contains(&2));
            client.write_all(&[5, 2]).unwrap();
            for expected in ["me", "secret"] {
                // Before the name comes the version of this.
                let start = if expected == "me" { 2 } else { 1 };
                let length = *read(&mut client, start).last().unwrap();
                assert_eq!(read(&mut client, length.into()), expected.as_bytes());
            }
            client.write_all(&[1, 0]).unwrap();
            let host = match read(&mut client, 4)[3] {
                1 => IpAddr::from(<[u8; 4]>::try_from(read(&mut client, 4)).unwrap()).to_string(),
                4 => IpAddr::from(<[u8; 16]>::try_from(read(&mut client, 16)).unwrap()).to_string(),
                _ => {
                    let length = read(&mut client, 1)[0];
                    String::from_utf8(read(&mut client, length.into())).unwrap()
                }
            };
            let port = u16::from_be_bytes(read(&mut client, 2).try_into().unwrap());
            sender.send(format!("{host} {port}")).unwrap();
            client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
            let address = server.socket_addrs(|| None).unwrap()[0];
            let mut to = TcpStream::connect(address).unwrap();
            let (mut back, mut back_to) = (to.try_clone().unwrap(), client.try_clone().unwrap());
            std::thread::spawn(move || std::io::copy(&mut client, &mut to));
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut back, &mut back_to);
                let _ = back_to.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    (port, asked)
}

/// What a page on the internet gets of an address.
fn ask(runtime: &Runtime, gate: &Gate, page: &str, url: &str) -> Result<u16, String> {
    let asker = Asker::new(Url::parse(page).unwrap(), false, Reuse::Allowed);
    let fetch = Fetch {
        id: 1,
        is_watched: false,
        in_parts: false,
        method: "GET".into(),
        url: url.into(),
        headers: Vec::new(),
        body: Vec::new(),
        purpose: Purpose::Part,
        kind: Kind::Data,
        credentials: Credentials::SameOrigin,
        reuse: Reuse::Allowed,
    };
    let answer = runtime.block_on(gate.fetch(&asker, fetch));
    answer.map(|answer| answer.status)
}

/// Runs in a process of its own, because the choice is for good.
#[test]
#[ignore = "the test after this one runs it"]
fn someone_with_a_proxy() {
    let scheme = std::env::var("OCELOT_TEST_SCHEME").unwrap();
    let (server, _requests) = serve_with(|_| "200 OK\r\nContent-Type: text/html\r\n\r\n<p>Hello");
    let (port, asked) = serve_socks(server.clone());
    // The name only matters for the question whether pages can get there.
    choose(parse(&format!("{scheme}://me:secret@127.0.0.1:{port}")).unwrap());
    let runtime = Runtime::new().unwrap();
    let client = Client::new(Jar::default()).unwrap();
    let gate = Gate::new(
        client,
        Cache::default(),
        Blocker::open(None, Sites::open(None)),
    );
    let open = |address: &str| {
        let request = Request::get(Url::parse(address).unwrap());
        runtime.block_on(gate.client.open(request, false))
    };

    // The user's own computer is not behind the proxy.
    let own = open(server.as_str()).unwrap();
    assert!(own.is_local && asked.try_recv().is_err());

    // The connection leads to this computer, but the page does not come from here.
    let there = open("http://93.184.216.34/").unwrap();
    assert!(!there.is_local);
    assert_eq!(asked.recv().unwrap(), "93.184.216.34 80");
    let router = open("http://192.168.1.1/").unwrap();
    assert!(router.is_local);
    assert_eq!(asked.recv().unwrap(), "192.168.1.1 80");

    let page = "http://93.184.216.34/";
    assert_eq!(
        ask(&runtime, &gate, page, "http://93.184.216.34:81/"),
        Ok(200)
    );
    assert_eq!(asked.recv().unwrap(), "93.184.216.34 81");
    for own in [server.as_str(), "http://192.168.1.1/", "http://localhost/"] {
        assert!(ask(&runtime, &gate, page, own).is_err(), "{own}");
    }

    if scheme == "socks5h" {
        // Nobody else gets to know the names.
        assert!(!open("http://ocelot.invalid/").unwrap().is_local);
        assert_eq!(asked.recv().unwrap(), "ocelot.invalid 80");
        assert_eq!(
            ask(&runtime, &gate, page, "http://ocelot.invalid/x"),
            Ok(200)
        );
        assert_eq!(asked.recv().unwrap(), "ocelot.invalid 80");
    } else {
        // Here Ocelot can tell where a name leads.
        let reason = OwnNetwork.to_string();
        assert_eq!(
            ask(&runtime, &gate, page, "http://ip6-localhost/"),
            Err(reason)
        );
        assert!(open("http://ip6-localhost/").is_ok());
        assert_eq!(asked.recv().unwrap(), "::1 80");
    }
    assert!(asked.try_recv().is_err());
}

#[test]
fn requests_go_through_the_proxy() {
    let run = |scheme: &str| {
        let output = Command::new("/proc/self/exe")
            .args(["proxy::tests::someone_with_a_proxy", "--exact", "--ignored"])
            .env("OCELOT_TEST_SCHEME", scheme)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{scheme}: {said}"
        );
    };
    for scheme in ["socks5h", "socks5"] {
        run(scheme);
    }
}
