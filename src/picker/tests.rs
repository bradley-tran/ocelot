use super::*;
use crate::files::Temp;
use blitz_dom::NodeId;

fn wish(several: bool, accept: &str) -> FileWish {
    FileWish {
        field: NodeId::from_u64(1),
        several,
        accept: accept.into(),
    }
}

/// A folder with files, and a way to look for them.
fn picker(name: &str, several: bool, accept: &str) -> (Temp, Picker) {
    let temp = Temp::new(name);
    for folder in ["Work", "archive"] {
        fs::create_dir_all(temp.0.join(folder)).unwrap();
    }
    let files = [
        "b.png",
        "a.txt",
        "My b.pdf",
        ".hidden",
        "archive/deep.txt",
        "B.png",
    ];
    for file in files {
        fs::write(temp.0.join(file), file).unwrap();
    }
    let folder = format!("{}/", temp.0.display());
    let picker = Picker::new(wish(several, accept), &folder);
    (temp, picker)
}

fn names(picker: &Picker) -> Vec<&str> {
    let shown = picker.shown().into_iter();
    shown.map(|entry| entry.name.as_str()).collect()
}

fn type_text(picker: &mut Picker, text: &str) {
    picker.prompt.insert(text);
    picker.picked = 0;
    picker.refresh();
}

fn done(step: Result<Step, String>) -> Vec<String> {
    match step.unwrap() {
        Step::Done(files) => files.into_iter().map(|file| file.name).collect(),
        Step::Stay => panic!("nothing was chosen"),
    }
}

#[test]
fn typing_narrows_the_list_down() {
    let (_temp, mut picker) = picker("narrow", false, "");
    let all = ["archive", "Work", "a.txt", "B.png", "b.png", "My b.pdf"];
    let mut shown = names(&picker);
    shown[3..5].sort_unstable();
    assert_eq!(shown, all);
    type_text(&mut picker, "b");
    // The letter as it was typed is closer.
    assert_eq!(names(&picker), ["b.png", "B.png", "My b.pdf"]);
    type_text(&mut picker, ".PNG");
    assert_eq!(names(&picker).len(), 2);
    type_text(&mut picker, "x");
    assert!(names(&picker).is_empty());
    assert!(picker.rows(60, 5)[0].text.contains("nothing here"));
    let problem = picker.enter().unwrap_err();
    assert!(problem.starts_with("There is no file named /"), "{problem}");
}

#[test]
fn accents_only_count_if_they_are_typed() {
    let (temp, _) = picker("accents", false, "");
    let folder = temp.0.join("archive");
    // Some systems write the accent as a character of its own.
    let all = ["ba.txt", "Báo cáo.txt", "Ba\u{301}o.txt", "big.txt"];
    for name in all {
        fs::write(folder.join(name), "").unwrap();
    }
    let mut picker = Picker::new(wish(false, ""), &format!("{}/", folder.display()));
    assert_eq!(
        names(&picker),
        [
            "ba.txt",
            "Báo cáo.txt",
            "Ba\u{301}o.txt",
            "big.txt",
            "deep.txt"
        ]
    );
    type_text(&mut picker, "bao");
    assert_eq!(names(&picker), all[1..3]);
    type_text(&mut picker, ".");
    assert_eq!(names(&picker), all[2..3]);
}

#[test]
fn hidden_files_have_to_be_asked_for() {
    let (_temp, mut picker) = picker("hidden", false, "");
    assert!(!names(&picker).contains(&".hidden"));
    type_text(&mut picker, ".");
    assert_eq!(names(&picker)[0], ".hidden");
    assert_eq!(done(picker.enter()), [".hidden"]);
}

#[test]
fn folders_can_be_entered_and_left() {
    let (temp, mut picker) = picker("folders", false, "");
    let folder = picker.folder().to_owned();
    type_text(&mut picker, "arc");
    picker.complete();
    assert_eq!(picker.prompt.text(), format!("{folder}archive/"));
    assert_eq!(names(&picker), ["deep.txt"]);
    let Step::Done(files) = picker.enter().unwrap() else {
        panic!("the file was not chosen")
    };
    assert_eq!(files.len(), 1);
    let file = &files[0];
    assert_eq!((&*file.name, &*file.kind), ("deep.txt", "text/plain"));
    assert_eq!(file.content, b"archive/deep.txt");
    assert!(file.modified > 1_600_000_000_000);

    let mut picker = Picker::new(wish(false, ""), &folder);
    assert_eq!(picker.enter(), Ok(Step::Stay));
    assert_eq!(picker.prompt.text(), format!("{folder}archive/"));
    let missing = format!("{}/missing/", temp.0.display());
    let picker = Picker::new(wish(false, ""), &missing);
    assert!(picker.rows(80, 5)[0].text.contains("cannot be read"));
}

#[test]
fn several_files_can_be_added_and_removed() {
    let (_temp, mut picker) = picker("several", true, "");
    type_text(&mut picker, "a.t");
    assert_eq!(picker.enter(), Ok(Step::Stay));
    // The next name can be typed at once, and Enter would take the file back.
    assert_eq!(picker.prompt.text(), picker.folder());
    let row = &picker.rows(60, 9)[picker.picked];
    assert!(row.is_picked && row.text.starts_with(" • a.txt "));
    type_text(&mut picker, "my");
    assert_eq!(picker.enter(), Ok(Step::Stay));
    type_text(&mut picker, "b.png");
    assert_eq!(picker.enter(), Ok(Step::Stay));
    assert_eq!(picker.chosen.len(), 3);
    type_text(&mut picker, "a.txt");
    assert_eq!(picker.enter(), Ok(Step::Stay));
    assert_eq!(done(Ok(picker.finish())), ["My b.pdf", "b.png"]);
}

#[test]
fn paths_can_be_pasted_as_terminals_write_them() {
    let (temp, _) = picker("paste", false, "");
    let path = temp.0.join("My b.pdf");
    let path = path.to_str().unwrap();
    let url = Url::from_file_path(path).unwrap();
    for text in [format!("{path} "), format!("'{path}'"), url.into()] {
        let mut picker = Picker::new(wish(false, ""), "~/");
        picker.paste(&text);
        assert_eq!(picker.prompt.text(), path);
        assert_eq!(done(picker.enter()), ["My b.pdf"], "{text}");
    }
    let mut picker = Picker::new(wish(false, ""), &format!("{}/", temp.0.display()));
    picker.paste("a.t");
    assert_eq!(done(picker.enter()), ["a.txt"]);
    // Nothing typed takes away what is in the field.
    picker.prompt = Prompt::new(String::new());
    assert!(done(picker.enter()).is_empty());
}

#[test]
fn only_files_of_a_sensible_size_can_be_given_away() {
    let (temp, mut picker) = picker("size", true, "");
    let folder = picker.folder().to_owned();
    for (name, size) in [
        ("big", MOST_BYTES as u64 + 1),
        ("half", 30 << 20),
        ("rest", 25 << 20),
    ] {
        File::create(temp.0.join(name))
            .unwrap()
            .set_len(size)
            .unwrap();
    }
    std::os::unix::net::UnixListener::bind(temp.0.join("socket")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", temp.0.join("zero")).unwrap();
    std::os::unix::fs::symlink("a.txt", temp.0.join("link")).unwrap();
    let mut enter = |name: &str| {
        picker.paste(&format!("{folder}{name}"));
        picker.enter()
    };
    assert!(enter("big").unwrap_err().contains("up to 50 MB at once"));
    assert_eq!(enter("half"), Ok(Step::Stay));
    assert!(enter("rest").unwrap_err().contains("too large"));
    assert!(enter("socket").is_err() && enter("zero").is_err());
    assert_eq!(enter("link"), Ok(Step::Stay));
    assert_eq!(done(Ok(picker.finish())), ["half", "link"]);
}

#[test]
fn files_that_the_page_cannot_use_are_faint() {
    let accepts = |accept: &str| -> Vec<bool> {
        let names = ["a.JPG", "b.pdf", "c.tar.gz", "d"];
        names.map(|name| is_accepted(accept, name)).into()
    };
    for (accept, expected) in [
        ("", [true; 4]),
        ("*/*", [true; 4]),
        ("image/*", [true, false, false, false]),
        (" .PDF ,image/jpeg,", [true, true, false, false]),
        (".tar.gz", [false, false, true, false]),
        ("application/pdf", [false, true, false, false]),
    ] {
        assert_eq!(accepts(accept), expected, "{accept}");
    }
    let (_temp, picker) = picker("accept", false, "image/*");
    let faint = |row: &Row| row.is_faint;
    let rows = picker.rows(60, 9);
    assert_eq!(
        rows.iter().map(faint).collect::<Vec<_>>(),
        [false, false, true, false, false, true]
    );
    // A small screen follows the user down the list.
    let mut picker = picker;
    picker.picked = 5;
    let rows = picker.rows(60, 2);
    assert!(rows.len() == 2 && rows[1].is_picked && rows[1].text.contains("My b.pdf"));
}

#[test]
fn names_cannot_send_commands_to_the_terminal() {
    let (temp, _) = picker("commands", false, "");
    fs::write(temp.0.join("x\x1b]0;hi\x07.txt"), "").unwrap();
    fs::write(temp.0.join("new\nline"), "").unwrap();
    let picker = Picker::new(wish(false, ""), &format!("{}/", temp.0.display()));
    assert_eq!(names(&picker).len(), 6);
}
