//! Fetches pages and files, and remembers cookies.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use blitz_traits::net::{Body, Bytes, Request};
use cookie_store::{Cookie, CookieDomain, CookieStore};
use data_url::DataUrl;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{StatusCode, Version};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use url::Url;

use crate::files;
use crate::policy::is_local_ip;
use crate::storage::site_name;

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

pub struct Client {
    http: reqwest::Client,
    jar: Arc<Jar>,
    hosts: Mutex<HashMap<String, Host>>,
}

struct Host {
    limit: Arc<Semaphore>,
    is_fast: bool,
}

pub struct Response {
    /// Where the answer came from, which can differ from the address that was asked for.
    pub url: Url,
    pub body: Bytes,
    /// What the server says it is, such as `text/html`. Empty if it does not say.
    pub kind: String,
    /// The status if the server reported a problem. The body then explains it.
    pub problem: Option<StatusCode>,
    /// Whether it comes from the user's own computer or network.
    pub is_local: bool,
}

/// What all connections have in common.
pub fn http() -> reqwest::ClientBuilder {
    reqwest::Client::builder().user_agent(USER_AGENT)
}

impl Client {
    pub fn new(jar: Jar) -> Result<Self, String> {
        let jar = Arc::new(jar);
        let http = http()
            .cookie_provider(jar.clone())
            .build()
            .map_err(|error| format!("could not set up the network: {}", cause(&error)))?;
        Ok(Self {
            http,
            jar,
            hosts: Mutex::default(),
        })
    }

    pub async fn fetch(&self, request: Request) -> Result<Response, String> {
        let url = request.url.clone();
        let found = |body, kind: &str| Response {
            url: url.clone(),
            body,
            kind: essence(kind),
            problem: None,
            is_local: true,
        };
        match url.scheme() {
            "data" => {
                let (kind, body) = decode_data(&url)?;
                Ok(found(body.into(), &kind))
            }
            "file" => {
                let path = url.to_file_path().map_err(|()| "it is not a local file")?;
                let body = fs::read(&path).map_err(|error| error.to_string())?;
                let ending = path.extension().and_then(|ending| ending.to_str());
                let is_page =
                    ending.is_some_and(|ending| ["html", "htm", "xhtml"].contains(&ending));
                Ok(found(body.into(), if is_page { "text/html" } else { "" }))
            }
            _ => self.fetch_http(request).await,
        }
    }

    async fn fetch_http(&self, request: Request) -> Result<Response, String> {
        let _permit = self.permit(&request.url).await;
        let mut http = self
            .http
            .request(request.method, request.url)
            .headers(request.headers);
        if let Some(content_type) = request.content_type {
            http = http.header(CONTENT_TYPE, content_type);
        }
        if let Body::Bytes(body) = request.body {
            http = http.body(body);
        }
        let mut response = http.send().await.map_err(|error| cause(&error))?;
        self.note_version(response.url(), response.version());
        let status = response.status();
        let address = response.remote_addr();
        let kind = response.headers().get(CONTENT_TYPE);
        let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        Ok(Response {
            kind: essence(kind),
            is_local: address.is_some_and(|address| is_local_ip(address.ip())),
            url: response.url().clone(),
            problem: (!status.is_success()).then_some(status),
            body: read_body(&mut response).await?.into(),
        })
    }

    /// Waits until a server can take another request.
    pub async fn permit(&self, url: &Url) -> Option<OwnedSemaphorePermit> {
        let host = url.host_str().unwrap_or_default().to_owned();
        let limit = lock(&self.hosts)
            .entry(host)
            .or_insert_with(|| Host {
                limit: Arc::new(Semaphore::new(REQUESTS_PER_HOST)),
                is_fast: false,
            })
            .limit
            .clone();
        // This only fails for a semaphore that was closed, and nothing closes these.
        limit.acquire_owned().await.ok()
    }

    /// Takes note of what a server can do from the way that it has answered.
    pub fn note_version(&self, url: &Url, version: Version) {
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

/// A compressed answer can grow to a thousand times its size, so this stops when it is too much.
async fn read_body(response: &mut reqwest::Response) -> Result<Vec<u8>, String> {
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

/// The type and content of a `data:` address.
/// A content type without its details, such as the character set.
fn essence(content_type: &str) -> String {
    let essence = content_type.split(';').next().unwrap_or_default();
    essence.trim().to_ascii_lowercase()
}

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
    use reqwest::cookie::CookieStore as _;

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
