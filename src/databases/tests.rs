use std::thread;

use super::*;
use crate::files::Temp;

const PAGE: &str = "https://a.test/x";

/// A page with databases in a folder.
struct Page {
    databases: Databases,
    url: Url,
    reader: Reader,
}

impl Page {
    fn new(temp: &Temp, url: &str) -> Self {
        Self {
            databases: Databases::open(temp.0.clone()),
            url: Url::parse(url).unwrap(),
            reader: Reader::default(),
        }
    }

    fn ask(&mut self, wish: DatabaseWish) -> DatabaseReply {
        self.databases.answer(&self.url, &mut self.reader, wish)
    }

    /// What is new in the database `d`, such as `all a=1 b=2`, or `new b` if that was removed.
    fn read(&mut self) -> String {
        self.news(false)
    }

    /// Waits for its turn, and gives what is new.
    fn begin(&mut self) -> String {
        self.news(true)
    }

    fn news(&mut self, to_change: bool) -> String {
        let name = "d".into();
        let reply = self.ask(DatabaseWish::Read { name, to_change });
        let DatabaseReply::News { is_all, changes } = reply else {
            panic!("{reply:?}");
        };
        let start = if is_all { "all" } else { "new" };
        let changes = changes.iter().map(|change| match &change.content {
            Some(content) => format!(" {}={}", change.name, String::from_utf8_lossy(&content.0)),
            None => format!(" {}", change.name),
        });
        start.to_owned() + &changes.collect::<String>()
    }

    fn write(&mut self, changes: &str) -> Result<(), Refusal> {
        self.write_to("d", changes)
    }

    /// Takes changes such as `a=1 b`.
    fn write_to(&mut self, name: &str, changes: &str) -> Result<(), Refusal> {
        let changes = changes.split(' ').map(|change| {
            let (name, content) = change
                .split_once('=')
                .map_or((change, None), |(name, content)| (name, Some(content)));
            Change {
                name: name.to_owned(),
                content: content.map(|content| Content(content.into())),
            }
        });
        let name = name.to_owned();
        let changes = changes.collect();
        self.done(DatabaseWish::Write { name, changes })
    }

    fn done(&mut self, wish: DatabaseWish) -> Result<(), Refusal> {
        match self.ask(wish) {
            DatabaseReply::Done(result) => result,
            other => panic!("{other:?}"),
        }
    }
}

/// The only database there is.
fn file(temp: &Temp) -> PathBuf {
    let mut files = list(&temp.0.join("https_a.test_443"));
    assert_eq!(files.len(), 1);
    files.remove(0)
}

#[test]
fn pages_see_what_others_have_changed() {
    let temp = Temp::new("db-news");
    let (mut one, mut two) = (Page::new(&temp, PAGE), Page::new(&temp, PAGE));
    assert_eq!(one.read(), "new");
    one.write("=1 a=1 b=2").unwrap();
    // It knows its own changes.
    assert_eq!(one.read(), "new");
    assert_eq!(two.read(), "all =1 a=1 b=2");
    assert_eq!(two.read(), "new");
    two.write("a b=3").unwrap();
    // What it wants to change could be based on something that is not true any more.
    assert_eq!(one.write("c=3"), Err(Refusal::Outdated));
    assert_eq!(one.read(), "new a b=3");
    one.write("c=4").unwrap();
    assert_eq!(two.read(), "new c=4");
    assert_eq!(Page::new(&temp, PAGE).read(), "all =1 b=3 c=4");
}

#[test]
fn a_deleted_database_does_not_come_back() {
    let temp = Temp::new("db-gone");
    let (mut one, mut two) = (Page::new(&temp, PAGE), Page::new(&temp, PAGE));
    one.write("=1 a=1").unwrap();
    two.read();
    one.done(DatabaseWish::Delete("d".into())).unwrap();
    assert_eq!(two.write("a=3"), Err(Refusal::Outdated));
    assert_eq!(two.read(), "all");
    one.write("=1 z=1").unwrap();
    // This is another database with the same name.
    assert_eq!(two.write("=1 a=1"), Err(Refusal::Outdated));
    assert_eq!(two.read(), "all =1 z=1");
    // Nothing is wrong with deleting what is not there.
    for _ in 0..2 {
        one.done(DatabaseWish::Delete("d".into())).unwrap();
    }
}

#[test]
fn sites_only_see_their_own_databases() {
    let temp = Temp::new("db-sites");
    let mut page = Page::new(&temp, PAGE);
    page.write("a=1").unwrap();
    page.write_to("../../ö", "a=1").unwrap();
    let names = |page: &mut Page| match page.ask(DatabaseWish::Names) {
        DatabaseReply::Names(names) => names,
        other => panic!("{other:?}"),
    };
    assert_eq!(names(&mut page), ["../../ö", "d"]);
    assert_eq!(page.ask(DatabaseWish::Size), DatabaseReply::Size(2 * LEAST));
    let mut same = Page::new(&temp, "https://a.test/other?q");
    assert_eq!(same.read(), "all a=1");
    for other in [
        "http://a.test/",
        "https://b.test/",
        "file:///a",
        "file:///b",
    ] {
        let mut other = Page::new(&temp, other);
        assert_eq!(other.read(), "new");
        assert_eq!(names(&mut other), [""; 0]);
        // Local pages can go on, but nothing of theirs is kept.
        other.write("a=2").unwrap();
    }
    assert_eq!(Page::new(&temp, "https://b.test/").read(), "all a=2");
    assert_eq!(Page::new(&temp, "file:///a").read(), "new");
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 3);
    assert_eq!(page.read(), "new");
}

#[test]
fn half_a_change_does_not_count() {
    let temp = Temp::new("db-half");
    let mut page = Page::new(&temp, PAGE);
    page.write("a=1").unwrap();
    let whole = fs::read(file(&temp)).unwrap();
    page.write("a=2 b=2").unwrap();
    let longer = fs::read(file(&temp)).unwrap();
    for end in whole.len()..longer.len() {
        fs::write(file(&temp), &longer[..end]).unwrap();
        assert_eq!(Page::new(&temp, PAGE).read(), "all a=1");
    }
    // The next one takes its place.
    let mut page = Page::new(&temp, PAGE);
    page.read();
    page.write("c=3").unwrap();
    assert_eq!(Page::new(&temp, PAGE).read(), "all a=1 c=3");
    // A wrong byte is not taken for something else.
    let mut wrong = longer.clone();
    *wrong.last_mut().unwrap() ^= 1;
    fs::write(file(&temp), &wrong).unwrap();
    assert_eq!(Page::new(&temp, PAGE).read(), "all a=1");
    // Something that is no database is replaced.
    fs::write(file(&temp), "hello").unwrap();
    let mut page = Page::new(&temp, PAGE);
    assert_eq!(page.read(), "new");
    page.write("d=4").unwrap();
    assert_eq!(Page::new(&temp, PAGE).read(), "all d=4");
}

#[test]
fn files_do_not_grow_forever() {
    let temp = Temp::new("db-tidy");
    let (mut one, mut two) = (Page::new(&temp, PAGE), Page::new(&temp, PAGE));
    one.write("=1 kept=1").unwrap();
    assert_eq!(two.read(), "all =1 kept=1");
    for i in 0..1000 {
        one.write(&format!("a={i}{}", "x".repeat(100))).unwrap();
        let size = fs::metadata(file(&temp)).unwrap().len();
        assert!(size < 2 * WORTH_TIDYING, "{size} after {i}");
    }
    assert_eq!(one.read(), "new");
    // The other page's place is gone with the old file.
    let news = two.read();
    assert!(news.starts_with("all =1 a=999x"), "{news}");
    assert!(news.ends_with(" kept=1"), "{news}");
    two.write("a").unwrap();
    assert_eq!(one.read(), "new a");
    // A page that has read everything can go on after someone else has cleaned up.
    one.write(&format!("z={}", "x".repeat(1500))).unwrap();
    two.read();
    one.write("z").unwrap();
    two.read();
    let size = || fs::metadata(file(&temp)).unwrap().len();
    let before = size();
    let news = Page::new(&temp, PAGE).read();
    assert!(news == "all =1 kept=1" && size() < before, "{news}");
    assert_eq!(one.read(), "new");
    two.write("b=1").unwrap();
    assert_eq!(one.read(), "new b=1");
    // Opening a database is also a chance to clean it up.
    let large = format!("b={}", "x".repeat(3000));
    one.write(&large).unwrap();
    one.write("b").unwrap();
    assert_eq!(Page::new(&temp, PAGE).read(), "all =1 kept=1");
    assert!(fs::metadata(file(&temp)).unwrap().len() < 200);
}

#[test]
fn sites_cannot_fill_the_disk_with_databases() {
    let temp = Temp::new("db-full");
    let mut page = Page::new(&temp, PAGE);
    let half = "x".repeat(DATABASE_LIMIT / 2 - 1000);
    page.write_to("one", &format!("a={half}")).unwrap();
    page.write_to("two", &format!("a={half}")).unwrap();
    let small = "x".repeat(3000);
    assert_eq!(page.write(&format!("a={small}")), Err(Refusal::Full));
    assert_eq!(Page::new(&temp, PAGE).read(), "new");
    // Other sites have their own limit.
    let mut other = Page::new(&temp, "https://b.test/");
    other.write(&format!("a={small}")).unwrap();
    // There is room again after something was removed.
    page.done(DatabaseWish::Delete("two".into())).unwrap();
    page.write(&format!("a={small}")).unwrap();
}

#[test]
fn windows_take_turns() {
    let temp = Temp::new("db-two");
    Page::new(&temp, PAGE).write("=1").unwrap();
    // Everyone counts on, like a store that gives numbers to what is new.
    thread::scope(|scope| {
        for window in 0..4 {
            let temp = &temp;
            scope.spawn(move || {
                let (mut page, mut count) = (Page::new(temp, PAGE), 0);
                for i in 0..100 {
                    let news = page.begin();
                    let last = news.rsplit(" n=").next().unwrap();
                    let last = last.split(['x', ' ']).next().unwrap();
                    count = last.parse().unwrap_or(count) + 1;
                    // The file is cleaned up now and then.
                    let filler = "x".repeat(50);
                    let changes = format!("{window}-{i}=1 n={count}{filler}");
                    page.write(&changes).unwrap();
                    page.reader.leave();
                }
            });
        }
    });
    let all = Page::new(&temp, PAGE).read();
    assert_eq!(all.split(' ').count(), 1 + 1 + 400 + 1);
    assert!(all.contains(" n=400x"), "{all}");
}

#[test]
fn nobody_waits_forever() {
    let temp = Temp::new("db-stuck");
    let (mut stuck, mut two) = (Page::new(&temp, PAGE), Page::new(&temp, PAGE));
    stuck.write("=1").unwrap();
    assert_eq!(stuck.begin(), "new");
    let start = Instant::now();
    // Reading does not have to wait.
    assert_eq!(two.read(), "all =1");
    assert!(start.elapsed() < PATIENCE);
    assert_eq!(two.begin(), "new");
    assert!(start.elapsed() >= PATIENCE);
    two.write("a=1").unwrap();
    // The other page was too slow, but it cannot do any harm.
    assert_eq!(stuck.write("a=2"), Err(Refusal::Outdated));
    // The turn ends with the page.
    drop(stuck);
    let start = Instant::now();
    assert_eq!(two.begin(), "new");
    assert!(start.elapsed() < PATIENCE);
}

#[test]
fn the_secret_lasts_as_long_as_the_databases() {
    let temp = Temp::new("secret");
    let secrets: Vec<_> = thread::scope(|scope| {
        let ask = || Databases::open(temp.0.clone()).secret();
        let all: Vec<_> = (0..8).map(|_| scope.spawn(ask)).collect();
        all.into_iter().map(|one| one.join().unwrap()).collect()
    });
    let one = secrets[0];
    assert!(secrets.iter().all(|secret| *secret == one) && one != [0; 32]);

    let databases = Databases::open(temp.0.clone());
    assert_eq!(databases.secret(), one);
    assert_eq!(databases.forgetful().secret(), one);
    assert_ne!(Databases::default().secret(), Databases::default().secret());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let about = fs::metadata(temp.0.join("secret")).unwrap();
        assert_eq!(about.permissions().mode() & 0o777, 0o600);
    }

    // What is broken is made anew.
    fs::write(temp.0.join("secret"), "short").unwrap();
    let new = Databases::open(temp.0.clone()).secret();
    assert!(new != one && new == Databases::open(temp.0.clone()).secret());
    // Without a place for it, there is one that only lasts for as long as Ocelot runs.
    let nowhere = Databases::open(temp.0.join("secret/below"));
    assert!(nowhere.secret() == nowhere.secret() && nowhere.secret() != [0; 32]);
}
