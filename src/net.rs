//! Fetches pages and files, and remembers cookies.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use blitz_traits::net::{Body as Content, Bytes, Request};
use cookie_store::{Cookie, CookieDomain, CookieStore};
use data_url::DataUrl;
use encoding_rs::WINDOWS_1252;
use reqwest::cookie::CookieStore as _;
use reqwest::header::{
    AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION,
    ORIGIN, REFERER, REFRESH, SET_COOKIE,
};
use reqwest::{Method, StatusCode, Version, redirect};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use url::Url;

use crate::charset::{self, Charset};
use crate::downloads::parts::{self, Edition};
use crate::files;
use crate::forms::referer;
use crate::logins::{Demand, Logins, remove_login};
use crate::policy::Ties;
use crate::proxy;
use crate::reach::{Internet, OwnNetwork, is_local, is_local_ip};
use crate::storage::site_name;
use crate::uploads::{Sent, Uploads};
use crate::wire::{Credentials, Fetch, Kind, Purpose, Reuse};
use turns::{Line, Moment, Pictures, Place, Turn};

pub mod turns;

/// Some sites turn away browsers that they do not know, or that are too old.
pub const USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:160.0) Gecko/20100101 Firefox/160.0";
/// No page or image needs more than this.
pub const MAX_BODY: usize = 64 << 20;
/// How many cookies a site can have. Browsers allow about as many.
const MOST_COOKIES: usize = 300;
/// Scripts cannot use up all of them, or the site's server could no longer log the user in.
const MOST_FROM_SCRIPTS: usize = 150;
/// Requests that one server gets at the same time, which is what other browsers allow.
const REQUESTS_PER_HOST: usize = 6;
/// The same for servers that can send several answers at once.
const REQUESTS_PER_FAST_HOST: usize = 32;
/// How many servers can send a request on before one answers it.
pub const MAX_REDIRECTS: usize = 20;

/// How long it may take to send this many bytes. Slower connections than this are of no use.
pub fn sending_time(bytes: usize) -> Duration {
    const BYTES_PER_SECOND: usize = 50_000;
    Duration::from_secs((bytes / BYTES_PER_SECOND) as u64)
}

/// Connections to servers, which pages and their parts share. Redirects and cookies are up to who
/// uses them, because the rules differ.
pub struct Client {
    usual: Connections,
    /// These leave compressed files as they are. They are rarely needed.
    raw: OnceLock<Connections>,
    /// These only speak the older language of servers, in which a request can turn into a
    /// connection that stays open.
    lasting: OnceLock<Connections>,
    jar: Jar,
    pub logins: Logins,
    hosts: Mutex<HashMap<String, Host>>,
    pub line: Arc<Line>,
    pub uploads: Arc<Uploads>,
}

struct Connections {
    /// Never leads to the user's own computer or network.
    internet: reqwest::Client,
    everywhere: reqwest::Client,
}

struct Host {
    limit: Arc<Semaphore>,
    pictures: Arc<Pictures>,
    is_fast: bool,
    heard: Arc<Moment>,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            limit: Arc::new(Semaphore::new(REQUESTS_PER_HOST)),
            pictures: Arc::default(),
            is_fast: false,
            heard: Arc::default(),
        }
    }
}

pub struct Response {
    /// Where the answer came from, which can differ from the address that was asked for.
    pub url: Url,
    pub body: Body,
    /// What the server says it is, such as `text/html`. Empty if it does not say.
    pub kind: String,
    /// How the server says that text is stored.
    pub charset: Option<Charset>,
    /// The status if the server reported a problem. The body then explains it.
    pub problem: Option<StatusCode>,
    /// Set if the user has to log in first.
    pub demand: Option<Demand>,
    /// Whether it comes from the user's own computer or network.
    pub is_local: bool,
    /// What the server says about saving it, such as `attachment; filename=a.pdf`.
    pub disposition: String,
    /// Where it sends the user after some time, such as `5; url=/new`.
    pub refresh: Option<String>,
    /// Which other windows may know the one that shows it.
    pub ties: Ties,
    /// Which version of the file this is.
    pub edition: Edition,
    /// Where this starts in the file, and the size of all of it if the server says so. Nothing if the server
    /// has sent the whole file.
    pub part: Option<(u64, Option<u64>)>,
}

impl Response {
    /// What a server has answered. Its body can still be on its way.
    pub fn new(url: Url, response: reqwest::Response) -> Self {
        let kind = response.headers().get(CONTENT_TYPE);
        let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        let disposition = response.headers().get(CONTENT_DISPOSITION);
        let refresh = response.headers().get(REFRESH);
        let ties = response.headers().get("cross-origin-opener-policy");
        let status = response.status();
        Self {
            kind: essence(kind),
            charset: charset::of_type(kind),
            is_local: comes_from_near(&response),
            problem: (!status.is_success()).then_some(status),
            demand: None,
            disposition: disposition.map(any_text).unwrap_or_default(),
            refresh: refresh.map(any_text),
            ties: ties.map_or(Ties::Any, |ties| Ties::parse(&any_text(ties))),
            edition: Edition::of(response.headers()),
            part: parts::range(status, response.headers()),
            body: response.into(),
            url,
        }
    }
}

/// What a server sends, as far as it has arrived.
#[derive(Default)]
pub struct Body {
    /// What has arrived but was not used yet.
    start: Vec<u8>,
    rest: Option<reqwest::Response>,
    /// How many bytes it has, if the server says so.
    pub size: Option<u64>,
}

impl From<Vec<u8>> for Body {
    fn from(start: Vec<u8>) -> Self {
        Self {
            size: Some(start.len() as u64),
            start,
            rest: None,
        }
    }
}

impl From<reqwest::Response> for Body {
    fn from(response: reqwest::Response) -> Self {
        Self {
            start: Vec::new(),
            size: response.content_length(),
            rest: Some(response),
        }
    }
}

impl Body {
    /// Waits for the first few thousand bytes, which show what kind of file it is.
    pub async fn start(&mut self) -> Result<&[u8], String> {
        const LENGTH: usize = 4096;
        while self.start.len() < LENGTH
            && let Some(part) = self.arriving().await?
        {
            self.start.extend_from_slice(&part);
        }
        Ok(&self.start[..self.start.len().min(LENGTH)])
    }

    /// The bytes that come next. Gives nothing at the end.
    pub async fn next(&mut self) -> Result<Option<Bytes>, String> {
        if self.start.is_empty() {
            self.arriving().await
        } else {
            Ok(Some(std::mem::take(&mut self.start).into()))
        }
    }

    async fn arriving(&mut self) -> Result<Option<Bytes>, String> {
        match &mut self.rest {
            Some(rest) => rest.chunk().await.map_err(|error| cause(&error)),
            None => Ok(None),
        }
    }

    /// Everything at once.
    pub async fn all(mut self) -> Result<Vec<u8>, String> {
        let mut body = std::mem::take(&mut self.start);
        while let Some(part) = self.arriving().await? {
            add_part(&mut body, &part)?;
        }
        Ok(body)
    }
}

/// Gets random numbers ready in the background. The first ones take a while, which the first connection would have to
/// wait for.
pub fn warm_up() {
    thread::spawn(|| {
        let _ = aws_lc_rs::rand::fill(&mut [0; 32]);
    });
}

/// What all connections have in common.
pub fn http() -> reqwest::ClientBuilder {
    /// Answers that no script reads take up to 2 MB of this each. When it is used up, everything else
    /// from the same server has to wait too.
    const WINDOW: u32 = 64 << 20;
    let builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .http2_initial_connection_window_size(WINDOW);
    match proxy::chosen() {
        Some(proxy) => builder.proxy(proxy),
        None => builder,
    }
}

impl Client {
    pub fn new(jar: Jar) -> Result<Self, String> {
        Ok(Self {
            usual: Connections::new(http)?,
            raw: OnceLock::new(),
            lasting: OnceLock::new(),
            jar,
            logins: Logins::default(),
            hosts: Mutex::default(),
            line: Arc::default(),
            uploads: Arc::default(),
        })
    }

    /// Asks for what the user wants to see, wherever it is. Servers can compress what they send to
    /// save time, which only shows here if it is to stay `packed`.
    pub async fn open(&self, request: Request, packed: bool) -> Result<Response, String> {
        let url = request.url.clone();
        let found = |body: Vec<u8>, kind: &str| Response {
            url: url.clone(),
            body: body.into(),
            kind: essence(kind),
            charset: charset::of_type(kind),
            problem: None,
            demand: None,
            is_local: true,
            disposition: String::new(),
            refresh: None,
            ties: Ties::Any,
            edition: Edition::default(),
            part: None,
        };
        match url.scheme() {
            "data" => {
                let (kind, body) = decode_data(&url)?;
                Ok(found(body, &kind))
            }
            "file" => {
                let path = url.to_file_path().map_err(|()| "it is not a local file")?;
                let body = fs::read(&path).map_err(|error| error.to_string())?;
                let ending = path.extension().and_then(|ending| ending.to_str());
                let kind = match ending {
                    Some("html" | "htm") => "text/html",
                    Some("xhtml" | "xht") => "application/xhtml+xml",
                    Some("svg") => "image/svg+xml",
                    _ => "",
                };
                Ok(found(body, kind))
            }
            _ if packed => {
                let raw = Connections::first(&self.raw, || http().no_gzip().no_brotli())?;
                self.open_http(raw, request).await
            }
            _ => self.open_http(&self.usual, request).await,
        }
    }

    async fn open_http(
        &self,
        connections: &Connections,
        request: Request,
    ) -> Result<Response, String> {
        let Request {
            mut method,
            mut url,
            mut headers,
            content_type,
            body,
            ..
        } = request;
        let mut body = match body {
            Content::Bytes(body) => Some(body),
            _ => None,
        };
        if let Some(kind) = content_type.and_then(|kind| kind.parse().ok()) {
            headers.insert(CONTENT_TYPE, kind);
        }
        let page = headers.get(REFERER).and_then(|page| page.to_str().ok());
        let page = page.and_then(|page| Url::parse(page).ok());
        let is_link = method == Method::GET;
        for _ in 0..MAX_REDIRECTS {
            let mut request = reqwest::Request::new(method.clone(), url.clone());
            *request.headers_mut() = headers.clone();
            if let Some(cookies) = self.jar.cookies(&url) {
                request.headers_mut().insert(COOKIE, cookies);
            }
            let login = self.logins.header(&url);
            if let Some(login) = &login {
                request.headers_mut().insert(AUTHORIZATION, login.clone());
            }
            let sending = body
                .clone()
                .map(|body| self.uploads.body(body, Sent::default()));
            let (body_to_send, sending) = sending.unzip();
            *request.body_mut() = body_to_send;

            let permit = self.permit(&url).await;
            let response = self.send_with(connections, request, true).await;
            drop(sending);
            let response = response.map_err(|error| cause(&error))?;
            drop(permit);
            let mut cookies = response.headers().get_all(SET_COOKIE).iter();
            self.jar.set_cookies(&mut cookies, &url);
            let status = response.status();
            if let Some(target) = redirect_target(status, response.headers(), &url)? {
                if loses_body(status, &method) {
                    (method, body) = (Method::GET, None);
                    headers.remove(CONTENT_TYPE);
                    headers.remove(ORIGIN);
                }
                let page = page.as_ref();
                let page = page.filter(|page| !is_link || page.origin() == target.origin());
                let referer = page.and_then(|page| referer(page, &target));
                match referer.and_then(|referer| referer.parse().ok()) {
                    Some(referer) => headers.insert(REFERER, referer),
                    None => headers.remove(REFERER),
                };
                url = target;
                continue;
            }
            let demand = if status == StatusCode::UNAUTHORIZED {
                let headers = response.headers();
                self.logins.refuse(&url, login.as_ref(), headers)
            } else {
                None
            };
            return Ok(Response {
                demand,
                ..Response::new(url, response)
            });
        }
        Err("the server sends the request in circles".into())
    }

    /// Sends a request to a server, which can only be in the user's own network if that is allowed.
    pub async fn send(
        &self,
        request: reqwest::Request,
        may_be_local: bool,
    ) -> Result<reqwest::Response, reqwest::Error> {
        self.send_with(&self.usual, request, may_be_local).await
    }

    /// The same for a request that asks for a connection which stays open.
    pub async fn send_lasting(
        &self,
        request: reqwest::Request,
        may_be_local: bool,
    ) -> Result<reqwest::Response, String> {
        // A connection from before may be about to close, and this request is not sent again.
        let http = || http().http1_only().pool_max_idle_per_host(0);
        let connections = Connections::first(&self.lasting, http)?;
        let response = self.send_with(connections, request, may_be_local).await;
        response.map_err(|error| cause(&error))
    }

    async fn send_with(
        &self,
        connections: &Connections,
        request: reqwest::Request,
        may_be_local: bool,
    ) -> Result<reqwest::Response, reqwest::Error> {
        let Connections {
            internet,
            everywhere,
        } = connections;
        let url = request.url().clone();
        let response = if may_be_local && is_local(&url) {
            everywhere.execute(request).await?
        } else {
            let again = request.try_clone().filter(|_| may_be_local);
            match (internet.execute(request).await, again) {
                // It was not sent, because only now is it known where the name leads.
                (Err(error), Some(again)) if OwnNetwork::is_reason_for(&error) => {
                    everywhere.execute(again).await?
                }
                (result, _) => result?,
            }
        };
        self.note_version(&url, response.version());
        Ok(response)
    }

    /// Waits until a server can take another request.
    pub async fn permit(&self, url: &Url) -> Option<OwnedSemaphorePermit> {
        let limit = self.host(url, |host| host.limit.clone());
        // This only fails for a semaphore that was closed, and nothing closes these.
        limit.acquire_owned().await.ok()
    }

    fn host<T>(&self, url: &Url, look: impl Fn(&Host) -> T) -> T {
        let name = url.host_str().unwrap_or_default().to_owned();
        look(lock(&self.hosts).entry(name).or_default())
    }

    /// Waits until it is time to ask a server for some part of a page.
    pub async fn turn(&self, url: &Url, kind: Kind) -> Turn {
        let (server, pictures) = self.host(url, |host| (host.heard.clone(), host.pictures.clone()));
        let is_urgent = matches!(kind, Kind::Script | Kind::Style);
        let urgent = is_urgent.then(|| self.line.hurry());
        let mut place = None;
        if kind == Kind::Image {
            let free = pictures.place().await;
            self.line.is_free().await;
            place = free.map(Place::take);
        }
        Turn {
            server,
            urgent,
            _place: place,
        }
    }

    /// Takes note of what a server can do from the way that it has answered.
    fn note_version(&self, url: &Url, version: Version) {
        if let Some(host) = lock(&self.hosts).get_mut(url.host_str().unwrap_or_default())
            && version == Version::HTTP_2
            && !host.is_fast
        {
            host.is_fast = true;
            let more = REQUESTS_PER_FAST_HOST - REQUESTS_PER_HOST;
            host.limit.add_permits(more);
        }
    }

    pub fn jar(&self) -> &Jar {
        &self.jar
    }

    /// What went wrong with storing cookies since the last time this was called, if anything.
    pub fn cookie_problem(&self) -> Option<String> {
        lock(&self.jar.problem).take()
    }
}

impl Connections {
    fn new(http: impl Fn() -> reqwest::ClientBuilder + Sync) -> Result<Self, String> {
        let build = |builder: reqwest::ClientBuilder| {
            let built = builder.redirect(redirect::Policy::none()).build();
            built.map_err(|error| format!("could not set up the network: {}", cause(&error)))
        };
        // Each of them reads the certificates of the system, which takes longer than everything else at the start.
        thread::scope(|scope| {
            let internet = scope.spawn(|| build(http().dns_resolver(Arc::new(Internet))));
            let everywhere = build(http())?;
            let internet = internet
                .join()
                .map_err(|_| "could not set up the network")??;
            Ok(Self {
                internet,
                everywhere,
            })
        })
    }

    /// The ones that are kept in a place, which are made when they are needed for the first time.
    fn first(
        place: &OnceLock<Self>,
        http: impl Fn() -> reqwest::ClientBuilder + Sync,
    ) -> Result<&Self, String> {
        if let Some(connections) = place.get() {
            return Ok(connections);
        }
        let connections = Self::new(http)?;
        Ok(place.get_or_init(|| connections))
    }
}

/// The text of a header with letters that do not belong there. Servers send them anyway.
fn any_text(value: &HeaderValue) -> String {
    let bytes = value.as_bytes();
    let text = std::str::from_utf8(bytes).map(str::to_owned);
    text.unwrap_or_else(|_| WINDOWS_1252.decode(bytes).0.into_owned())
}

/// A compressed answer can grow to a thousand times its size, so this stops when it is too much.
pub async fn read_body(response: &mut reqwest::Response) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(part) = response.chunk().await.map_err(|error| cause(&error))? {
        add_part(&mut body, &part)?;
    }
    Ok(body)
}

pub fn add_part(body: &mut Vec<u8>, part: &[u8]) -> Result<(), String> {
    if body.len() + part.len() > MAX_BODY {
        return Err("the answer is too large".into());
    }
    body.extend_from_slice(part);
    Ok(())
}

/// Whether a server is in the user's own network.
pub fn comes_from_near(response: &reqwest::Response) -> bool {
    match response.remote_addr() {
        // Many proxies are on the user's own computer, but what comes from them is not.
        Some(address) if proxy::is_at(address) => is_local(response.url()),
        Some(address) => is_local_ip(address.ip()),
        None => false,
    }
}

/// Where a server sends the request on to, if it does.
pub fn redirect_target(
    status: StatusCode,
    headers: &HeaderMap,
    from: &Url,
) -> Result<Option<Url>, String> {
    if !matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(target) = headers.get(LOCATION) else {
        return Ok(None);
    };
    let target = String::from_utf8_lossy(target.as_bytes());
    let mut target = from.join(&target).map_err(|error| error.to_string())?;
    // Only the user can log in somewhere.
    remove_login(&mut target);
    if !matches!(target.scheme(), "http" | "https") {
        return Err("the server sends the request to something that is not a server".into());
    }
    Ok(Some(target))
}

/// Whether a redirect with this status only asks for the next address, without sending the same
/// content there.
pub fn loses_body(status: StatusCode, method: &Method) -> bool {
    match status {
        StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND => *method == Method::POST,
        StatusCode::SEE_OTHER => !matches!(*method, Method::GET | Method::HEAD),
        _ => false,
    }
}

/// Turns what the layout wants for a page into the page's request.
pub fn for_layout(request: Request) -> Fetch {
    let headers = request.headers.iter().filter_map(|(name, value)| {
        let value = value.to_str().ok()?;
        Some((name.to_string(), value.to_owned()))
    });
    let headers: Vec<_> = headers.collect();
    let accepts = |kind: &str| {
        let mut headers = headers.iter();
        headers.any(|(name, value)| name == "accept" && value.starts_with(kind))
    };
    let (purpose, kind) = match () {
        () if accepts("text/css") => (Purpose::Part, Kind::Style),
        // Other sites have to allow this.
        () if accepts("font/") => (Purpose::Data, Kind::Font),
        () => (Purpose::Part, Kind::Image),
    };
    Fetch {
        id: 0,
        is_watched: false,
        in_parts: false,
        method: request.method.to_string(),
        url: request.url.into(),
        headers,
        body: match request.body {
            Content::Bytes(body) => body.to_vec(),
            _ => Vec::new(),
        },
        purpose,
        kind,
        credentials: Credentials::SameOrigin,
        reuse: Reuse::Allowed,
    }
}

/// A content type without its details, such as the character set.
pub fn essence(content_type: &str) -> String {
    let essence = content_type.split(';').next().unwrap_or_default();
    essence.trim().to_ascii_lowercase()
}

/// The type and content of a `data:` address.
pub fn decode_data(url: &Url) -> Result<(String, Vec<u8>), String> {
    let data = DataUrl::process(url.as_str()).map_err(|error| format!("{error:?}"))?;
    let (body, _) = data.decode_to_vec().map_err(|error| format!("{error:?}"))?;
    Ok((data.mime_type().to_string(), body))
}

/// Explains a failed request by its underlying cause, such as a name that does not exist.
pub fn cause(error: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

/// The browser's cookies. The ones that sites want kept are also in a file, so that logins last.
#[derive(Default)]
pub struct Jar {
    cookies: Mutex<CookieStore>,
    file: Option<PathBuf>,
    problem: Mutex<Option<String>>,
}

impl Jar {
    /// Opens the user's own cookies.
    pub fn open_default() -> Self {
        match files::data_dir() {
            Ok(dir) => Self::open(dir.join("cookies.json")),
            Err(error) => Self::failed(&error),
        }
    }

    /// A file that cannot be read is left alone, and cookies are then only kept in memory.
    pub fn open(file: PathBuf) -> Self {
        match files::read(&file).and_then(parse) {
            Ok(cookies) => Self {
                cookies: Mutex::new(cookies),
                file: Some(file),
                problem: Mutex::default(),
            },
            Err(error) => Self::failed(&format!("{}: {error}", file.display())),
        }
    }

    fn failed(reason: &str) -> Self {
        let problem = format!("Cookies will be forgotten when you quit ({reason})");
        Self {
            problem: Mutex::new(Some(problem)),
            ..Self::default()
        }
    }

    fn change(&self, change: impl Fn(&mut CookieStore)) {
        change(&mut lock(&self.cookies));
        if let Some(file) = &self.file
            && let Err(error) = update(file, change)
        {
            *lock(&self.problem) = Some(format!("Could not save cookies: {error}"));
        }
    }

    /// The cookies that the scripts of a page may see.
    pub fn for_scripts(&self, page: &Url) -> String {
        let cookies = lock(&self.cookies);
        let visible = cookies.matches(page).into_iter();
        let visible: Vec<_> = visible
            .filter(|cookie| cookie.http_only() != Some(true))
            .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
            .collect();
        visible.join("; ")
    }

    /// Stores a cookie for a script. It can neither make nor replace one that scripts may not see.
    pub fn set_for_script(&self, page: &Url, cookie: &str) {
        let Some(cookie) = accept(cookie, page) else {
            return;
        };
        let is_taken = lock(&self.cookies)
            .matches(page)
            .into_iter()
            .any(|other| other.name() == cookie.name() && other.http_only() == Some(true));
        if cookie.http_only() == Some(true) || is_taken {
            return;
        }
        self.change(|cookies| insert(cookies, cookie.clone(), page, MOST_FROM_SCRIPTS));
    }
}

/// Reads a cookie that a site wants to set. Browsers ignore the ones that are malformed or meant for
/// another site, and also for everything under an ending like `co.uk`, which belongs to nobody.
fn accept(cookie: &str, site: &Url) -> Option<Cookie<'static>> {
    let mut cookie = Cookie::parse(cookie, site).ok()?.into_owned();
    if let CookieDomain::Suffix(domain) = &cookie.domain
        && psl::suffix_str(domain) == Some(domain)
    {
        if site.host_str() != Some(domain) {
            return None;
        }
        cookie.domain = CookieDomain::HostOnly(domain.clone());
    }
    let is_small = cookie.name().len() + cookie.value().len() <= 4096 && cookie.path.len() <= 1024;
    is_small.then_some(cookie)
}

/// Adds or removes a cookie, unless its site already has as many as it may have.
fn insert(cookies: &mut CookieStore, cookie: Cookie<'static>, from: &Url, most: usize) {
    let is_known = cookies.contains(&domain(&cookie), &cookie.path, cookie.name());
    if !is_known && !cookie.is_expired() {
        let of_site = |other: &&Cookie| {
            let domain = domain(other);
            psl::domain_str(&domain).unwrap_or(&domain) == site_name(from)
        };
        if cookies.iter_unexpired().filter(of_site).count() >= most {
            return;
        }
    }
    // This also fails for cookies that say they are over, which is how sites remove them.
    let _ = cookies.insert(cookie, from);
}

fn domain(cookie: &Cookie) -> String {
    match &cookie.domain {
        CookieDomain::HostOnly(domain) | CookieDomain::Suffix(domain) => domain.clone(),
        CookieDomain::NotPresent | CookieDomain::Empty => String::new(),
    }
}

impl reqwest::cookie::CookieStore for Jar {
    fn set_cookies(&self, headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let headers: Vec<_> = headers
            .filter_map(|header| std::str::from_utf8(header.as_bytes()).ok())
            .collect();
        // Most answers have none, and looking into the file takes time.
        if headers.is_empty() {
            return;
        }
        self.change(|cookies| {
            for header in &headers {
                if let Some(cookie) = accept(header, url) {
                    insert(cookies, cookie, url, MOST_COOKIES);
                }
            }
        });
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        let cookies = lock(&self.cookies);
        let values: Vec<_> = cookies
            .get_request_values(url)
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        let mut header = HeaderValue::from_str(&values.join("; ")).ok()?;
        header.set_sensitive(true);
        (!values.is_empty()).then_some(header)
    }
}

fn parse(json: Option<Vec<u8>>) -> Result<CookieStore, String> {
    let Some(json) = json else {
        return Ok(CookieStore::default());
    };
    cookie_store::serde::json::load(json.as_slice())
        .map_err(|error| format!("the file is damaged: {error}"))
}

/// Changes the cookies in a file.
fn update(file: &Path, change: impl FnOnce(&mut CookieStore)) -> Result<(), String> {
    files::update(file, |json| {
        let mut cookies = parse(json)?;
        let before = to_json(&cookies)?;
        change(&mut cookies);
        let after = to_json(&cookies)?;
        Ok((after != before).then_some(after))
    })
}

/// Leaves out cookies that sites only want kept until the browser quits.
fn to_json(cookies: &CookieStore) -> Result<Vec<u8>, String> {
    let mut json = Vec::new();
    cookie_store::serde::json::save(cookies, &mut json).map_err(|error| error.to_string())?;
    Ok(json)
}

/// Data behind these locks stays valid even if a thread crashed while it held one.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    const KEPT: &str = "; Max-Age=3600";

    fn file(temp: &Temp) -> PathBuf {
        temp.0.join("data/cookies.json")
    }

    fn url(url: &str) -> Url {
        Url::parse(url).unwrap()
    }

    fn set(jar: &Jar, cookie: &str) {
        let header = HeaderValue::from_str(cookie).unwrap();
        jar.set_cookies(&mut [&header].into_iter(), &url("https://a.test/"));
        assert_eq!(*lock(&jar.problem), None);
    }

    fn sent(jar: &Jar, to: &str) -> String {
        let header = jar.cookies(&url(to));
        header.map_or(String::new(), |header| header.to_str().unwrap().to_owned())
    }

    #[test]
    fn cookies_that_should_last_are_there_the_next_time() {
        let temp = Temp::new("last");
        let jar = Jar::open(file(&temp));
        assert!(!temp.0.exists(), "nothing is stored without a cookie");
        set(&jar, &format!("login=bob; Secure; HttpOnly{KEPT}"));
        set(&jar, "session=1");
        assert_eq!(sent(&jar, "https://b.test/"), "");
        let mut both: Vec<_> = sent(&jar, "https://a.test/x")
            .split("; ")
            .map(str::to_owned)
            .collect();
        both.sort();
        assert_eq!(both, ["login=bob", "session=1"]);

        let jar = Jar::open(file(&temp));
        assert_eq!(sent(&jar, "https://a.test/x"), "login=bob");
        assert_eq!(sent(&jar, "http://a.test/x"), "", "it is a secure cookie");
        // Logging out removes the cookie from the file too.
        set(&jar, "login=; Max-Age=0");
        assert_eq!(sent(&Jar::open(file(&temp)), "https://a.test/x"), "");
    }

    #[test]
    fn two_windows_keep_each_others_cookies() {
        let temp = Temp::new("windows");
        let (one, two) = (Jar::open(file(&temp)), Jar::open(file(&temp)));
        set(&one, &format!("a=1{KEPT}"));
        set(&two, &format!("b=2{KEPT}"));
        let both = sent(&Jar::open(file(&temp)), "https://a.test/");
        assert!(both.contains("a=1") && both.contains("b=2"), "{both}");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_cookies() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("private");
        set(&Jar::open(file(&temp)), &format!("a=1{KEPT}"));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file(&temp)), 0o600);
        assert_eq!(mode(file(&temp).parent().unwrap()), 0o700);
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        let temp = Temp::new("damaged");
        fs::create_dir_all(file(&temp).parent().unwrap()).unwrap();
        fs::write(file(&temp), "not cookies").unwrap();
        let jar = Jar::open(file(&temp));
        assert!(lock(&jar.problem).take().unwrap().contains("damaged"));
        set(&jar, &format!("a=1{KEPT}"));
        assert_eq!(sent(&jar, "https://a.test/"), "a=1");
        assert_eq!(fs::read_to_string(file(&temp)).unwrap(), "not cookies");
    }

    #[test]
    fn scripts_see_only_some_cookies() {
        let (jar, page) = (Jar::default(), url("https://a.test/x"));
        set(&jar, "login=bob; HttpOnly");
        set(&jar, "theme=dark");
        assert_eq!(jar.for_scripts(&page), "theme=dark");
        jar.set_for_script(&page, "login=eve");
        jar.set_for_script(&page, "secret=1; HttpOnly");
        jar.set_for_script(&page, "other=1; Domain=b.test");
        jar.set_for_script(&page, "theme=light");
        assert_eq!(jar.for_scripts(&page), "theme=light");
        assert!(sent(&jar, "https://a.test/").contains("login=bob"));
        jar.set_for_script(&page, "theme=; Max-Age=0");
        assert_eq!(jar.for_scripts(&page), "");
    }

    #[test]
    fn cookies_cannot_be_for_a_whole_ending() {
        let jar = Jar::default();
        for (site, cookie) in [
            ("https://a.co.uk/", "a=1; Domain=co.uk"),
            ("https://a.co.uk/", "b=1; Domain=a.co.uk"),
            ("http://localhost/", "c=1; Domain=localhost"),
        ] {
            let header = HeaderValue::from_static(cookie);
            jar.set_cookies(&mut [&header].into_iter(), &url(site));
        }
        assert_eq!(sent(&jar, "https://b.co.uk/"), "");
        assert_eq!(sent(&jar, "https://x.a.co.uk/"), "b=1");
        assert_eq!(sent(&jar, "http://localhost/"), "c=1");
    }
    #[test]
    fn a_site_cannot_have_endless_cookies() {
        let jar = Jar::default();
        let page = url("https://www.a.test/");
        let count = |jar: &Jar| jar.for_scripts(&page).split("; ").count();
        for number in 0..MOST_FROM_SCRIPTS + 10 {
            jar.set_for_script(&page, &format!("s{number}=1; Domain=a.test"));
        }
        assert_eq!(count(&jar), MOST_FROM_SCRIPTS);
        // Those that exist can still change and go away, and the server can add more.
        jar.set_for_script(&page, "s0=2; Domain=a.test");
        assert!(jar.for_scripts(&page).contains("s0=2"));
        jar.set_for_script(&page, "s0=; Domain=a.test; Max-Age=0");
        assert_eq!(count(&jar), MOST_FROM_SCRIPTS - 1);
        set(&jar, "login=bob");
        assert!(sent(&jar, "https://a.test/").contains("login=bob"));
        for number in 0..MOST_COOKIES + 10 {
            let cookie = HeaderValue::from_str(&format!("h{number}=1")).unwrap();
            jar.set_cookies(&mut [&cookie].into_iter(), &page);
        }
        // The login is only for the other name of the site, but counts as well.
        assert_eq!(count(&jar), MOST_COOKIES - 1);
        jar.set_for_script(&url("https://b.test/"), "other=1");
        assert_eq!(sent(&jar, "https://b.test/"), "other=1");
        // Large ones do not count at all.
        let jar = Jar::default();
        jar.set_for_script(&page, &format!("a={}", "x".repeat(4096)));
        jar.set_for_script(&page, &format!("b=1; Path=/{}", "x".repeat(2000)));
        jar.set_for_script(&page, &format!("c={}", "x".repeat(4000)));
        assert_eq!(count(&jar), 1);
        assert!(jar.for_scripts(&page).starts_with("c="));
    }
}
