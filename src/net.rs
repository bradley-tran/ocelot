//! Fetches pages and files, and remembers cookies.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use blitz_traits::net::{Body, Bytes, Request};
use cookie_store::CookieStore;
use data_url::DataUrl;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use tokio::sync::Semaphore;
use url::Url;

/// Some sites turn away browsers that they do not know, or that are too old.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:160.0) Gecko/20100101 Firefox/160.0";
/// Requests that one server gets at the same time, which is what other browsers allow.
const REQUESTS_PER_HOST: usize = 6;

pub struct Client {
    http: reqwest::Client,
    jar: Arc<Jar>,
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
}

pub struct Response {
    /// Where the answer came from, which can differ from the address that was asked for.
    pub url: Url,
    pub body: Bytes,
    /// The status if the server reported a problem. The body then explains it.
    pub problem: Option<StatusCode>,
}

impl Client {
    pub fn new(jar: Jar) -> Result<Self, String> {
        let jar = Arc::new(jar);
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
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
        let found = |body| Response {
            url: url.clone(),
            body,
            problem: None,
        };
        match url.scheme() {
            "data" => {
                let data = DataUrl::process(url.as_str()).map_err(|error| format!("{error:?}"))?;
                let (body, _) = data.decode_to_vec().map_err(|error| format!("{error:?}"))?;
                Ok(found(body.into()))
            }
            "file" => {
                let path = url.to_file_path().map_err(|()| "it is not a local file")?;
                let body = fs::read(path).map_err(|error| error.to_string())?;
                Ok(found(body.into()))
            }
            _ => self.fetch_http(request).await.map_err(|e| cause(&e)),
        }
    }

    async fn fetch_http(&self, request: Request) -> Result<Response, reqwest::Error> {
        let host = request.url.host_str().unwrap_or_default().to_owned();
        let limit = lock(&self.hosts)
            .entry(host)
            .or_insert_with(|| Arc::new(Semaphore::new(REQUESTS_PER_HOST)))
            .clone();
        // This only fails for a semaphore that was closed, and nothing closes these.
        let _permit = limit.acquire().await.ok();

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
        let response = http.send().await?;
        let status = response.status();
        Ok(Response {
            url: response.url().clone(),
            problem: (!status.is_success()).then_some(status),
            body: response.bytes().await?,
        })
    }

    /// What went wrong with storing cookies since the last time this was called, if anything.
    pub fn cookie_problem(&self) -> Option<String> {
        lock(&self.jar.problem).take()
    }
}

/// Explains a failed request by its underlying cause, such as a name that does not exist.
fn cause(error: &reqwest::Error) -> String {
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
        let dir = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let data = dir("XDG_DATA_HOME").or_else(|| Some(dir("HOME")?.join(".local/share")));
        match data {
            Some(data) => Self::open(data.join("ocelot/cookies.json")),
            None => Self::failed("there is no home folder"),
        }
    }

    /// A file that cannot be read is left alone, and cookies are then only kept in memory.
    pub fn open(file: PathBuf) -> Self {
        match read(&file) {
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
}

impl reqwest::cookie::CookieStore for Jar {
    fn set_cookies(&self, headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let headers: Vec<_> = headers
            .filter_map(|header| std::str::from_utf8(header.as_bytes()).ok())
            .collect();
        let add = |cookies: &mut CookieStore| {
            for header in &headers {
                // Browsers ignore cookies that are malformed or meant for another site.
                let _ = cookies.parse(header, url);
            }
        };
        add(&mut lock(&self.cookies));
        if let Some(file) = &self.file
            && let Err(error) = update(file, add)
        {
            *lock(&self.problem) = Some(format!("Could not save cookies: {error}"));
        }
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

fn read(file: &Path) -> Result<CookieStore, String> {
    match File::open(file) {
        Ok(file) => cookie_store::serde::json::load(BufReader::new(file))
            .map_err(|error| format!("the file is damaged: {error}")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(CookieStore::default()),
        Err(error) => Err(error.to_string()),
    }
}

/// Changes the cookies in a file. It is read again first, because another window may have changed
/// it, and replaced as a whole, so that a crash cannot leave half of it.
fn update(file: &Path, change: impl Fn(&mut CookieStore)) -> Result<(), String> {
    let explain = |error: io::Error| error.to_string();
    let dir = file.parent().ok_or("it has no folder")?;
    if !dir.exists() {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(dir).map_err(explain)?;
    }
    // Cookies give access to the user's accounts, so nobody else may read them.
    let create = |path: &Path| {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)
    };
    // Held until this function returns.
    let guard = create(&file.with_extension("lock")).map_err(explain)?;
    guard.lock().map_err(explain)?;

    let mut cookies = read(file)?;
    let before = to_json(&cookies)?;
    change(&mut cookies);
    let after = to_json(&cookies)?;
    if after != before {
        let new = file.with_extension("new");
        let mut output = create(&new).map_err(explain)?;
        output.write_all(&after).map_err(explain)?;
        output.sync_all().map_err(explain)?;
        fs::rename(new, file).map_err(explain)?;
    }
    Ok(())
}

/// Leaves out cookies that sites only want kept until the browser quits.
fn to_json(cookies: &CookieStore) -> Result<Vec<u8>, String> {
    let mut json = Vec::new();
    cookie_store::serde::json::save(cookies, &mut json).map_err(|error| error.to_string())?;
    Ok(json)
}

/// Data behind these locks stays valid even if a thread crashed while it held one.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::cookie::CookieStore as _;

    const KEPT: &str = "; Max-Age=3600";

    /// A path in a new folder that is deleted at the end of the test.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let dir = format!("ocelot-test-{}-{name}", std::process::id());
            Self(std::env::temp_dir().join(dir))
        }
        fn file(&self) -> PathBuf {
            self.0.join("data/cookies.json")
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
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
        let jar = Jar::open(temp.file());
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

        let jar = Jar::open(temp.file());
        assert_eq!(sent(&jar, "https://a.test/x"), "login=bob");
        assert_eq!(sent(&jar, "http://a.test/x"), "", "it is a secure cookie");
        // Logging out removes the cookie from the file too.
        set(&jar, "login=; Max-Age=0");
        assert_eq!(sent(&Jar::open(temp.file()), "https://a.test/x"), "");
    }

    #[test]
    fn two_windows_keep_each_others_cookies() {
        let temp = Temp::new("windows");
        let (one, two) = (Jar::open(temp.file()), Jar::open(temp.file()));
        set(&one, &format!("a=1{KEPT}"));
        set(&two, &format!("b=2{KEPT}"));
        let both = sent(&Jar::open(temp.file()), "https://a.test/");
        assert!(both.contains("a=1") && both.contains("b=2"), "{both}");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_cookies() {
        use std::os::unix::fs::PermissionsExt;
        let temp = Temp::new("private");
        set(&Jar::open(temp.file()), &format!("a=1{KEPT}"));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&temp.file()), 0o600);
        assert_eq!(mode(temp.file().parent().unwrap()), 0o700);
    }

    #[test]
    fn a_damaged_file_is_reported_and_left_alone() {
        let temp = Temp::new("damaged");
        fs::create_dir_all(temp.file().parent().unwrap()).unwrap();
        fs::write(temp.file(), "not cookies").unwrap();
        let jar = Jar::open(temp.file());
        assert!(lock(&jar.problem).take().unwrap().contains("damaged"));
        set(&jar, &format!("a=1{KEPT}"));
        assert_eq!(sent(&jar, "https://a.test/"), "a=1");
        assert_eq!(fs::read_to_string(temp.file()).unwrap(), "not cookies");
    }
}
