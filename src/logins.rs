//! Names and passwords for servers that ask for them with HTTP itself and not on a page.
//!
//! They are only kept until Ocelot quits. A server only ever gets what the user has typed for it.

use std::collections::HashMap;
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::header::{HeaderMap, HeaderValue, WWW_AUTHENTICATE};
use url::{Host, Origin, Url};

use crate::address::percent_decode;
use crate::net::lock;

/// The logins of the user. The same server has others for each port, and for connections that are encrypted.
#[derive(Default)]
pub struct Logins(Mutex<HashMap<Origin, Login>>);

struct Login {
    name: String,
    header: HeaderValue,
}

/// What a server that does not answer without a login wants.
#[derive(Clone, PartialEq, Debug)]
pub enum Demand {
    Password {
        /// The name that the user has given if the server did not accept it with its password.
        refused: Option<String>,
    },
    /// Something that Ocelot does not know, such as `Digest`.
    Other(String),
}

impl Logins {
    /// Remembers what the user has typed.
    pub fn set(&self, url: &Url, name: &str, password: &str) {
        let text = BASE64.encode(format!("{name}:{password}"));
        // These letters can all be in a header.
        if let Ok(mut header) = HeaderValue::from_str(&format!("Basic {text}")) {
            header.set_sensitive(true);
            let name = name.to_owned();
            lock(&self.0).insert(url.origin(), Login { name, header });
        }
    }

    /// Takes the login out of an address like `https://me:secret@a.test`, so that it does not show up anywhere.
    /// It only replaces another one if the user has chosen this address and not a page.
    pub fn take_from(&self, url: &mut Url, is_chosen: bool) {
        let text = |text: &str| String::from_utf8_lossy(&percent_decode(text)).into_owned();
        let (name, password) = (text(url.username()), url.password().map(text));
        if name.is_empty() && password.is_none() {
            return;
        }
        remove_login(url);
        let is_new = !lock(&self.0).contains_key(&url.origin());
        if matches!(url.scheme(), "http" | "https") && (is_chosen || is_new) {
            self.set(url, &name, &password.unwrap_or_default());
        }
    }

    /// What to send to the server of an address.
    pub fn header(&self, url: &Url) -> Option<HeaderValue> {
        let all = lock(&self.0);
        all.get(&url.origin()).map(|login| login.header.clone())
    }

    /// Finds out what a server wants that has not accepted a request. If there was a login with it, that is wrong.
    pub fn refuse(
        &self,
        url: &Url,
        sent: Option<&HeaderValue>,
        answer: &HeaderMap,
    ) -> Option<Demand> {
        let mut all = lock(&self.0);
        // The user may have typed another one since.
        let is_wrong = |login: &Login| Some(&login.header) == sent;
        let refused = if all.get(&url.origin()).is_some_and(is_wrong) {
            all.remove(&url.origin()).map(|login| login.name)
        } else {
            None
        };
        let kinds = kinds(answer);
        if kinds.iter().any(|kind| kind.eq_ignore_ascii_case("basic")) {
            return Some(Demand::Password { refused });
        }
        kinds.into_iter().next().map(Demand::Other)
    }
}

/// Makes an address like `https://me:secret@a.test` one without the login.
pub fn remove_login(url: &mut Url) {
    // These only fail for addresses that cannot have any.
    let _ = url.set_username("");
    let _ = url.set_password(None);
}

/// Whether nobody between here and the server can read the password.
pub fn is_private(url: &Url) -> bool {
    url.scheme() == "https"
        || match url.host() {
            Some(Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        }
}

/// The kinds of logins that a server knows, such as `Basic` in `Basic realm="a, b", charset="UTF-8"`.
fn kinds(answer: &HeaderMap) -> Vec<String> {
    let mut kinds = Vec::new();
    for value in answer.get_all(WWW_AUTHENTICATE) {
        let value = String::from_utf8_lossy(value.as_bytes());
        let (mut is_quoted, mut is_escaped) = (false, false);
        let parts = value.split(|c| {
            let is_end = c == ',' && !is_quoted;
            is_quoted ^= c == '"' && !is_escaped;
            is_escaped = c == '\\' && is_quoted && !is_escaped;
            is_end
        });
        for part in parts {
            let part = part.trim();
            let end = part.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'));
            let (word, rest) = part.split_at(end.unwrap_or(part.len()));
            // Everything else describes the kind before it.
            if !word.is_empty() && !rest.trim_start().starts_with('=') && word.len() <= 20 {
                kinds.push(word.to_owned());
            }
        }
    }
    kinds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn servers_only_get_their_own_logins() {
        let logins = Logins::default();
        logins.set(&url("https://a.test/x?y"), "me", "påss:word");
        let header = logins.header(&url("https://a.test:443/z")).unwrap();
        assert_eq!(header, "Basic bWU6cMOlc3M6d29yZA==");
        assert!(header.is_sensitive());
        for other in [
            "http://a.test/x",
            "https://a.test:8443/x",
            "https://b.a.test/x",
            "https://test/x",
        ] {
            assert_eq!(logins.header(&url(other)), None, "{other}");
        }
    }

    #[test]
    fn addresses_can_have_a_login() {
        let logins = Logins::default();
        let take = |text: &str, is_chosen| {
            let mut url = url(text);
            logins.take_from(&mut url, is_chosen);
            let login = lock(&logins.0)
                .get(&url.origin())
                .map(|it| it.header.clone());
            let login = login.and_then(|it| BASE64.decode(&it.as_bytes()[6..]).ok());
            (
                url.to_string(),
                login.map(|it| String::from_utf8(it).unwrap()),
            )
        };
        let expect = |login: &str| ("https://a.test/b".to_owned(), Some(login.to_owned()));
        assert_eq!(take("https://a.test/b", true).1, None);
        assert_eq!(take("https://m%40e:p%3A@a.test/b", false), expect("m@e:p:"));
        // Pages cannot change what the user has typed.
        assert_eq!(take("https://it:x@a.test/b", false), expect("m@e:p:"));
        assert_eq!(take("https://it@a.test/b", true), expect("it:"));
        assert_eq!(take("ftp://it:x@a.test/b", true).0, "ftp://a.test/b");
    }

    #[test]
    fn servers_say_what_they_want() {
        let logins = Logins::default();
        let site = url("https://a.test/");
        let ask = |sent: Option<&HeaderValue>, values: &[&'static str]| {
            let values = values.iter().map(|it| HeaderValue::from_static(it));
            let headers = values.map(|value| (WWW_AUTHENTICATE, value)).collect();
            logins.refuse(&site, sent, &headers)
        };
        let password = Some(Demand::Password { refused: None });
        for values in [
            &["Basic realm=\"x\""][..],
            &["basic"],
            &["Digest realm=\"a, Other \\\", b\", nonce=x, Basic realm=\"y\""],
            &["Negotiate", "Basic realm=x, charset=\"UTF-8\""],
        ] {
            assert_eq!(ask(None, values), password, "{values:?}");
        }
        let other = |name: &str| Some(Demand::Other(name.into()));
        assert_eq!(
            ask(None, &["Digest realm=\"Basic, Basic x\", qop = auth"]),
            other("Digest")
        );
        assert_eq!(ask(None, &["Bearer"]), other("Bearer"));
        assert_eq!(ask(None, &[]), None);
        assert_eq!(ask(None, &["", "=", "\"Basic"]), None);

        logins.set(&site, "me", "wrong");
        let sent = logins.header(&site);
        logins.set(&site, "me", "right");
        assert_eq!(ask(sent.as_ref(), &["Basic"]), password);
        let sent = logins.header(&site);
        assert!(sent.is_some());
        let refused = Some("me".into());
        assert_eq!(
            ask(sent.as_ref(), &["Basic"]),
            Some(Demand::Password { refused })
        );
        assert_eq!(logins.header(&site), None);
    }

    #[test]
    fn only_some_connections_are_private() {
        for (address, expected) in [
            ("https://a.test", true),
            ("http://a.test", false),
            ("http://192.168.1.1", false),
            ("http://localhost:80", true),
            ("http://127.0.0.1", true),
            ("http://[::1]", true),
            ("http://localhost.a.test", false),
        ] {
            assert_eq!(is_private(&url(address)), expected, "{address}");
        }
    }
}
