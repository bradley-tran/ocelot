//! Decides what pages may get from servers, and gets it for them.
//!
//! Requests carry the user's cookies and come from the user's network, so a page could use them to
//! read what others only show to the user. The rules here are the ones that all browsers have.
//! Ocelot applies them itself, because the process of a page may have been taken over.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use blitz_traits::net::{Body, Bytes, Request};
use reqwest::cookie::CookieStore as _;
use reqwest::header::{self, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Response, StatusCode, Upgraded};
use tokio::time::timeout;
use url::Url;

use crate::avif;
use crate::blocker::Blocker;
use crate::cache::{Cache, Head, LARGEST, Slot};
use crate::early::Early;
use crate::forms::referer;
use crate::net::turns::{MOST_PATIENCE, Turn};
use crate::net::{
    self, Client, Jar, MAX_BODY, MAX_REDIRECTS, add_part, cause, comes_from_near, essence, lock,
    loses_body, redirect_target, sending_time,
};
use crate::proxy;
use crate::reach::{OwnNetwork, is_local};
use crate::sockets::Handshake;
use crate::storage::site_name;
use crate::uploads::Sent;
use crate::wire::{
    Answer, Connect, Credentials, Fetch, Glimpse, Kind, Listen, Purpose, Reuse, SocketNews,
};

/// How long a server may take to send the next part of an answer.
const PATIENCE: Duration = Duration::from_secs(10);
/// The same for scripts, because most pages are of no use without them.
const SCRIPT_PATIENCE: Duration = Duration::from_secs(30);
/// The same for data. Some servers only answer when there is news.
const DATA_PATIENCE: Duration = Duration::from_secs(100);
/// The same for a script that reads the answer while it arrives. Such answers can have long breaks.
const REST_PATIENCE: Duration = Duration::from_secs(5 * 60);
/// How long it may take to open a connection that stays open.
const SOCKET_LIMIT: Duration = Duration::from_secs(30);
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
/// A request with one of these is about more than the file. The last one is a login, and what is
/// only for people who have one should not lie around.
const CONDITIONS: [HeaderName; 7] = [
    header::IF_MATCH,
    header::IF_MODIFIED_SINCE,
    header::IF_NONE_MATCH,
    header::IF_RANGE,
    header::IF_UNMODIFIED_SINCE,
    header::RANGE,
    header::AUTHORIZATION,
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

/// Why a page does not get something that is on the lists of ads and trackers.
pub const BLOCKED: &str = "blocked as an ad or tracker";

/// What a server says about the ties of its page with others that have opened its window or that are in
/// windows which it opens. Browsers know this as `Cross-Origin-Opener-Policy`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ties {
    Any,
    /// Only to windows that it opens itself.
    Opened,
    /// Only to pages of the same site that say the same.
    Own,
    /// The same as `Opened`, but not even pages of the same site can open it and keep a tie to it.
    Fresh,
}

impl Ties {
    pub fn parse(header: &str) -> Self {
        match header.split(';').next().unwrap_or_default().trim() {
            "same-origin" | "same-origin-plus-COEP" => Self::Own,
            "same-origin-allow-popups" => Self::Opened,
            "noopener-allow-popups" => Self::Fresh,
            _ => Self::Any,
        }
    }
}

/// A page as far as its ties to other windows are concerned.
#[derive(Clone, PartialEq, Debug)]
pub struct Stance {
    pub origin: String,
    pub ties: Ties,
}

impl Stance {
    /// Whether a window keeps its ties when it goes from this page to another one. If that `is_first`,
    /// this one is the page that has opened the window.
    pub fn leads_to(&self, next: &Self, is_first: bool) -> bool {
        match (self.ties, next.ties) {
            (_, Ties::Fresh) => false,
            (Ties::Any, Ties::Any) => true,
            (Ties::Opened | Ties::Fresh, Ties::Any) => is_first,
            (one, other) => one == other && self.origin == next.origin,
        }
    }
}

/// A page that asks for something.
#[derive(Clone)]
pub struct Asker {
    pub page: Url,
    /// Whether the page itself comes from the user's own computer or network. Others cannot reach
    /// those, since routers and programs there often trust everyone who can.
    pub is_local: bool,
    /// Whether the user wants everything new.
    pub reuse: Reuse,
    /// The page that the user looks at. It is another one if this page is in a frame.
    pub top: Url,
    /// Set for a page in a frame that belongs to another site than the pages around it. It does not
    /// get to see the user's own cookies, or its site would know where the user goes. These are only
    /// for this frame.
    pub jar: Option<Arc<Jar>>,
    /// Whether the page around it wants it to be treated as if it belonged to no site.
    pub is_nobody: bool,
}

impl Asker {
    /// A page that the user has opened.
    pub fn new(page: Url, is_local: bool, reuse: Reuse) -> Self {
        Self {
            top: page.clone(),
            page,
            is_local,
            reuse,
            jar: None,
            is_nobody: false,
        }
    }

    pub fn jar<'a>(&'a self, client: &'a Client) -> &'a Jar {
        self.jar.as_deref().unwrap_or(client.jar())
    }

    /// What another page may know about this one.
    pub fn seen_by(&self, other: &Self) -> Glimpse {
        let origin = self.origin();
        if origin == other.origin() && origin != "null" {
            Glimpse::Address(self.page.to_string())
        } else {
            Glimpse::Hidden
        }
    }

    /// The site of the page, as others get to know it.
    pub fn origin(&self) -> String {
        if self.is_nobody {
            "null".into()
        } else {
            self.page.origin().ascii_serialization()
        }
    }
}

/// Gets things for pages.
pub struct Gate {
    pub client: Client,
    cache: Cache,
    pub blocker: Arc<Blocker>,
    /// What servers have allowed, and until when.
    allowed: Mutex<HashMap<String, Instant>>,
    /// What was asked for while a page was still arriving.
    pub early: Early,
    /// Whether to tell about every request.
    pub shows_log: bool,
}

/// What a server has answered, or a copy from an earlier time.
struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    content: Content,
    /// Where to keep it, if it can be used again.
    place: Option<(Slot, Head)>,
}

enum Content {
    Kept(Vec<u8>),
    /// Still on its way.
    Coming(Response, Turn),
}

/// The part of an answer that has not arrived yet.
pub struct Arriving {
    response: Response,
    turn: Turn,
    /// How long the server may take for the next part.
    patience: Duration,
    /// Where to keep the answer once it is complete, and what is there of it.
    place: Option<(Slot, Head, Vec<u8>)>,
    size: usize,
    note: Option<Note>,
}

/// What people who write pages get to know about a request.
struct Note {
    start: Instant,
    what: String,
    how: &'static str,
    status: u16,
}

impl Note {
    /// Says how large the answer was, or what went wrong.
    fn log(&self, result: Result<usize, &str>) {
        let Self {
            what, how, status, ..
        } = self;
        let time = self.start.elapsed().as_millis();
        match result {
            Ok(size) => eprintln!("net: {time} ms, {status}, {} kB, {how}{what}", size >> 10),
            Err(error) => eprintln!("net: {time} ms, {error}, {what}"),
        }
    }
}

impl Arriving {
    /// The next part, or nothing if the answer is complete.
    pub async fn next(&mut self) -> Result<Option<Bytes>, String> {
        let part = self.turn.hear(self.patience, self.response.chunk()).await;
        let part = in_time(part);
        match &part {
            Ok(Some(part)) => {
                self.size += part.len();
                if self.size > LARGEST {
                    if let Some((slot, ..)) = self.place.take() {
                        slot.save(None, Vec::new());
                    }
                } else if let Some((.., body)) = &mut self.place {
                    body.extend_from_slice(part);
                }
            }
            Ok(None) => {
                if let Some((slot, head, body)) = self.place.take() {
                    slot.save(Some(head), body);
                }
                self.log(Ok(self.size));
            }
            Err(error) => self.log(Err(error)),
        }
        part
    }

    async fn all(mut self) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        while let Some(part) = self.next().await? {
            add_part(&mut body, &part)?;
        }
        Ok(body)
    }

    fn log(&self, result: Result<usize, &str>) {
        if let Some(note) = &self.note {
            note.log(result);
        }
    }
}

/// One request on its way through redirects.
struct Trip<'a> {
    asker: &'a Asker,
    purpose: Purpose,
    kind: Kind,
    credentials: Credentials,
    reuse: Reuse,
    method: Method,
    url: Url,
    headers: HeaderMap,
    body: Vec<u8>,
    is_watched: bool,
    sent: Sent,
    /// The site that asks, as the server gets to know it.
    origin: String,
    /// Whether it has been at a server other than the page's own.
    is_foreign: bool,
    /// Whether all servers so far belong to the page's site.
    is_same_site: bool,
    /// How it was answered, for people who write pages.
    how: &'static str,
    /// The last message that the page has got from there, if it wants the ones after that. Scripts
    /// have no say in this, so it does not need permission.
    last_event: Option<HeaderValue>,
    /// Whether the last server could not be reached.
    is_lost: bool,
}

impl Gate {
    pub fn new(client: Client, cache: Cache, blocker: Arc<Blocker>) -> Self {
        Self {
            client,
            cache,
            blocker,
            allowed: Mutex::default(),
            early: Early::default(),
            shows_log: false,
        }
    }

    /// Gets something for a page, if the page may have it.
    pub async fn fetch(&self, asker: &Asker, fetch: Fetch) -> Result<Answer, String> {
        match self.early.take(asker, &fetch).await {
            Some(result) => result,
            None => self.fetch_now(asker, fetch).await,
        }
    }

    pub async fn fetch_now(&self, asker: &Asker, fetch: Fetch) -> Result<Answer, String> {
        let limit = match fetch.kind {
            Kind::Image | Kind::Style | Kind::Font => MOST_PATIENCE,
            Kind::Script | Kind::Data | Kind::Notice | Kind::Socket | Kind::Frame => Duration::MAX,
        };
        let note = self.note(&fetch);
        let is_picture = fetch.kind == Kind::Image;
        let mut trip = Trip::new(asker, fetch)?;
        let work = async {
            let (mut answer, arriving) = self.follow(&mut trip).await?;
            if let Some(arriving) = arriving {
                answer.body = arriving.all().await?;
                answer.is_whole = true;
            }
            Ok::<_, String>(answer)
        };
        let mut result = timeout(limit, work)
            .await
            .unwrap_or_else(|_| Err("the server took too long".into()));
        if let Some(mut note) = note {
            note.how = trip.how;
            match &result {
                Ok(answer) => {
                    note.status = answer.status;
                    note.log(Ok(answer.body.len()));
                }
                Err(error) => note.log(Err(error)),
            }
        }
        if is_picture
            && let Ok(answer) = &mut result
            && let Some(png) = avif::to_png(&answer.body, self.shows_log).await
        {
            answer.body = png;
        }
        result
    }

    /// The same, but does not wait for the whole answer. Also counts how much of a large request has
    /// been sent.
    pub async fn open(
        &self,
        asker: &Asker,
        fetch: Fetch,
        sent: Sent,
    ) -> Result<(Answer, Option<Arriving>), String> {
        if let Some(result) = self.early.take(asker, &fetch).await {
            return Ok((result?, None));
        }
        let note = self.note(&fetch);
        let mut trip = Trip::new(asker, fetch)?;
        trip.sent = sent;
        let mut result = self.follow(&mut trip).await;
        if let Some(mut note) = note {
            note.how = trip.how;
            match &mut result {
                Ok((answer, arriving)) => {
                    note.status = answer.status;
                    match arriving {
                        Some(arriving) => arriving.note = Some(note),
                        None => note.log(Ok(answer.body.len())),
                    }
                }
                Err(error) => note.log(Err(error)),
            }
        }
        if let Ok((_, Some(arriving))) = &mut result {
            arriving.patience = REST_PATIENCE;
        }
        result
    }

    /// Starts to write down how a request goes, if someone wants to know.
    fn note(&self, fetch: &Fetch) -> Option<Note> {
        self.shows_log.then(|| Note {
            start: Instant::now(),
            what: format!("{} {:.150}", fetch.method, fetch.url),
            how: "",
            status: 0,
        })
    }

    /// Opens a connection that stays open, if the page may have it. Also gives the protocol that
    /// the server has chosen, or an empty text.
    pub async fn connect(
        &self,
        asker: &Asker,
        wish: &Connect,
    ) -> Result<(Upgraded, String), String> {
        let start = Instant::now();
        let result = timeout(SOCKET_LIMIT, self.shake_hands(asker, wish)).await;
        let result = result.unwrap_or_else(|_| Err("the server took too long".into()));
        if self.shows_log {
            let time = start.elapsed().as_millis();
            let how = result.as_ref().map_or_else(String::as_str, |_| "connected");
            eprintln!("net: {time} ms, {how}, {:.150}", wish.url);
        }
        result
    }

    async fn shake_hands(
        &self,
        asker: &Asker,
        wish: &Connect,
    ) -> Result<(Upgraded, String), String> {
        let mut url = Url::parse(&wish.url).map_err(|error| error.to_string())?;
        let scheme = match url.scheme() {
            "ws" => "http",
            "wss" => "https",
            other => return Err(format!("connections cannot use {other}: addresses")),
        };
        // This cannot fail between these.
        let _ = url.set_scheme(scheme);
        let trip = Trip::new(
            asker,
            Fetch {
                id: wish.id,
                is_watched: false,
                in_parts: false,
                method: "GET".into(),
                url: url.into(),
                headers: Vec::new(),
                body: Vec::new(),
                purpose: Purpose::Data,
                kind: Kind::Socket,
                credentials: Credentials::Always,
                reuse: Reuse::Never,
            },
        )?;
        trip.check_address()?;
        // Lists know these connections by the start of their address.
        let mut address = trip.url.clone();
        let is_safe = address.scheme() == "https";
        let _ = address.set_scheme(if is_safe { "wss" } else { "ws" });
        let is_blocked = self
            .blocker
            .blocks(&asker.top, &asker.page, &address, trip.kind);
        if is_blocked.await {
            return Err(BLOCKED.into());
        }

        let mut request = reqwest::Request::new(Method::GET, trip.url.clone());
        let headers = request.headers_mut();
        let handshake = Handshake::new(&wish.protocols)?;
        handshake.ask(headers)?;
        // There is no other permission than this: the server has to look at who asks.
        let origin = HeaderValue::from_str(&trip.origin).map_err(|error| error.to_string())?;
        headers.insert(header::ORIGIN, origin);
        let with_cookies = trip.takes_cookies();
        let jar = asker.jar(&self.client);
        if with_cookies && let Some(cookies) = jar.cookies(&trip.url) {
            headers.insert(header::COOKIE, cookies);
        }
        if let Some(login) = self.login(&trip) {
            headers.insert(header::AUTHORIZATION, login);
        }
        let permit = self.client.permit(&trip.url).await;
        let response = self.client.send_lasting(request, asker.is_local).await?;
        drop(permit);
        if with_cookies {
            let mut cookies = response.headers().get_all(header::SET_COOKIE).iter();
            jar.set_cookies(&mut cookies, &trip.url);
        }
        let protocol = handshake.check(response.status(), response.headers())?;
        let connection = response.upgrade().await.map_err(|error| cause(&error))?;
        Ok((connection, protocol))
    }

    /// Asks for an answer that does not have to end, if the page may read it. Gives the address that
    /// it came from in the end, or why there is nothing to listen to.
    pub async fn listen(
        &self,
        asker: &Asker,
        wish: &Listen,
    ) -> Result<(Response, Url), SocketNews> {
        let start = Instant::now();
        let mut is_lost = false;
        let result = self.tune_in(asker, wish, &mut is_lost).await;
        if self.shows_log {
            let time = start.elapsed().as_millis();
            let how = result.as_ref().map_or_else(String::as_str, |_| "listening");
            eprintln!("net: {time} ms, {how}, {:.150}", wish.url);
        }
        result.map_err(|error| {
            if is_lost && error != OwnNetwork.to_string() {
                SocketNews::Lost(error)
            } else {
                SocketNews::Refused(error)
            }
        })
    }

    async fn tune_in(
        &self,
        asker: &Asker,
        wish: &Listen,
        is_lost: &mut bool,
    ) -> Result<(Response, Url), String> {
        let fetch = Fetch {
            id: wish.id,
            is_watched: false,
            in_parts: false,
            method: "GET".into(),
            url: wish.url.clone(),
            headers: vec![("Accept".into(), "text/event-stream".into())],
            body: Vec::new(),
            purpose: Purpose::Data,
            kind: Kind::Data,
            credentials: wish.credentials,
            reuse: Reuse::Never,
        };
        let mut trip = Trip::new(asker, fetch)?;
        if !wish.last.is_empty() {
            trip.last_event = HeaderValue::from_bytes(wish.last.as_bytes()).ok();
        }
        for _ in 0..MAX_REDIRECTS {
            let step = self.step(&mut trip).await;
            *is_lost = trip.is_lost;
            let Some(reply) = step? else { continue };
            if reply.status != StatusCode::OK {
                return Err(format!("the server answered {}", reply.status));
            }
            let kind = reply.headers.get(header::CONTENT_TYPE);
            let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
            if essence(kind) != "text/event-stream" {
                return Err(format!("the server has sent {kind:?} instead of messages"));
            }
            if let Content::Coming(response, _) = reply.content {
                return Ok((response, trip.url));
            }
        }
        Err("the server sends the request in circles".into())
    }

    /// Gets a page that another one wants to show in a frame, if that may be there. The pages around it
    /// start with the outermost one.
    pub async fn open_frame(
        &self,
        asker: &Asker,
        around: &[Url],
        request: Request,
    ) -> Result<net::Response, String> {
        let Request {
            url,
            method,
            headers,
            content_type,
            body,
            ..
        } = request;
        let headers = headers.iter().filter_map(|(name, value)| {
            let value = value.to_str().ok()?;
            Some((name.to_string(), value.to_owned()))
        });
        let content_type = content_type.map(|kind| ("content-type".to_owned(), kind));
        let fetch = Fetch {
            id: 0,
            is_watched: false,
            in_parts: false,
            method: method.to_string(),
            url: url.into(),
            headers: headers.chain(content_type).collect(),
            body: match body {
                Body::Bytes(body) => body.into(),
                _ => Vec::new(),
            },
            purpose: Purpose::Frame,
            kind: Kind::Frame,
            credentials: Credentials::Always,
            reuse: Reuse::Allowed,
        };
        let note = self.note(&fetch);
        let mut trip = Trip::new(asker, fetch)?;
        let result = self.follow_frame(&mut trip, around).await;
        if let Some(mut note) = note {
            match &result {
                Ok(response) => {
                    note.status = response.problem.map_or(200, |status| status.as_u16());
                    note.how = "for a frame, ";
                    note.log(Ok(response.body.size.unwrap_or(0) as usize));
                }
                Err(error) => note.log(Err(error)),
            }
        }
        result
    }

    async fn follow_frame(
        &self,
        trip: &mut Trip<'_>,
        around: &[Url],
    ) -> Result<net::Response, String> {
        for _ in 0..MAX_REDIRECTS {
            let Some(reply) = self.step(trip).await? else {
                continue;
            };
            if !may_be_framed(&reply.headers, &trip.url, around) {
                return Err("the site does not allow this page to show it".into());
            }
            if let Content::Coming(response, _) = reply.content {
                return Ok(net::Response::new(trip.url.clone(), response));
            }
        }
        Err("the server sends the request in circles".into())
    }

    /// Asks the current server, if the page may do that and read the answer. Gives nothing if the
    /// server sends the request on.
    async fn step(&self, trip: &mut Trip<'_>) -> Result<Option<Reply>, String> {
        trip.check_address()?;
        let Asker { page, top, .. } = trip.asker;
        if self.blocker.blocks(top, page, &trip.url, trip.kind).await {
            return Err(BLOCKED.into());
        }
        // How fast a request is sent would tell the page something about the other site.
        if trip.needs_permission() && (!trip.is_simple() || trip.is_watched) {
            self.ask_first(trip).await?;
        }
        let reply = self.ask(trip).await;
        trip.is_lost = reply.is_err();
        let reply = reply?;
        if trip.needs_permission() {
            trip.check_permission(&reply.headers)?;
        }
        if let Some(target) = redirect_target(reply.status, &reply.headers, &trip.url)? {
            if let Some((slot, head)) = reply.place {
                slot.save(Some(head), Vec::new());
            }
            trip.go_on(reply.status, target);
            return Ok(None);
        }
        Ok(Some(reply))
    }

    /// Goes where servers send a request, until one of them answers. Also gives the rest of the
    /// answer if it was not here already.
    async fn follow(&self, trip: &mut Trip<'_>) -> Result<(Answer, Option<Arriving>), String> {
        for _ in 0..MAX_REDIRECTS {
            if trip.url.scheme() == "file" {
                return Ok((trip.read_file()?, None));
            }
            let Some(reply) = self.step(trip).await? else {
                continue;
            };
            if trip.purpose == Purpose::Notice && trip.is_foreign {
                let nothing = Answer {
                    status: 0,
                    url: String::new(),
                    headers: Vec::new(),
                    body: Vec::new(),
                    is_whole: true,
                };
                return Ok((nothing, None));
            }
            let (body, arriving) = match reply.content {
                Content::Kept(body) => (body, None),
                Content::Coming(response, turn) => {
                    let arriving = Arriving {
                        response,
                        turn,
                        patience: trip.patience(),
                        place: reply.place.map(|(slot, head)| (slot, head, Vec::new())),
                        size: 0,
                        note: None,
                    };
                    (Vec::new(), Some(arriving))
                }
            };
            let answer = Answer {
                status: reply.status.as_u16(),
                url: trip.url.to_string(),
                headers: trip.visible_headers(&reply.headers),
                body,
                is_whole: arriving.is_none(),
            };
            return Ok((answer, arriving));
        }
        Err("the server sends the request in circles".into())
    }

    /// Asks the current server, unless there is a copy of its answer that is still good.
    async fn ask(&self, trip: &mut Trip<'_>) -> Result<Reply, String> {
        let with_cookies = trip.takes_cookies();
        let mut headers = trip.headers.clone();
        headers.extend(trip.introduction());
        let jar = trip.asker.jar(&self.client);
        if with_cookies && let Some(cookies) = jar.cookies(&trip.url) {
            headers.insert(header::COOKIE, cookies);
        }
        if !headers.contains_key(header::AUTHORIZATION)
            && let Some(login) = self.login(trip)
        {
            headers.insert(header::AUTHORIZATION, login);
        }
        // The answer to a question like "has it changed?" is only for who has asked.
        let has_own_cookies = trip.asker.jar.is_some() && headers.contains_key(header::COOKIE);
        let is_plain = trip.method == Method::GET
            && trip.reuse != Reuse::Never
            && !has_own_cookies
            // Pages are always new, whether they are in a frame or not.
            && trip.purpose != Purpose::Frame
            && !CONDITIONS.iter().any(|name| headers.contains_key(name));
        let site = site_name(&trip.asker.top);
        let variant = trip.variant(trip.needs_permission(), with_cookies);
        let slot = if is_plain {
            self.cache.slot(&site, &variant, &trip.url).await
        } else {
            None
        };
        let mut kept = match &slot {
            Some(slot) if trip.reuse < Reuse::Renewed => slot.read(&headers).await,
            _ => None,
        };
        if trip.reuse == Reuse::Allowed
            && let Some(kept) = kept.take_if(|kept| kept.is_good())
        {
            trip.how = "reused, ";
            return Ok(Reply {
                status: kept.status(),
                headers: kept.headers(),
                content: Content::Kept(kept.body),
                place: None,
            });
        }

        let mut request = reqwest::Request::new(trip.method.clone(), trip.url.clone());
        *request.headers_mut() = headers.clone();
        if let Some(kept) = &kept {
            kept.compare(request.headers_mut());
        }
        // Whoever keeps files between here and the server should not use them either.
        let demand = match trip.reuse {
            Reuse::Allowed => None,
            Reuse::Checked => Some("max-age=0"),
            Reuse::Renewed | Reuse::Never => Some("no-cache"),
        };
        if let Some(demand) = demand {
            let entry = request.headers_mut().entry(header::CACHE_CONTROL);
            entry.or_insert(HeaderValue::from_static(demand));
        }
        let mut sending = None;
        if !trip.is_reading() {
            let (body, count) = self
                .client
                .uploads
                .body(trip.body.clone().into(), trip.sent.clone());
            *request.body_mut() = Some(body);
            sending = count;
        }
        let (response, turn) = self.send(trip, request).await?;
        drop(sending);
        let status = response.status();
        if with_cookies {
            let mut cookies = response.headers().get_all(header::SET_COOKIE).iter();
            jar.set_cookies(&mut cookies, &trip.url);
        }
        if !trip.is_reading() && (status.is_success() || status.is_redirection()) {
            let variants = [false, true].map(|with_origin| {
                [false, true].map(|with_cookies| trip.variant(with_origin, with_cookies))
            });
            self.cache.forget(&site, variants.as_flattened(), &trip.url);
        }

        // People who work on a server of their own want to see their changes at once.
        let may_guess = !comes_from_near(&response);
        trip.how = "";
        if status == StatusCode::NOT_MODIFIED
            && let Some(mut kept) = kept
        {
            trip.how = "unchanged, ";
            let head = kept.renew(&headers, response.headers(), may_guess);
            if let Some(slot) = slot {
                slot.save(head, kept.body.clone());
            }
            return Ok(Reply {
                status: kept.status(),
                headers: kept.headers(),
                content: Content::Kept(kept.body),
                place: None,
            });
        }
        let place = slot.and_then(|slot| {
            match Head::of(&slot, &headers, status, response.headers(), may_guess) {
                Some(head) => Some((slot, head)),
                // The server may be fine again soon, and the old copy too.
                None if status.is_server_error() => None,
                None => {
                    slot.save(None, Vec::new());
                    None
                }
            }
        });
        Ok(Reply {
            status,
            headers: response.headers().clone(),
            content: Content::Coming(response, turn),
            place,
        })
    }

    /// The login of the user, if the page asks its own server and may use it.
    fn login(&self, trip: &Trip<'_>) -> Option<HeaderValue> {
        // Pages in the frames of other sites do not get to know who the user is.
        let is_own = !trip.is_foreign && trip.asker.jar.is_none() && trip.takes_cookies();
        self.client.logins.header(&trip.url).filter(|_| is_own)
    }

    async fn send(
        &self,
        trip: &Trip<'_>,
        request: reqwest::Request,
    ) -> Result<(Response, Turn), String> {
        let turn = self.client.turn(&trip.url, trip.kind).await;
        let _permit = self.client.permit(&trip.url).await;
        let answer = self.client.send(request, trip.asker.is_local);
        let response = in_time(turn.hear(trip.patience(), answer).await)?;
        Ok((response, turn))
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

        let mut request = reqwest::Request::new(Method::OPTIONS, url.clone());
        let headers = request.headers_mut();
        *headers = trip.introduction();
        let text = |text: &str| HeaderValue::from_str(text).map_err(|error| error.to_string());
        let wanted = text(method.as_str())?;
        headers.insert(header::ACCESS_CONTROL_REQUEST_METHOD, wanted);
        if !names.is_empty() {
            headers.insert(header::ACCESS_CONTROL_REQUEST_HEADERS, text(&names)?);
        }
        let (response, _) = self.send(trip, request).await?;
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
            kind,
            credentials,
            reuse,
            is_watched,
            id: _,
            in_parts: _,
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
            kind,
            credentials,
            reuse: reuse.max(asker.reuse).max(demanded_reuse(&headers)),
            method,
            url,
            headers,
            body,
            is_watched,
            sent: Sent::default(),
            origin: asker.origin(),
            is_foreign: asker.is_nobody,
            is_same_site: true,
            how: "",
            last_event: None,
            is_lost: false,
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
        let host = self.url.host_str().unwrap_or_default();
        let is_proxy = proxy::is_at_name(host) && self.asker.page.host_str() != Some(host);
        if !self.asker.is_local && (is_local(&self.url) || is_proxy) {
            return Err("pages on the internet cannot reach your own network".into());
        }
        Ok(())
    }

    /// Only a local page can show other local files, and even that cannot read them.
    fn read_file(&self) -> Result<Answer, String> {
        // Fonts from other sites need permission, but a page only shows them.
        let is_shown = self.purpose == Purpose::Part || self.kind == Kind::Font;
        if self.asker.page.scheme() != "file" || !is_shown {
            return Err("local files are off limits to pages like this".into());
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
            is_whole: true,
        })
    }

    /// Whether the server gets a say in whether the page may read the answer.
    fn needs_permission(&self) -> bool {
        self.purpose == Purpose::Data && self.is_foreign
    }

    fn is_reading(&self) -> bool {
        matches!(self.method, Method::GET | Method::HEAD)
    }

    fn takes_cookies(&self) -> bool {
        // A frame can go to another site, and has cookies of its own there.
        let has_jar = self.purpose == Purpose::Frame && self.asker.jar.is_some();
        (self.is_same_site || has_jar)
            && match (self.purpose, self.credentials) {
                (Purpose::Part | Purpose::Frame, _) | (_, Credentials::Always) => true,
                (_, Credentials::SameOrigin) => !self.is_foreign,
                (_, Credentials::Never) => false,
            }
    }

    /// Tells copies apart that not everyone who asks may get, although servers often forget to say
    /// so.
    fn variant(&self, with_origin: bool, with_cookies: bool) -> String {
        let origin = if with_origin { &self.origin } else { "" };
        let is_local = self.asker.is_local;
        // What is kept for a page with cookies of its own was asked for without any.
        let with_cookies = with_cookies && self.asker.jar.is_none();
        format!("{origin} {with_cookies} {is_local}")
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
        if let Some(last) = &self.last_event {
            headers.insert(HeaderName::from_static("last-event-id"), last.clone());
        }
        if self.purpose == Purpose::Frame {
            // Some servers only send a page if they know that it goes into a frame, or only if not.
            let site = match (self.is_foreign, self.is_same_site) {
                (false, _) => "same-origin",
                (true, true) => "same-site",
                (true, false) => "cross-site",
            };
            for (name, value) in [("dest", "iframe"), ("mode", "navigate"), ("site", site)] {
                let name = HeaderName::try_from(format!("sec-fetch-{name}"));
                headers.extend(name.map(|name| (name, HeaderValue::from_static(value))));
            }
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
        if loses_body(status, &self.method) {
            self.method = Method::GET;
            self.body.clear();
            for name in ["content-type", "content-encoding", "content-language"] {
                self.headers.remove(name);
            }
        }
        self.url = target;
        self.url.set_fragment(None);
        self.look_around();
    }

    /// How long a server may take to send something.
    fn patience(&self) -> Duration {
        let patience = match self.kind {
            Kind::Image | Kind::Style | Kind::Font | Kind::Notice => PATIENCE,
            Kind::Script | Kind::Frame => SCRIPT_PATIENCE,
            Kind::Data | Kind::Socket => DATA_PATIENCE,
        };
        // Before an answer can come, everything has to be sent.
        patience + sending_time(self.body.len())
    }
}

/// What a server has sent, or nothing if it took too long.
fn in_time<T>(result: Option<Result<T, reqwest::Error>>) -> Result<T, String> {
    let result = result.ok_or("the server took too long")?;
    result.map_err(|error| cause(&error))
}

/// What a script says about the use of copies in the headers of its request.
fn demanded_reuse(headers: &HeaderMap) -> Reuse {
    let mut rules = words(headers, &header::CACHE_CONTROL);
    rules.extend(words(headers, &header::PRAGMA));
    let has = |rule: &str| rules.iter().any(|word| word.eq_ignore_ascii_case(rule));
    if has("no-store") {
        Reuse::Never
    } else if has("no-cache") || has("max-age=0") {
        Reuse::Checked
    } else {
        Reuse::Allowed
    }
}

/// The parts of a header that is a list.
pub fn words(headers: &HeaderMap, name: &HeaderName) -> Vec<String> {
    let values = headers.get_all(name).iter();
    let values = values.filter_map(|value| value.to_str().ok());
    let words = values.flat_map(|value| value.split(','));
    let words = words.map(str::trim).filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

/// Whether a server lets other pages show its page in a frame. This keeps them from making the user
/// click on something there without knowing it.
fn may_be_framed(headers: &HeaderMap, url: &Url, around: &[Url]) -> bool {
    let policies = words(headers, &header::CONTENT_SECURITY_POLICY);
    let rules = policies.iter().flat_map(|policy| policy.split(';'));
    let rules = rules.filter_map(|rule| {
        let mut rule = rule.split_ascii_whitespace();
        let name = rule.next()?;
        let is_about_frames = name.eq_ignore_ascii_case("frame-ancestors");
        is_about_frames.then(|| rule.collect::<Vec<_>>())
    });
    let rules: Vec<_> = rules.collect();
    if !rules.is_empty() {
        // This is newer than the other header, and counts instead of it.
        return rules.iter().all(|sources| {
            let is_allowed = |page| sources.iter().any(|source| covers(source, page, url));
            around.iter().all(is_allowed)
        });
    }
    let options = words(headers, &header::X_FRAME_OPTIONS);
    let has = |name: &str| options.iter().any(|word| word.eq_ignore_ascii_case(name));
    let is_same = |page: &Url| page.origin() == url.origin();
    !has("deny") && (!has("sameorigin") || around.iter().all(is_same))
}

/// Whether a page is one of those that a server means by a source such as `https://*.example.com`.
fn covers(source: &str, page: &Url, own: &Url) -> bool {
    let source = source.to_ascii_lowercase();
    let is_safer = |scheme: &str| page.scheme() == scheme || page.scheme() == format!("{scheme}s");
    match source.as_str() {
        "'none'" => return false,
        "'self'" => return page.origin() == own.origin(),
        "*" => return matches!(page.scheme(), "http" | "https"),
        _ => {}
    }
    if let Some(scheme) = source.strip_suffix(':') {
        return is_safer(scheme);
    }
    let (scheme, rest) = source
        .split_once("://")
        .unwrap_or((own.scheme(), source.as_str()));
    let place = rest.split('/').next().unwrap_or_default();
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (place, None),
    };
    let name = page.host_str().unwrap_or_default();
    let has_host = match host.strip_prefix("*.") {
        Some(end) => name
            .strip_suffix(end)
            .is_some_and(|start| start.ends_with('.')),
        None => host == "*" || host == name,
    };
    let has_port = match port {
        Some("*") => true,
        Some(port) => {
            page.port_or_known_default()
                .map(|it| it.to_string())
                .as_deref()
                == Some(port)
        }
        None => page.port().is_none(),
    };
    is_safer(scheme) && has_host && has_port
}

/// Whether the same people run both, as far as one can tell from the addresses.
pub fn is_same_site(one: &Url, other: &Url) -> bool {
    one.scheme() == other.scheme() && one.has_host() && site_name(one) == site_name(other)
}

#[cfg(test)]
mod tests;
