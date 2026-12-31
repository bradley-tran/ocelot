use super::*;
use crate::files::Temp;
use crate::player::StandIn;
use crate::viewer::live_tests::screen;
use crate::viewer::tests::{loading, press, show, viewer};

/// The rows of a list with something in them, without the spaces between their parts.
fn rows(viewer: &Viewer) -> Vec<String> {
    let screen = screen(viewer);
    let rows = screen.lines().take(viewer.rows);
    let rows = rows.map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "));
    rows.filter(|row| !row.is_empty()).collect()
}

fn key(viewer: &mut Viewer, code: KeyCode) {
    viewer.event(Event::Key(code.into()));
}

fn status(viewer: &Viewer) -> String {
    screen(viewer).lines().last().unwrap().trim().to_owned()
}

#[test]
fn the_history_has_the_latest_pages_first() {
    let mut viewer = viewer();
    let url = |name: &str| Url::parse(&format!("https://{name}.test/")).unwrap();
    viewer
        .visited
        .add(&url("old"), "Old page", now() - 800 * 24 * 60 * 60);
    show(
        &mut viewer,
        "https://b.test/Hà_Nội",
        "<title>Thành phố</title>",
    );
    press(&mut viewer, "h");
    let shown = rows(&viewer);
    assert_eq!(shown.len(), 3, "{shown:?}");
    assert!(shown[0].starts_with("Thành phố b.test/Hà_Nội "));
    assert!(shown[1].starts_with("One a.test/one "));
    assert!(shown[2].starts_with("Old page old.test/ "));
    // The time of today has a colon, and all others have a year.
    let ends: Vec<_> = shown
        .iter()
        .map(|row| row.rsplit(' ').next().unwrap())
        .collect();
    assert!(ends[0].contains(':') && ends[1].contains(':'), "{ends:?}");
    assert!(ends[2].starts_with("20"), "{ends:?}");
    assert!(status(&viewer).starts_with("History:"));

    // All words count, wherever they are.
    press(&mut viewer, "thanh HA");
    assert_eq!(rows(&viewer).len(), 1);
    press(&mut viewer, "x");
    assert!(rows(&viewer).is_empty());
    press(&mut viewer, "\n");
    assert_eq!(loading(&viewer), None);
    press(&mut viewer, "\x1bh");
    key(&mut viewer, KeyCode::Down);
    key(&mut viewer, KeyCode::Delete);
    assert_eq!(rows(&viewer).len(), 2);
    press(&mut viewer, "\n");
    assert_eq!(
        loading(&viewer),
        Some(("https://old.test/", Target::New)),
        "the one after it is next"
    );
}

#[test]
fn pages_of_the_history_open_in_new_tabs() {
    let mut viewer = viewer();
    show(&mut viewer, "https://b.test/", "<title>Two</title>");
    press(&mut viewer, "hone");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _guard = runtime.enter();
    let alt = KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT);
    viewer.event(Event::Key(alt));
    assert_eq!(viewer.others.len(), 1);
    assert_eq!(
        loading(&viewer).map(|(url, _)| url),
        Some("https://a.test/one")
    );
}

#[test]
fn empty_lists_do_not_open() {
    let mut viewer = Viewer::new(80, 10, Loader::forgetful());
    press(&mut viewer, "h");
    assert!(status(&viewer).starts_with("You have not been to any page yet"));
    press(&mut viewer, "l");
    assert!(status(&viewer).starts_with("No file has been saved yet"));
    assert!(matches!(viewer.mode, Mode::Normal));
}

/// A viewer with some saved files, of which the last one is the latest.
fn with_files(temp: &Temp, names: &[&str]) -> Viewer {
    let mut viewer = viewer();
    viewer.saved_files = SavedFiles::open(Some(temp.0.join("saved")));
    std::fs::create_dir_all(&temp.0).unwrap();
    for name in names {
        let file = temp.0.join(name);
        std::fs::write(&file, "x").unwrap();
        let url = Url::parse(&format!("https://{name}.test/")).unwrap();
        let file = SavedFile::new(file, &url, 2_300_000, now());
        viewer.saved_files.add(file).unwrap();
    }
    viewer
}

#[test]
fn saved_files_can_be_opened_from_their_list() {
    let temp = Temp::new("lists");
    let mut viewer = with_files(&temp, &["a.pdf", "b.pdf", "run.sh"]);
    let opener = StandIn::new("lists");
    opener.install(external::OPENER);
    viewer.programs = opener.programs();
    std::fs::remove_file(temp.0.join("b.pdf")).unwrap();
    press(&mut viewer, "l");
    let shown = rows(&viewer);
    assert!(shown[0].starts_with("run.sh in "), "{shown:?}");
    assert!(shown[0].contains(" 2.3 MB ") && shown[1].ends_with(" gone"));
    assert!(viewer.frame().contains("\x1b[0;2m b.pdf"));
    // This one could do anything.
    press(&mut viewer, "\n");
    let refusal = "run.sh can run commands, so Ocelot does not open it";
    assert!(status(&viewer).starts_with(refusal));
    // Servers are a part of what one can search for.
    press(&mut viewer, "lpdf.TEST");
    assert_eq!(rows(&viewer).len(), 2);
    key(&mut viewer, KeyCode::Down);
    press(&mut viewer, "\n");
    assert!(viewer.export.is_some() && matches!(viewer.mode, Mode::Normal));

    // Only the entry goes, and not the file.
    viewer.export = None;
    press(&mut viewer, "l");
    for _ in 0..2 {
        key(&mut viewer, KeyCode::Down);
    }
    key(&mut viewer, KeyCode::Delete);
    assert_eq!(rows(&viewer).len(), 2);
    assert!(temp.0.join("a.pdf").exists());
    let mut again = SavedFiles::open(Some(temp.0.join("saved")));
    again.refresh().unwrap();
    assert_eq!(again.all().len(), 2);
}

#[test]
fn the_list_of_files_is_forgotten_with_the_history() {
    let temp = Temp::new("lists-forget");
    let mut viewer = with_files(&temp, &["a.pdf"]);
    press(&mut viewer, "D");
    let question = "Forget the page and the list of saved files?";
    assert!(status(&viewer).starts_with(question));
    press(&mut viewer, "y");
    let answer = "Forgot them. Your bookmarks, tabs and files are still there";
    assert!(status(&viewer).starts_with(answer));
    assert!(viewer.saved_files.all().is_empty() && viewer.visited.all().is_empty());
    assert!(temp.0.join("a.pdf").exists());
}

#[test]
fn the_user_stays_at_the_same_file_when_others_arrive() {
    let temp = Temp::new("lists-arrive");
    let mut viewer = with_files(&temp, &["a", "b", "c"]);
    press(&mut viewer, "l");
    key(&mut viewer, KeyCode::Down);
    let picked = |viewer: &Viewer| {
        let frame = viewer.frame();
        let (_, rest) = frame.split_once(&viewer.palette.active).unwrap();
        rest[1..2].to_owned()
    };
    assert_eq!(picked(&viewer), "b");
    let file = temp.0.join("d");
    std::fs::write(&file, "x").unwrap();
    let url = Url::parse("https://a.test/").unwrap();
    viewer.saved(Ok(SavedFile::new(file, &url, 1, now())));
    assert_eq!((rows(&viewer).len(), picked(&viewer).as_str()), (4, "b"));
    // The list says it already.
    assert_eq!(viewer.message, None);
    // Another window can have removed it.
    let mut other = SavedFiles::open(Some(temp.0.join("saved")));
    other.forget(&temp.0.join("b")).unwrap();
    press(&mut viewer, "\x1bl");
    assert_eq!((rows(&viewer).len(), picked(&viewer).as_str()), (3, "d"));
}

#[test]
fn rows_are_as_wide_as_the_screen() {
    let style = ("<", ">");
    for (cols, expected) in [
        (30, "< name  >some…   12:05 \x1b[0m"),
        (14, "< name  >someth \x1b[0m"),
    ] {
        let more = if cols == 30 { "some…" } else { "something" };
        let row = row_of([" ", "name", more, "12:05"], (4, 5, cols), style);
        let shown = row.replace(['<', '>'], "").replace("\x1b[0m", "");
        assert_eq!(width(&shown), cols, "{row}");
        let squeeze = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(squeeze(&row), squeeze(expected));
    }
}
