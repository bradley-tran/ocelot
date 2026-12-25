//! Decides what pages with scripts may get from servers, and gets it for them.
//!
//! Requests carry the user's cookies and come from the user's network, so a page could use them to
//! read what others only show to the user. The rules here are the ones that all browsers have.
//! Ocelot applies them itself, because the process of a page may have been taken over.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::cookie::CookieStore as _;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{self, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Response, StatusCode, redirect};
use tokio::time::timeout;
use url::{Host, Url};

use crate::forms::referer;
use crate::net::{Client, MAX_BODY, add_part, cause, http, lock};
use crate::wire::{Answer, Credentials, Fetch, Purpose};

/// How long a server may take to send the next part of an answer.
const PATIENCE: Duration = Duration::from_secs(10);
/// The same for data. Some servers only answer when there is news.
const DATA_PATIENCE: Duration = Duration::from_secs(100);
/// How long it may take to get something that the page is made of.
const PART_LIMIT: Duration = Duration::from_secs(20);
const MAX_REDIRECTS: usize = 20;
/// How long at most to remember that a server allows certain requests.
const MAX_MEMORY: Duration = Duration::from_secs(2 * 60 * 60);

/// What scripts cannot say, because servers trust the browser with it.
const RESERVED: [&str; 22] = [
    "accept-charset",
    "accept-encoding",
    "access-control-request-headers",
    "access-control-request-method",
    "connection",
    "content-length",
    "cookie",
    "cookie2",
    "date",
    "dnt",
    "expect",
    "host",
    "keep-alive",
    "origin",
    "referer",
    "set-cookie",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "user-agent",
    "via",
];
/// What pages may read of other sites' answers without being allowed to.
const PUBLIC: [HeaderName; 7] = [
    header::CACHE_CONTROL,
    header::CONTENT_LANGUAGE,
    header::CONTENT_LENGTH,
    header::CONTENT_TYPE,
    header::EXPIRES,
    header::LAST_MODIFIED,
    header::PRAGMA,
];

/// A page that asks for something.
#[derive(Clone)]
pub struct Asker {
    pub page: Url,
    /// Whether the page itself comes from the user's own computer or network. Others cannot reach
    /// those, since routers and programs there often trust everyone who can.
    pub is_local: bool,
}

pub struct Gate {
    client: Arc<Client>,
    /// These follow no redirects and know no cookies, because both are decided here.
    everywhere: reqwest::Client,
    internet: reqwest::Client,
    /// What servers have allowed, and until when.
    allowed: Mutex<HashMap<String, Instant>>,
}

/// One request on its way through redirects.
struct Trip<'a> {
    asker: &'a Asker,
    purpose: Purpose,
    credentials: Credentials,
    method: Method,
    url: Url,
    headers: HeaderMap,
    body: Vec<u8>,
    /// The site that asks, as the server gets to know it.
    origin: String,
    /// Whether it has been at a server other than the page's own.
    is_foreign: bool,
    /// Whether all servers so far belong to the page's site.
    is_same_site: bool,
}

impl Gate {
    pub fn new(client: Arc<Client>) -> Result<Self, String> {
        let build = |builder: reqwest::ClientBuilder| {
            let builder = builder.redirect(redirect::Policy::none());
            let built = builder.build();
            built.map_err(|error| format!("could not set up the network: {}", cause(&error)))
        };
        Ok(Self {
            client,
            everywhere: build(http())?,
            internet: build(http().dns_resolver(Arc::new(Internet)))?,
            allowed: Mutex::default(),
        })
    }

    /// Gets something for a page, if the page may have it.
    pub async fn fetch(&self, asker: &Asker, fetch: Fetch) -> Result<Answer, String> {
        let limit = match fetch.purpose {
            Purpose::Part => PART_LIMIT,
            Purpose::Data | Purpose::Notice => Duration::MAX,
        };
        let trip = Trip::new(asker, fetch)?;
        timeout(limit, self.follow(trip))
            .await
            .unwrap_or_else(|_| Err("the server took too long".into()))
    }

    async fn follow(&self, mut trip: Trip<'_>) -> Result<Answer, String> {
        for _ in 0..MAX_REDIRECTS {
            if trip.url.scheme() == "file" {
                return trip.read_file();
            }
            trip.check_address()?;
            if trip.needs_permission() && !trip.is_simple() {
                self.ask_first(&trip).await?;
            }
            let jar = self.client.jar();
            let with_cookies = trip.is_same_site
                && match (trip.purpose, trip.credentials) {
                    (Purpose::Part, _) | (_, Credentials::Always) => true,
                    (_, Credentials::SameOrigin) => !trip.is_foreign,
                    (_, Credentials::Never) => false,
                };

            let mut request = self
                .http(trip.asker)
                .request(trip.method.clone(), trip.url.clone())
                .headers(trip.headers.clone())
                .headers(trip.introduction());
            if with_cookies && let Some(cookies) = jar.cookies(&trip.url) {
                request = request.header(header::COOKIE, cookies);
            }
            if !trip.is_reading() {
                request = request.body(trip.body.clone());
            }
            let mut response = self.send(&trip, request).await?;
            if with_cookies {
                let mut cookies = response.headers().get_all(header::SET_COOKIE).iter();
                jar.set_cookies(&mut cookies, &trip.url);
            }
            if trip.needs_permission() {
                trip.check_permission(response.headers())?;
            }
            if let Some(target) = redirect_target(&response, &trip.url)? {
                trip.go_on(response.status(), target);
                continue;
            }
            if trip.purpose == Purpose::Notice && trip.is_foreign {
                return Ok(Answer {
                    status: 0,
                    url: String::new(),
                    headers: Vec::new(),
                    body: Vec::new(),
                });
            }
            let mut body = Vec::new();
            while let Some(part) = trip.wait(response.chunk()).await? {
                add_part(&mut body, &part)?;
            }
            return Ok(Answer {
                status: response.status().as_u16(),
                url: trip.url.to_string(),
                headers: trip.visible_headers(response.headers()),
                body,
            });
        }
        Err("the server sends the request in circles".into())
    }

    fn http(&self, asker: &Asker) -> &reqwest::Client {
        if asker.is_local {
            &self.everywhere
        } else {
            &self.internet
        }
    }

    async fn send(
        &self,
        trip: &Trip<'_>,
        request: reqwest::RequestBuilder,
    ) -> Result<Response, String> {
        let _permit = self.client.permit(&trip.url).await;
        let response = trip.wait(request.send()).await?;
        self.client.note_version(&trip.url, response.version());
        Ok(response)
    }

    /// Asks a server whether it allows something that not every page on the web could always do.
    async fn ask_first(&self, trip: &Trip<'_>) -> Result<(), String> {
        let names = trip.special_headers();
        let Trip {
            method,
            url,
            origin,
            ..
        } = trip;
        let is_careful = trip.credentials == Credentials::Always;
        let names = names.join(",");
        let question = format!("{origin} {is_careful} {method} {names} {url}");
        if let Some(end) = lock(&self.allowed).get(&question)
            && *end > Instant::now()
        {
            return Ok(());
        }

        let mut request = self
            .http(trip.asker)
            .request(Method::OPTIONS, url.clone())
            .headers(trip.introduction())
            .header(header::ACCESS_CONTROL_REQUEST_METHOD, method.as_str());
        if !names.is_empty() {
            request = request.header(header::ACCESS_CONTROL_REQUEST_HEADERS, &names);
        }
        let response = self.send(trip, request).await?;
        trip.check_permission(response.headers())?;
        if !response.status().is_success() {
            return Err("the other site does not allow this".into());
        }
        let allows = |list: HeaderName, name: &str| {
            let list = words(response.headers(), &list);
            // A star does not count when more is at stake.
            let is_open = !is_careful && name != "authorization";
            list.iter()
                .any(|word| word.eq_ignore_ascii_case(name) || (word == "*" && is_open))
        };
        let is_common = matches!(*method, Method::GET | Method::HEAD | Method::POST);
        if !is_common && !allows(header::ACCESS_CONTROL_ALLOW_METHODS, method.as_str()) {
            return Err(format!("the other site does not allow {method}"));
        }
        let refused = names
            .split(',')
            .filter(|name| !name.is_empty())
            .find(|name| !allows(header::ACCESS_CONTROL_ALLOW_HEADERS, name));
        if let Some(name) = refused {
            return Err(format!("the other site does not allow the header {name}"));
        }

        let memory = words(response.headers(), &header::ACCESS_CONTROL_MAX_AGE);
        let memory = memory.first().and_then(|seconds| seconds.parse().ok());
        let memory = Duration::from_secs(memory.unwrap_or(5)).min(MAX_MEMORY);
        let mut allowed = lock(&self.allowed);
        allowed.retain(|_, end| *end > Instant::now());
        allowed.insert(question, Instant::now() + memory);
        Ok(())
    }
}

impl<'a> Trip<'a> {
    fn new(asker: &'a Asker, fetch: Fetch) -> Result<Self, String> {
        let Fetch {
            method,
            url,
            headers: wanted,
            body,
            purpose,
            credentials,
            ..
        } = fetch;
        let mut url = Url::parse(&url).map_err(|error| error.to_string())?;
        url.set_fragment(None);
        let method = Method::from_bytes(method.as_bytes()).map_err(|error| error.to_string())?;
        if matches!(method, Method::CONNECT | Method::TRACE) || method.as_str() == "TRACK" {
            return Err(format!("pages cannot use {method}"));
        }
        let mut headers = HeaderMap::new();
        for (name, value) in &wanted {
            let name = name.to_ascii_lowercase();
            let is_reserved = name.starts_with("sec-") || name.starts_with("proxy-");
            if is_reserved || RESERVED.contains(&name.as_str()) {
                continue;
            }
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|e| e.to_string())?;
            let value = HeaderValue::from_bytes(value.as_bytes()).map_err(|e| e.to_string())?;
            headers.append(name, value);
        }
        let mut trip = Self {
            asker,
            purpose,
            credentials,
            method,
            url,
            headers,
            body,
            origin: asker.page.origin().ascii_serialization(),
            is_foreign: false,
            is_same_site: true,
        };
        if purpose == Purpose::Notice {
            // The other site is not asked whether it allows this, so it has to be harmless.
            for name in trip.special_headers() {
                trip.headers.remove(name);
            }
            if !trip.is_simple() {
                return Err(format!("{} needs the other site's permission", trip.method));
            }
        }
        trip.look_around();
        Ok(trip)
    }

    /// Finds out how the current server relates to the page.
    fn look_around(&mut self) {
        let page = &self.asker.page;
        // Nobody listens in on a page that came encrypted, so nobody should on what it asks for.
        if page.scheme() == "https" && self.url.scheme() == "http" && !self.asker.is_local {
            // This cannot fail between these two.
            let _ = self.url.set_scheme("https");
        }
        self.is_foreign |= page.origin() != self.url.origin();
        self.is_same_site &= is_same_site(page, &self.url);
    }

    fn check_address(&self) -> Result<(), String> {
        if !matches!(self.url.scheme(), "http" | "https") {
            return Err(format!("pages cannot use {}: addresses", self.url.scheme()));
        }
        if !self.asker.is_local && is_local(&self.url) {
            return Err("pages on the internet cannot reach your own network".into());
        }
        Ok(())
    }

    /// Only a local page can show other local files, and even that cannot read them.
    fn read_file(&self) -> Result<Answer, String> {
        if self.asker.page.scheme() != "file" || self.purpose != Purpose::Part {
            return Err("local files are off limits to scripts".into());
        }
        let explain = |error: std::io::Error| error.to_string();
        let path = self.url.to_file_path().map_err(|()| "it is not a file")?;
        let about = std::fs::metadata(&path).map_err(explain)?;
        if !about.is_file() || about.len() > MAX_BODY as u64 {
            return Err("it is not a file, or too large".into());
        }
        Ok(Answer {
            status: 200,
            url: self.url.to_string(),
            headers: Vec::new(),
            body: std::fs::read(path).map_err(explain)?,
        })
    }

    /// Whether the server gets a say in whether the page may read the answer.
    fn needs_permission(&self) -> bool {
        self.purpose == Purpose::Data && self.is_foreign
    }

    fn is_reading(&self) -> bool {
        matches!(self.method, Method::GET | Method::HEAD)
    }

    /// Whether a page without scripts could send this just as well.
    fn is_simple(&self) -> bool {
        (self.is_reading() || self.method == Method::POST) && self.special_headers().is_empty()
    }

    /// The headers that a server has to know about before it gets them, in alphabetical order.
    fn special_headers(&self) -> Vec<String> {
        let is_plain = |name: &HeaderName, value: &HeaderValue| match name.as_str() {
            "accept" | "accept-language" | "content-language" => value.len() <= 128,
            "content-type" => {
                let kind = value.to_str().unwrap_or_default();
                let kind = kind.split(';').next().unwrap_or_default().trim();
                [
                    "application/x-www-form-urlencoded",
                    "multipart/form-data",
                    "text/plain",
                ]
                .iter()
                .any(|plain| plain.eq_ignore_ascii_case(kind))
            }
            _ => false,
        };
        let special = self.headers.iter();
        let special = special.filter(|(name, value)| !is_plain(name, value));
        let mut special: Vec<_> = special.map(|(name, _)| name.to_string()).collect();
        special.sort();
        special.dedup();
        special
    }

    /// Says who asks.
    fn introduction(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if (self.needs_permission() || !self.is_reading())
            && let Ok(origin) = HeaderValue::from_str(&self.origin)
        {
            headers.insert(header::ORIGIN, origin);
        }
        if let Some(referer) = referer(&self.asker.page, &self.url)
            && let Ok(referer) = HeaderValue::from_str(&referer)
        {
            headers.insert(header::REFERER, referer);
        }
        headers
    }

    /// Whether another site lets the page read its answer.
    fn check_permission(&self, headers: &HeaderMap) -> Result<(), String> {
        let value = |name| match words(headers, &name).as_slice() {
            [only] => only.clone(),
            _ => String::new(),
        };
        let allowed = value(header::ACCESS_CONTROL_ALLOW_ORIGIN);
        let is_allowed = match self.credentials {
            Credentials::Always => {
                allowed == self.origin && value(header::ACCESS_CONTROL_ALLOW_CREDENTIALS) == "true"
            }
            _ => allowed == "*" || allowed == self.origin,
        };
        if is_allowed {
            Ok(())
        } else {
            Err("the other site does not allow this page to read it".into())
        }
    }

    fn visible_headers(&self, headers: &HeaderMap) -> Vec<(String, String)> {
        let exposed = words(headers, &header::ACCESS_CONTROL_EXPOSE_HEADERS);
        let is_open = self.credentials != Credentials::Always && exposed.iter().any(|w| w == "*");
        let is_visible = |name: &HeaderName| match self.purpose {
            Purpose::Part => *name == header::CONTENT_TYPE,
            _ if !self.is_foreign => true,
            _ => {
                is_open
                    || PUBLIC.contains(name)
                    || exposed
                        .iter()
                        .any(|word| word.eq_ignore_ascii_case(name.as_str()))
            }
        };
        headers
            .iter()
            .filter(|(name, _)| !matches!(name.as_str(), "set-cookie" | "set-cookie2"))
            .filter(|(name, _)| is_visible(name))
            .map(|(name, value)| {
                let value = String::from_utf8_lossy(value.as_bytes());
                (name.to_string(), value.into_owned())
            })
            .collect()
    }

    /// Goes where a server has sent the request.
    fn go_on(&mut self, status: StatusCode, target: Url) {
        let is_other = self.url.origin() != target.origin();
        if is_other {
            // This was only meant for the server that it was sent to.
            self.headers.remove(header::AUTHORIZATION);
            if self.is_foreign {
                // The next server should not think that the page itself has chosen to ask it.
                self.origin = "null".into();
            }
        }
        let drops_body = match status {
            StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND => self.method == Method::POST,
            StatusCode::SEE_OTHER => !self.is_reading(),
            _ => false,
        };
        if drops_body {
            self.method = Method::GET;
            self.body.clear();
            for name in ["content-type", "content-encoding", "content-language"] {
                self.headers.remove(name);
            }
        }
        self.url = target;
        self.look_around();
    }

    async fn wait<T>(
        &self,
        work: impl Future<Output = Result<T, reqwest::Error>>,
    ) -> Result<T, String> {
        let limit = match self.purpose {
            Purpose::Data => DATA_PATIENCE,
            Purpose::Part | Purpose::Notice => PATIENCE,
        };
        match timeout(limit, work).await {
            Ok(result) => result.map_err(|error| cause(&error)),
            Err(_) => Err("the server took too long".into()),
        }
    }
}

/// The parts of a header that is a list.
fn words(headers: &HeaderMap, name: &HeaderName) -> Vec<String> {
    let values = headers.get_all(name).iter();
    let values = values.filter_map(|value| value.to_str().ok());
    let words = values.flat_map(|value| value.split(','));
    let words = words.map(str::trim).filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

fn redirect_target(response: &Response, from: &Url) -> Result<Option<Url>, String> {
    if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(target) = response.headers().get(header::LOCATION) else {
        return Ok(None);
    };
    let target = String::from_utf8_lossy(target.as_bytes());
    let mut target = from.join(&target).map_err(|error| error.to_string())?;
    if !matches!(target.scheme(), "http" | "https") {
        return Err("the server sends the request to something that is not a server".into());
    }
    target.set_fragment(None);
    Ok(Some(target))
}

/// Whether the same people run both, as far as one can tell from the addresses.
fn is_same_site(one: &Url, other: &Url) -> bool {
    let site = |url: &Url| match url.host()? {
        Host::Domain(host) => Some(psl::domain_str(host).unwrap_or(host).to_owned()),
        host => Some(host.to_string()),
    };
    one.scheme() == other.scheme() && site(one).is_some() && site(one) == site(other)
}

/// Whether an address obviously leads to the user's own computer or network. [`Internet`] finds
/// the ones that only look like they do not.
fn is_local(url: &Url) -> bool {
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
struct Internet;

impl Resolve for Internet {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let host = name.as_str();
            let found = tokio::net::lookup_host((host, 0)).await?;
            // Pages cannot ask for this name, but the user may have a proxy there.
            let is_proxy = host == "localhost";
            let found: Vec<SocketAddr> = found
                .filter(|address| is_proxy || !is_local_ip(address.ip()))
                .collect();
            if found.is_empty() {
                return Err("pages on the internet cannot reach your own network".into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests;
