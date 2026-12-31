use std::cell::Cell;
use std::sync::mpsc::{Sender, channel};

use super::*;
use crate::files::Temp;
use crate::player::StandIn;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{is_quiet, open_plain};
use crate::viewer::live_tests::{Session, screen};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

const FILE: &str = "0123456789";

/// A window with the page of a server, and a folder with files of which only the start is there.
struct Desk {
    temp: Temp,
    session: Session,
    /// Lets a busy server give its next answer.
    answer: Sender<()>,
}

/// The page links to a file. A server that `is_busy` never gives the rest of any file: first it has no time,
/// and then it takes until it is told to say no.
fn desk(names: &[&str], is_busy: bool) -> Desk {
    let (answer, may_answer) = channel();
    let count = Cell::new(0);
    let (server, _) = serve_with(move |request| {
        let head = "ETag: \"a\"\r\nContent-Length: ";
        if request.starts_with("GET / ") {
            return "200 OK\r\nContent-Type: text/html\r\n\r\n<a href=/a.bin>File</a>".into();
        }
        let is_rest = request.to_lowercase().contains("range: bytes=5-");
        if is_busy {
            count.set(count.get() + 1);
            if count.get() % 3 == 1 {
                return "503 Busy\r\n\r\n".into();
            }
            if count.get() % 3 == 2 {
                let _ = may_answer.recv();
            }
            return "403 Forbidden\r\n\r\n".into();
        }
        match is_rest {
            true => format!("206 Rest\r\nContent-Range: bytes 5-9/10\r\n{head}5\r\n\r\n56789"),
            false => format!("200 OK\r\nContent-Type: a/b\r\n{head}10\r\n\r\n\x01123456789"),
        }
    });
    let temp = Temp::new("saving");
    let folder = temp.0.join("files");
    std::fs::create_dir_all(&folder).unwrap();
    let mut list = String::new();
    for name in names {
        std::fs::write(folder.join(format!("{name}.part")), &FILE[..5]).unwrap();
        let folder = folder.display();
        list += &format!(
            "name 0 {name}\nfolder {folder}\naddress {server}{name}\nfrom {server}{name}\ntag \"a\"\nsize 10\n"
        );
    }
    let list_file = temp.0.join("list");
    std::fs::write(&list_file, list).unwrap();
    let mut session = open_plain(&server);
    session.viewer.folder = Some(folder);
    session.viewer.shelf = Arc::new(Shelf::open(Some(list_file)));
    session.viewer.unfinished = session.viewer.shelf.free().into();
    assert_eq!(session.viewer.unfinished.len(), names.len());
    Desk {
        temp,
        session,
        answer,
    }
}

impl Desk {
    fn status(&self) -> String {
        let status = self.session.viewer.status();
        format!("{}{}", status.left.trim(), status.right)
    }

    /// Lets the user press keys, and gives what the status bar says then.
    fn press(&mut self, keys: &str) -> String {
        self.session.press(keys);
        self.session.viewer.give_news();
        self.status()
    }

    fn files(&self) -> Vec<String> {
        let files = std::fs::read_dir(self.temp.0.join("files")).unwrap();
        let files = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        let mut files: Vec<_> = files.collect();
        files.sort();
        files
    }

    /// Gets the rest of the next file, and gives what the status bar says then.
    fn save(&mut self, name: &str) -> String {
        self.press("j");
        let status = self.press("y");
        assert!(status.contains("/files "), "{status}");
        self.until_message(&format!("Saved {name} in "));
        self.status()
    }

    fn until_message(&mut self, start: &str) {
        self.session.until(start, |viewer| {
            let message = viewer.message.as_deref();
            message.is_some_and(|message| message.starts_with(start))
        });
    }
}

#[test]
fn the_user_decides_what_becomes_of_unfinished_files() {
    let mut desk = desk(&["a.bin", "b.bin", "c.bin"], false);
    desk.session.viewer.message = Some("This page is from last time".into());
    desk.session.until("the page", is_quiet);
    // The user can read the message first.
    assert!(desk.status().starts_with("This page is"));
    let question = |name: &str| {
        format!("Go on saving {name} (50% of 10 bytes)?  (y: yes, n: later, D: delete it)")
    };
    let status = desk.press("j");
    assert!(status.starts_with(&question("a.bin")), "{status}");
    // Nothing happens by accident.
    assert!(desk.press("jd").starts_with(&question("a.bin")));
    assert!(desk.press("n").starts_with(&question("b.bin")));
    assert!(desk.press("D").starts_with("Deleted the start of b.bin"));
    assert_eq!(desk.files(), ["a.bin.part", "c.bin.part"]);
    assert!(desk.press("j").starts_with(&question("c.bin")));
    assert!(desk.press("y").starts_with("Saving c.bin in "));
    desk.until_message("Saved c.bin in ");
    assert_eq!(desk.files(), ["a.bin.part", "c.bin"]);
    let content = std::fs::read(desk.temp.0.join("files/c.bin")).unwrap();
    assert_eq!(content, FILE.as_bytes());
    // The other one waits until the next time.
    desk.press("j");
    assert!(matches!(desk.session.viewer.mode, Mode::Normal));
    let names = desk.session.viewer.shelf.free();
    assert_eq!(
        names.iter().map(Unfinished::name).collect::<Vec<_>>(),
        ["a.bin"]
    );
}

#[test]
fn links_to_unfinished_files_go_on_with_them() {
    let mut desk = desk(&["a.bin"], false);
    let before = std::mem::take(&mut desk.session.viewer.unfinished);
    desk.session.until("the page", is_quiet);
    desk.session.pick("File");
    let is_asking = |viewer: &Viewer| matches!(viewer.mode, Mode::Confirm(Confirm::Save(_)));
    desk.session.until("the question", is_asking);
    let status = desk.status();
    assert!(
        status.starts_with("Save a.bin (10 bytes, 50% is here) in "),
        "{status}"
    );
    desk.press("y");
    desk.until_message("Saved a.bin in ");
    assert_eq!(desk.files(), ["a.bin"]);
    // There is nothing to ask any more.
    desk.session.viewer.unfinished = before;
    desk.press("j");
    assert!(matches!(desk.session.viewer.mode, Mode::Normal));
    assert!(desk.session.viewer.unfinished.is_empty());
}

#[test]
fn files_go_on_after_the_connection_has_broken() {
    let mut desk = desk(&["a.bin"], true);
    desk.session.until("the page", is_quiet);
    desk.press("jy");
    desk.session.until("waiting", |viewer| {
        viewer.saved_part() == " ↓ 50% (waiting)"
    });
    // Quitting loses nothing.
    let status = desk.press("q");
    let question = "a.bin can go on the next time. Quit?  (y: yes, n: no)";
    assert!(status.starts_with(question), "{status}");
    desk.press("n");
    desk.answer.send(()).unwrap();
    desk.until_message("Could not save a.bin: the server answered 403");
    let status = desk.press("j");
    assert!(status.starts_with("Go on saving a.bin (50% of"), "{status}");
    desk.press("y");
    desk.session.until("waiting", |viewer| {
        viewer.saved_part() == " ↓ 50% (waiting)"
    });
    // Whoever stops it does not want it.
    assert!(desk.press("\x1b").starts_with("Stop saving a.bin?"));
    assert!(desk.press("y").starts_with("Stopped saving a.bin"));
    assert!(desk.files().is_empty() && desk.session.viewer.shelf.free().is_empty());
}

#[test]
fn names_leave_room_for_the_answers() {
    let name = "a-file-with-a-name-that-is-much-too-long-for-this.bin";
    let mut desk = desk(&[name], true);
    let text = go_on_text(&desk.session.viewer.unfinished[0], 79);
    assert!(width(&text) <= 79 && text.contains('…'), "{text}");
    let end = ".bin (50% of 10 bytes)?  (y: yes, n: later, D: delete it)";
    assert!(text.ends_with(end), "{text}");
    desk.session.until("the page", is_quiet);
    desk.press("jy");
    let viewer = &desk.session.viewer;
    for (text, cols) in [
        (viewer.stop_text(48), 48),
        (viewer.quit_text(false, 68), 68),
        (viewer.quit_text(false, 200), 80),
    ] {
        assert!(width(&text) <= cols && text.contains('…'), "{text}");
        assert!(
            text.ends_with(".bin?  (y: yes, n: no)") || text.contains(".bin can go on"),
            "{text}"
        );
    }
    assert_eq!(share_text(1_500_000, None), "1.5 MB");
    assert_eq!(share_text(5, Some(0)), "5 bytes");
}

#[test]
fn saved_files_open_in_another_program() {
    let mut desk = desk(&["a.bin", "b.bin"], false);
    desk.session.until("the page", is_quiet);
    desk.session.viewer.unfinished.truncate(1);
    // The file goes where its start is, whatever the settings say now.
    desk.session.viewer.folder = Some("/nowhere".into());
    assert!(desk.press("nS").starts_with("No file has been saved yet"));
    desk.session.viewer.unfinished = desk.session.viewer.shelf.free().into();
    let opener = StandIn::new("opener");
    opener.install(external::OPENER);
    desk.session.viewer.programs = opener.programs();
    let status = desk.save("a.bin");
    assert!(status.contains("/files  (S: open it)"), "{status}");
    desk.session.viewer.unfinished.clear();
    assert!(desk.press("S").starts_with("Opening it in another program"));
    desk.session
        .until("opening", |viewer| viewer.export.is_none());
    let folder = desk.temp.0.join("files");
    let file = |name: &str| folder.join(name).display().to_string();
    assert_eq!(opener.told(), [file("a.bin")]);
    assert_eq!(desk.session.viewer.message, None);

    // The key opens the latest one, and the text can be clicked too.
    desk.session.viewer.unfinished = desk.session.viewer.shelf.free().into();
    let status = desk.save("b.bin");
    let col = width(&status[..status.find("S: open").unwrap()]) + 1;
    let row = desk.session.viewer.height as u16 - 1;
    let _guard = desk.session.runtime.enter();
    for kind in [MouseEventKind::Down, MouseEventKind::Up] {
        desk.session.viewer.event(Event::Mouse(MouseEvent {
            kind: kind(MouseButton::Left),
            column: col as u16,
            row,
            modifiers: KeyModifiers::NONE,
        }));
    }
    drop(_guard);
    desk.session
        .until("opening", |viewer| viewer.export.is_none());
    assert_eq!(opener.told(), [file("b.bin")]);

    opener.fail(3);
    desk.press("S");
    desk.until_message(&format!(
        "{} found no program for this file",
        external::OPENER
    ));
    std::fs::remove_file(file("b.bin")).unwrap();
    let status = desk.press("jS");
    assert!(status.starts_with("Could not open b.bin: "), "{status}");
}

#[test]
fn sites_cannot_get_programs_started() {
    let mut desk = desk(&["a.bin", "a.sh"], false);
    desk.session.until("the page", is_quiet);
    let opener = StandIn::new("starter");
    opener.install(external::OPENER);
    desk.session.viewer.programs = opener.programs();
    assert!(desk.save("a.bin").contains("(S: open it)"));
    let status = desk.save("a.sh");
    assert!(!status.contains("(S: open it)"), "{status}");
    let status = desk.press("S");
    let refusal = "a.sh can run commands, so Ocelot does not open it";
    assert!(status.starts_with(refusal), "{status}");
    assert!(desk.session.viewer.export.is_none() && !opener.is_started());
}

#[test]
fn the_key_is_only_named_where_it_works() {
    let mut desk = desk(&["a.bin", "b.bin"], false);
    desk.session.until("the page", is_quiet);
    // There is no program for it, and then no desktop.
    assert!(!desk.save("a.bin").contains("(S: open it)"));
    let opener = StandIn::new("nowhere");
    desk.session.viewer.programs = opener.programs();
    desk.press("S");
    desk.until_message(&format!("Opening files needs {}", external::OPENER));
    opener.install(external::OPENER);
    desk.session.viewer.programs.has_desktop = false;
    assert!(!desk.save("b.bin").contains("(S: open it)"));
    desk.press("S");
    desk.until_message("Opening files needs a desktop");
    assert!(!opener.is_started());

    // Whoever is typing would only write an S.
    let viewer = &mut desk.session.viewer;
    viewer.programs.has_desktop = true;
    let file = desk.temp.0.join("files/a.bin");
    assert!(viewer.saved_text(&file).ends_with("(S: open it)"));
    desk.press("jo");
    assert!(desk.session.viewer.saved_text(&file).ends_with("/files"));
}

/// A file that has just been saved.
fn done(file: &Path) -> SavedFile {
    let url = Url::parse("https://a.test/").unwrap();
    SavedFile::new(file.to_owned(), &url, 10, crate::visited::now())
}

#[test]
fn long_names_of_saved_files_leave_room_for_the_key() {
    let mut desk = desk(&["a.bin"], true);
    let opener = StandIn::new("long");
    opener.install(external::OPENER);
    desk.session.viewer.programs = opener.programs();
    let name = format!("{}.pdf", "long-".repeat(30));
    let file = desk.temp.0.join("files").join(name);
    std::fs::write(&file, FILE).unwrap();
    desk.session.viewer.saved(Ok(done(&file)));
    let status = desk.status();
    assert!(
        status.contains("….pdf") || status.contains("g-.pdf in"),
        "{status}"
    );
    assert!(status.contains("  (S: open it) "), "{status}");

    // How far another file is takes up room too.
    desk.session.viewer.saved_file = None;
    desk.session.until("the page", is_quiet);
    desk.press("j");
    desk.press("y");
    desk.session
        .until("waiting", |viewer| viewer.saved_part().contains("waiting"));
    assert!(desk.press("S").starts_with("a.bin is not saved yet"));
    desk.session.viewer.saved(Ok(done(&file)));
    let status = desk.status();
    assert!(
        status.contains("  (S: open it)") && status.contains("↓ 50% (waiting)"),
        "{status}"
    );
}

#[test]
fn the_list_of_files_has_those_on_their_way() {
    let mut desk = desk(&["a.bin", "b.bin"], false);
    // Ocelot would ask about them.
    desk.session.viewer.unfinished.clear();
    desk.session.until("the page", is_quiet);
    desk.press("l");
    let shown = screen(&desk.session.viewer);
    let status = shown.lines().last().unwrap().trim();
    assert!(status.starts_with("Saved files:"), "{status}");
    let rows: Vec<_> = shown.lines().filter(|row| row.contains(".bin")).collect();
    assert_eq!(rows.len(), 2, "{shown}");
    assert!(rows.iter().all(|row| row.trim().ends_with("50% is here")));
    // Enter gets the rest, and the list says when it is there.
    desk.press("\n");
    desk.session
        .until("the file", |viewer| viewer.saved_files.all().len() == 1);
    assert_eq!(desk.files(), ["a.bin", "b.bin.part"]);
    let viewer = &desk.session.viewer;
    let shown = screen(viewer);
    assert!(shown.contains("10 bytes") && shown.contains("50% is here"));
    let saved = &viewer.saved_files.all()[0];
    assert!(saved.address.as_ref().unwrap().path() == "/a.bin" && saved.size == 10);
    // The other one is what follows after the user has deleted it.
    let guard = desk.session.runtime.enter();
    let viewer = &mut desk.session.viewer;
    viewer.message = None;
    let place = |viewer: &Viewer, name: &str| {
        let shown = screen(viewer);
        let mut rows = shown.lines().filter(|row| row.contains(".bin"));
        rows.position(|row| row.contains(name)).unwrap()
    };
    for _ in 0..place(viewer, "b.bin") {
        viewer.event(Event::Key(KeyCode::Down.into()));
    }
    if place(viewer, "b.bin") == 0 {
        viewer.event(Event::Key(KeyCode::Up.into()));
    }
    viewer.event(Event::Key(KeyCode::Delete.into()));
    drop(guard);
    assert!(desk.status().starts_with("Deleted the start of b.bin"));
    assert_eq!(desk.files(), ["a.bin"]);
}
