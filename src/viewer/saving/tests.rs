use std::cell::Cell;
use std::sync::mpsc::{Sender, channel};

use super::*;
use crate::files::Temp;
use crate::tests::serve_with;
use crate::viewer::frame_tests::{is_quiet, open_plain};
use crate::viewer::live_tests::Session;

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
