use super::*;
use crate::files::Temp;

fn headers(all: &[(&'static str, &str)]) -> HeaderMap {
    let all = all.iter().map(|(name, value)| {
        let name = HeaderName::from_static(name);
        (name, value.parse().unwrap())
    });
    all.collect()
}

#[test]
fn servers_say_which_version_a_file_is() {
    const OLD: &str = "Fri, 25 Dec 2026 10:00:00 GMT";
    let now = ("date", "Sat, 26 Dec 2026 10:00:30 GMT");
    for (all, mark) in [
        (vec![], None),
        (vec![("etag", "\"a\"")], Some("\"a\"")),
        (
            vec![("etag", "\"a\""), ("last-modified", OLD), now],
            Some("\"a\""),
        ),
        (
            vec![("etag", "W/\"a\""), ("last-modified", OLD), now],
            Some(OLD),
        ),
        (vec![("etag", "W/\"a\"")], None),
        (vec![("last-modified", OLD)], None),
        (vec![("last-modified", "yesterday"), now], None),
        // It may have changed again in the same second.
        (
            vec![("last-modified", "Sat, 26 Dec 2026 10:00:00 GMT"), now],
            None,
        ),
        (vec![("etag", "\"a\""), ("accept-ranges", "none")], None),
        (
            vec![("etag", "\"a\""), ("accept-ranges", "bytes")],
            Some("\"a\""),
        ),
    ] {
        assert_eq!(Edition::of(&headers(&all)).mark(), mark, "{all:?}");
    }
    let edition = |tag: &str, date: &str, encoding: &str| Edition {
        tag: tag.into(),
        date: date.into(),
        encoding: encoding.into(),
    };
    let first = edition("", OLD, "");
    assert!(first.fits(&edition("\"a\"", OLD, "")) && first.fits(&edition("\"a\"", "", "")));
    assert!(!first.fits(&edition("", "other", "")) && !first.fits(&edition("", OLD, "br")));
    assert!(!edition("\"a\"", OLD, "").fits(&edition("\"b\"", OLD, "")));
}

#[test]
fn parts_say_where_they_belong() {
    for (value, expected) in [
        ("bytes 5-9/10", Some((5, Some(10)))),
        ("bytes 5-9/*", Some((5, None))),
        ("bytes */10", None),
        ("bytes 5/10", None),
        ("bytes -5-9/10", None),
        ("5-9/10", None),
    ] {
        let headers = headers(&[("content-range", value)]);
        assert_eq!(
            range(StatusCode::PARTIAL_CONTENT, &headers),
            expected,
            "{value}"
        );
        assert_eq!(range(StatusCode::OK, &headers), None);
    }
}

fn unfinished(folder: &Path, name: &str, number: usize) -> Unfinished {
    let url = |url: &str| Url::parse(url).unwrap();
    Unfinished {
        folder: folder.into(),
        name: name.into(),
        number,
        address: url("https://a.test/get?file=1"),
        referer: Some("https://a.test/".into()),
        packed: true,
        about: About {
            url: url("https://b.test/file?key=2"),
            edition: Edition {
                tag: "\"a b\"".into(),
                date: "Fri, 25 Dec 2026 10:00:00 GMT".into(),
                encoding: "gzip".into(),
            },
            size: Some(1000),
            kind: "application/pdf".into(),
        },
    }
}

#[test]
fn the_list_says_everything_about_a_file() {
    let temp = Temp::new("list");
    let folder = temp.0.join("Tải xuống 1");
    fs::create_dir_all(&folder).unwrap();
    let first = unfinished(&folder, "a b.pdf", 0);
    let mut second = unfinished(&folder, "Báo cáo.pdf", 12);
    (second.referer, second.packed, second.about.size) = (None, false, None);
    (second.about.edition.encoding, second.about.kind) = (String::new(), String::new());
    assert_eq!(second.name(), "Báo cáo (12).pdf");
    let list = temp.0.join("data/downloads");
    let shelf = Shelf::open(Some(list.clone()));
    assert!(shelf.free().is_empty());
    for one in [&first, &second] {
        fs::write(one.part(), "start").unwrap();
        assert!(shelf.keep(one) && shelf.is_free(one));
    }
    assert_eq!(shelf.free(), [first.clone(), second.clone()]);
    assert_eq!(first.saved(), 5);
    // A new state takes the place of the old one.
    second.about.size = Some(7);
    assert!(shelf.keep(&second));
    assert_eq!(shelf.free(), [first.clone(), second.clone()]);

    // Only the same version is found again.
    let mut about = first.about.clone();
    let found = |about: &About, packed: bool| shelf.find(&first.address, packed, about).is_some();
    assert!(found(&about, true) && !found(&about, false));
    about.size = Some(1001);
    assert!(!found(&about, true));

    // The user can change the list, and delete files.
    let text = fs::read_to_string(&list).unwrap();
    fs::write(&list, format!("x\nfolder /\nname 1 none\n\n{text}name")).unwrap();
    assert_eq!(shelf.free().len(), 2);
    fs::remove_file(first.part()).unwrap();
    assert_eq!(shelf.free(), [second.clone()]);
    shelf.keep(&second);
    assert!(!fs::read_to_string(&list).unwrap().contains("a b.pdf"));
    shelf.delete(&second);
    assert!(!second.part().exists() && fs::read(&list).unwrap().is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&list).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "addresses can be secret");
    }
    // Without a list, nobody would find the file again.
    assert!(!Shelf::default().keep(&second));
}

#[test]
fn files_that_are_complete_stay_as_they_are() {
    let temp = Temp::new("complete");
    fs::create_dir_all(&temp.0).unwrap();
    let one = unfinished(&temp.0, "a.pdf", 0);
    let shelf = Shelf::open(Some(temp.0.join("list")));
    fs::write(one.part(), "start").unwrap();
    shelf.keep(&one);
    // This window has read the list before another one has completed the file.
    let (place, file) = shelf.take(&one).unwrap();
    assert_eq!(
        shelf.take(&one).err().unwrap(),
        "another window is saving it"
    );
    assert_eq!(place.finish().unwrap(), temp.0.join("a.pdf"));
    shelf.forget(&one);
    drop(file);
    fs::hard_link(temp.0.join("a.pdf"), one.part()).unwrap();
    assert_eq!(shelf.take(&one).err().unwrap(), "it is already complete");
}
