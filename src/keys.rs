//! What the keys do while the user looks at a page. They can change that in the settings.

use std::fmt;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Something that a key can do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    LineDown,
    LineUp,
    HalfDown,
    HalfUp,
    ScreenDown,
    ScreenUp,
    Top,
    Bottom,
    NextArea,
    Width,
    Left,
    Right,
    ZoomIn,
    ZoomOut,
    ZoomOff,
    Find,
    FindNext,
    FindPrevious,
    Article,
    Pick,
    PickInTab,
    NextField,
    PreviousField,
    Image,
    Play,
    CopyAddress,
    CopyLink,
    Select,
    SavePicture,
    OpenFile,
    Back,
    Forward,
    Open,
    OpenInTab,
    EditAddress,
    NextTab,
    PreviousTab,
    CloseTab,
    ReopenTab,
    Reload,
    ReloadAll,
    Scripts,
    Trackers,
    Light,
    Bookmark,
    Bookmarks,
    History,
    Files,
    Contents,
    Notes,
    Forget,
    Quit,
    QuitAndForget,
}

use Command as C;

/// All commands with their names in the settings and their usual keys. The first key is the one that Ocelot
/// tells the user about.
const COMMANDS: &[(Command, &str, &[&str])] = &[
    (C::LineDown, "line down", &["j", "down"]),
    (C::LineUp, "line up", &["k", "up"]),
    (C::HalfDown, "half screen down", &["d", "ctrl-d"]),
    (C::HalfUp, "half screen up", &["u", "ctrl-u"]),
    (C::ScreenDown, "screen down", &["space", "pagedown"]),
    (C::ScreenUp, "screen up", &["b", "pageup", "ctrl-b"]),
    (C::Top, "top", &["g", "home"]),
    (C::Bottom, "bottom", &["G", "end"]),
    (C::NextArea, "next area", &["e"]),
    (C::Width, "width", &["W"]),
    (C::Left, "left", &["<"]),
    (C::Right, "right", &[">"]),
    (C::ZoomIn, "zoom in", &["+"]),
    (C::ZoomOut, "zoom out", &["-"]),
    (C::ZoomOff, "zoom off", &["="]),
    (C::Find, "find", &["/"]),
    (C::FindNext, "find next", &["n"]),
    (C::FindPrevious, "find previous", &["N"]),
    (C::Article, "article", &["a"]),
    (C::Pick, "pick", &["f"]),
    (C::PickInTab, "pick in tab", &["F"]),
    (C::NextField, "next field", &["tab"]),
    (C::PreviousField, "previous field", &["shift-tab"]),
    (C::Image, "image", &["i"]),
    (C::Play, "play", &["v"]),
    (C::CopyAddress, "copy address", &["c"]),
    (C::CopyLink, "copy link", &["C"]),
    (C::Select, "select", &["V"]),
    (C::SavePicture, "save picture", &["y"]),
    (C::OpenFile, "open file", &["S"]),
    (C::Back, "back", &["H", "backspace", "alt-left"]),
    (C::Forward, "forward", &["L", "alt-right"]),
    (C::Open, "open", &["o"]),
    (C::OpenInTab, "open in tab", &["T"]),
    (C::EditAddress, "edit address", &["O"]),
    (C::NextTab, "next tab", &["J"]),
    (C::PreviousTab, "previous tab", &["K"]),
    (C::CloseTab, "close tab", &["x"]),
    (C::ReopenTab, "reopen tab", &["X"]),
    (C::Reload, "reload", &["r"]),
    (C::ReloadAll, "reload all", &["R"]),
    (C::Scripts, "scripts", &["s"]),
    (C::Trackers, "trackers", &["t"]),
    (C::Light, "light", &["w"]),
    (C::Bookmark, "bookmark", &["m"]),
    (C::Bookmarks, "bookmarks", &["M"]),
    (C::History, "history", &["h"]),
    (C::Files, "files", &["l"]),
    (C::Contents, "contents", &["p"]),
    (C::Notes, "notes", &["P"]),
    (C::Forget, "forget", &["D"]),
    (C::Quit, "quit", &["q"]),
    (C::QuitAndForget, "quit and forget", &["Q"]),
];

/// What `--help` says about some commands. Keys that always do the same have their names here.
const HELP: &[(&[Command], &str, &str)] = &[
    (&[C::LineDown, C::LineUp], "", "Scroll by a line"),
    (&[C::HalfDown, C::HalfUp], "", "Scroll by half a screen"),
    (&[C::ScreenDown, C::ScreenUp], "", "Scroll by a screen"),
    (&[C::Top, C::Bottom], "", "Go to the top or bottom"),
    (
        &[C::NextArea],
        "",
        "Scroll the next area on screen that does so by itself, and with Esc the page again",
    ),
    (
        &[C::Width],
        "",
        "Show code or a table that wraps in its original width, or as before. If there are several, type a label",
    ),
    (
        &[C::Left, C::Right],
        "",
        "Scroll what has its original width sideways, or a PDF that is wider than the screen",
    ),
    (&[C::ZoomIn, C::ZoomOut], "", "Show a PDF larger or smaller"),
    (&[C::ZoomOff], "", "Show a PDF as wide as the screen again"),
    (&[C::Find], "", "Search for text on the page"),
    (
        &[C::FindNext, C::FindPrevious],
        "",
        "Go to the next or previous place that has the text",
    ),
    (
        &[C::Article],
        "",
        "Show only the article of the page or the text of a PDF, or all of it again",
    ),
    (
        &[C::Pick],
        "",
        "Label the links, fields and buttons on screen, then type a label to pick one",
    ),
    (&[C::NextField], "", "Type in the next text field"),
    (
        &[C::Image],
        "",
        "Label the images on screen, then type a label to open one in another program. Opens a PDF at once",
    ),
    (
        &[C::Play],
        "",
        "Play the video or sound on screen, or stop pictures that move. If there are several, type a label",
    ),
    (&[C::CopyAddress], "", "Copy the address of the page"),
    (
        &[C::CopyLink],
        "",
        "Label the links and videos, then type a label to copy the address of one",
    ),
    (
        &[C::Select],
        "",
        "Select text: move with h j k l and w b, v to start, V for the paragraph, y to copy",
    ),
    (
        &[C::SavePicture],
        "",
        "Save the picture or PDF that you have opened by itself",
    ),
    (
        &[C::OpenFile],
        "",
        "Open the file that you have saved last in another program",
    ),
    (&[C::Back, C::Forward], "", "Go back or forward"),
    (
        &[C::PickInTab],
        "",
        "Label the links, then type a label to open one in a new tab behind the page",
    ),
    (
        &[C::OpenInTab],
        "",
        "Open an address or search the web in a new tab",
    ),
    (
        &[C::NextTab, C::PreviousTab],
        "",
        "Go to the next or previous tab",
    ),
    (&[], "1 to 9", "Go to the tab with this number"),
    (
        &[C::CloseTab, C::ReopenTab],
        "",
        "Close the tab, or bring back the one that you closed last",
    ),
    (
        &[C::Open, C::EditAddress],
        "",
        "Open an address or search the web, or edit the current address",
    ),
    (
        &[C::Reload, C::ReloadAll],
        "",
        "Load the page again, or load everything again without reusing any files",
    ),
    (
        &[C::Scripts],
        "",
        "Turn scripts on or off for this site, and load the page again",
    ),
    (
        &[C::Trackers],
        "",
        "Allow or block ads and trackers on this site, and load the page again",
    ),
    (
        &[C::Light],
        "",
        "Show this site in light or dark colors, and load the page again",
    ),
    (
        &[C::Bookmark],
        "",
        "Save the page as a bookmark, or remove its bookmark",
    ),
    (
        &[C::Bookmarks],
        "",
        "Show the bookmarks: type to search, Enter to open, Delete to remove",
    ),
    (
        &[C::History],
        "",
        "Show the pages that you have been to: type to search, Enter to open, Delete to forget",
    ),
    (
        &[C::Files],
        "",
        "Show the files that you have saved: type to search, Enter to open, Delete to remove",
    ),
    (
        &[C::Contents],
        "",
        "Show the table of contents of a PDF: type to search, Enter to go there",
    ),
    (
        &[C::Notes],
        "",
        "Show the notes that people have put on a PDF: type to search, Enter to read one",
    ),
    (
        &[C::Forget],
        "",
        "Forget which pages you have been to, and which files you have saved",
    ),
    (
        &[],
        "Esc",
        "Stop loading or going on, end the search, or stop saving files",
    ),
    (
        &[C::Quit, C::QuitAndForget],
        "",
        "Quit. The tabs come back the next time, but not with the second key",
    ),
];

/// A key with what is held down together with it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    code: KeyCode,
    control: bool,
    alt: bool,
}

/// The keys that have a name and not a letter.
const NAMES: [(KeyCode, &str); 16] = [
    (KeyCode::Char(' '), "Space"),
    (KeyCode::Tab, "Tab"),
    (KeyCode::BackTab, "Shift-Tab"),
    (KeyCode::Enter, "Enter"),
    (KeyCode::Esc, "Esc"),
    (KeyCode::Backspace, "Backspace"),
    (KeyCode::Delete, "Delete"),
    (KeyCode::Insert, "Insert"),
    (KeyCode::Up, "Up"),
    (KeyCode::Down, "Down"),
    (KeyCode::Left, "Left"),
    (KeyCode::Right, "Right"),
    (KeyCode::Home, "Home"),
    (KeyCode::End, "End"),
    (KeyCode::PageUp, "PageUp"),
    (KeyCode::PageDown, "PageDown"),
];
const FUNCTION_KEYS: u8 = 12;

impl Key {
    /// Reads a name like `x`, `Tab`, `ctrl-d` or `alt-left`. Only the case of single letters matters.
    pub fn parse(name: &str) -> Option<Self> {
        let mut key = Self {
            code: KeyCode::Null,
            control: false,
            alt: false,
        };
        let mut rest = name;
        while let Some((start, end)) = rest.split_once('-').filter(|(_, end)| !end.is_empty()) {
            match start.to_ascii_lowercase().as_str() {
                "ctrl" if !key.control => key.control = true,
                "alt" if !key.alt => key.alt = true,
                _ => break,
            }
            rest = end;
        }
        let mut letters = rest.chars();
        key.code = match (letters.next()?, letters.next()) {
            (letter, None) if letter.is_whitespace() || letter.is_control() => return None,
            // Terminals do not tell these apart.
            (letter, None) if key.control => KeyCode::Char(letter.to_ascii_lowercase()),
            (letter, None) => KeyCode::Char(letter),
            _ => {
                let mut names = NAMES.iter();
                let named = names.find(|(_, name)| name.eq_ignore_ascii_case(rest));
                named.map(|(code, _)| *code).or_else(|| {
                    let number = rest.strip_prefix(['F', 'f'])?.parse().ok()?;
                    (1..=FUNCTION_KEYS)
                        .contains(&number)
                        .then_some(KeyCode::F(number))
                })?
            }
        };
        Some(key)
    }

    /// Whether it does something that the user can always rely on.
    fn is_fixed(self) -> bool {
        match self.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('1'..='9') => true,
            KeyCode::Char('c') => self.control,
            _ => false,
        }
    }
}

impl From<KeyEvent> for Key {
    fn from(event: KeyEvent) -> Self {
        let control = event.modifiers.contains(KeyModifiers::CONTROL);
        Self {
            code: match event.code {
                KeyCode::Char(letter) if control => KeyCode::Char(letter.to_ascii_lowercase()),
                code => code,
            },
            control,
            alt: event.modifiers.contains(KeyModifiers::ALT),
        }
    }
}

impl From<Key> for KeyEvent {
    fn from(key: Key) -> Self {
        let mut modifiers = KeyModifiers::NONE;
        modifiers.set(KeyModifiers::CONTROL, key.control);
        modifiers.set(KeyModifiers::ALT, key.alt);
        Self::new(key.code, modifiers)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.control {
            out.write_str("Ctrl-")?;
        }
        if self.alt {
            out.write_str("Alt-")?;
        }
        if let Some((_, name)) = NAMES.iter().find(|(code, _)| *code == self.code) {
            return out.write_str(name);
        }
        match self.code {
            KeyCode::Char(letter) => write!(out, "{letter}"),
            KeyCode::F(number) => write!(out, "F{number}"),
            _ => Ok(()),
        }
    }
}

/// Which key does what.
#[derive(Clone, PartialEq, Debug)]
pub struct Keys {
    all: Vec<(Key, Command)>,
    /// The ones that the user has decided about.
    own: Vec<Key>,
}

impl Default for Keys {
    fn default() -> Self {
        let all = COMMANDS.iter().flat_map(|(command, _, keys)| {
            let keys = keys.iter().filter_map(|name| Key::parse(name));
            keys.map(|key| (key, *command))
        });
        Self {
            all: all.collect(),
            own: Vec::new(),
        }
    }
}

impl Keys {
    /// Has a key do something else, or nothing if that is `none`. Both are names from the settings.
    pub fn set(&mut self, key: &str, command: &str) -> Result<(), String> {
        let name = key;
        let key = Key::parse(name).ok_or_else(|| format!("there is no key named {name}"))?;
        if key.is_fixed() {
            return Err(format!("{key} always does the same"));
        }
        if self.own.contains(&key) {
            return Err(format!("{key} is there for the second time"));
        }
        let found = match command {
            "none" => None,
            name => {
                let mut commands = COMMANDS.iter();
                let found = commands.find(|(_, other, _)| *other == name);
                let found = found.ok_or_else(|| format!("no key can do \"{name}\""))?;
                Some(found.0)
            }
        };
        self.own.push(key);
        self.all.retain(|(other, _)| *other != key);
        self.all.extend(found.map(|command| (key, command)));
        Ok(())
    }

    /// What a key does.
    pub fn command(&self, event: KeyEvent) -> Option<Command> {
        let key = Key::from(event);
        let find = |key: Key| self.all.iter().find(|(other, _)| *other == key);
        // Alt only makes a difference where somebody wants it to.
        let plain = Key { alt: false, ..key };
        let is_open = key.alt && !key.control && !self.own.contains(&key);
        let is_letter = matches!(key.code, KeyCode::Char(_));
        let found = find(key).or_else(|| find(plain).filter(|_| is_open && is_letter));
        found.map(|(_, command)| *command)
    }

    fn all_for(&self, command: Command) -> impl Iterator<Item = Key> {
        let keys = self.all.iter().filter(move |(_, it)| *it == command);
        keys.map(|(key, _)| *key)
    }

    /// The key to tell the user about.
    pub fn hint(&self, command: Command) -> Option<Key> {
        self.all_for(command).next()
    }

    /// The start of an advice, such as `Press r`.
    pub fn press(&self, command: Command) -> String {
        match self.hint(command) {
            Some(key) => format!("Press {key}"),
            None => {
                let name = COMMANDS.iter().find(|(it, ..)| *it == command);
                let name = name.map_or("", |(_, name, _)| name);
                format!("Choose a key for \"{name}\" in the settings")
            }
        }
    }

    /// A list for the status bar, such as `f:pick  J K:switch`. What has no key is left out.
    pub fn list(&self, items: &[(&[Command], &str)]) -> String {
        let items = items.iter().filter_map(|(commands, label)| {
            let keys = commands.iter().filter_map(|command| self.hint(*command));
            let keys = keys.map(|key| key.to_string()).collect::<Vec<_>>();
            (!keys.is_empty()).then(|| format!("{}:{label}", keys.join(" ")))
        });
        items.collect::<Vec<_>>().join("  ")
    }

    /// A row for each thing that keys can do.
    pub fn help(&self) -> String {
        const WIDTH: usize = 17;
        let row = |(commands, fixed, text): &(&[Command], &str, &str)| {
            let hints = commands.iter().map(|it| self.hint(*it));
            let hints: Vec<_> = hints.collect();
            if fixed.is_empty() && hints.iter().all(Option::is_none) {
                return None;
            }
            // The descriptions go by the order of the keys, so one that is missing leaves a gap.
            let names = hints.iter().map(|key| match key {
                Some(key) => key.to_string(),
                None => "(none)".into(),
            });
            let mut shown = (*fixed).to_owned() + &names.collect::<Vec<_>>().join(" ");
            let mut keys: Vec<_> = commands
                .iter()
                .map(|it| self.all_for(*it).skip(1))
                .collect();
            loop {
                // The other keys for the same are only there if there is room for them.
                let next = keys.iter_mut().filter_map(Iterator::next);
                let next: Vec<_> = next.map(|key| key.to_string()).collect();
                let more = next.join(" ");
                if more.is_empty() || shown.len() + 1 + more.len() > WIDTH {
                    break;
                }
                shown = shown + " " + &more;
            }
            Some(format!("  {shown:<WIDTH$}  {text}\n"))
        };
        HELP.iter().filter_map(row).collect()
    }
}

/// The key that a list like `f:pick  H:back` or `Enter to send, Esc: done` names at a place.
pub fn key_at(list: &str, separator: &str, col: usize) -> Option<Key> {
    use crate::screen::width;
    let mut start = 0;
    let (item, place) = list.split(separator).find_map(|item| {
        let place = col.checked_sub(start)?;
        start += width(item) + separator.len();
        (place < width(item)).then_some((item, place))
    })?;
    // The first letter can be a colon itself.
    let first = item.chars().next()?.len_utf8();
    let colon = item[first..].find(':').map(|end| first + end);
    let names = &item[..colon.or_else(|| item.find(" to "))?];
    let mut start = 0;
    let keys = names.split(' ').map(|name| {
        let from = start;
        start += width(name) + 1;
        Some((from, Key::parse(name)?))
    });
    let keys: Vec<_> = keys.collect::<Option<_>>()?;
    let is_name = place < width(names);
    let pointed = keys.iter().rfind(|(from, _)| is_name && *from <= place);
    pointed.or(keys.first()).map(|(_, key)| *key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn does(keys: &Keys, name: &str) -> Option<Command> {
        keys.command(Key::parse(name).unwrap().into())
    }

    #[test]
    fn keys_have_names() {
        for (name, shown) in [
            ("x", "x"),
            ("X", "X"),
            ("-", "-"),
            ("ctrl--", "Ctrl--"),
            ("Ctrl-D", "Ctrl-d"),
            ("alt-ctrl-x", "Ctrl-Alt-x"),
            ("ALT-LEFT", "Alt-Left"),
            ("shift-tab", "Shift-Tab"),
            ("space", "Space"),
            ("f12", "F12"),
            ("=", "="),
            ("é", "é"),
        ] {
            let key = Key::parse(name).unwrap();
            assert_eq!(key.to_string(), shown);
            assert_eq!(Key::parse(shown), Some(key));
            assert_eq!(Key::from(KeyEvent::from(key)), key);
        }
        for name in [
            "",
            " ",
            "xy",
            "ctrl-",
            "ctrl-ctrl-x",
            "f0",
            "f13",
            "super-x",
            "\u{1b}",
        ] {
            assert_eq!(Key::parse(name), None, "{name:?}");
        }
    }

    #[test]
    fn everything_has_a_name_a_key_and_a_description() {
        let keys = Keys::default();
        let readme = include_str!("../README.md");
        for (index, (command, name, own)) in COMMANDS.iter().enumerate() {
            assert!(
                COMMANDS[..index]
                    .iter()
                    .all(|(other, it, _)| other != command && it != name)
            );
            assert_eq!(keys.all_for(*command).count(), own.len(), "{name}");
            for key in *own {
                assert_eq!(does(&keys, key), Some(*command), "{key}");
            }
            assert!(readme.contains(&format!("`{name}`")), "{name}");
            let is_told = HELP.iter().any(|(commands, ..)| commands.contains(command));
            assert!(is_told || *command == Command::PreviousField, "{name}");
        }
    }

    #[test]
    fn people_can_choose_other_keys() {
        let mut keys = Keys::default();
        keys.set("ctrl-r", "reload").unwrap();
        keys.set("x", "none").unwrap();
        keys.set("n", "next tab").unwrap();
        assert_eq!(does(&keys, "ctrl-r"), Some(Command::Reload));
        assert_eq!(does(&keys, "r"), Some(Command::Reload));
        assert_eq!(does(&keys, "x"), None);
        assert_eq!(does(&keys, "n"), Some(Command::NextTab));
        assert_eq!(keys.press(Command::Reload), "Press r");
        let none = "Choose a key for \"close tab\" in the settings";
        assert_eq!(keys.press(Command::CloseTab), none);
        let list: &[(&[Command], &str)] = &[
            (&[C::NextTab, C::PreviousTab], "switch"),
            (&[C::CloseTab], "close"),
            (&[C::NextField], "type"),
        ];
        assert_eq!(keys.list(list), "J K:switch  Tab:type");
        for (key, command, problem) in [
            ("x", "quit", "x is there for the second time"),
            ("hyper", "quit", "there is no key named hyper"),
            ("y", "dance", "no key can do \"dance\""),
            ("esc", "quit", "Esc always does the same"),
            ("5", "quit", "5 always does the same"),
            ("ctrl-c", "none", "Ctrl-c always does the same"),
        ] {
            assert_eq!(keys.set(key, command), Err(problem.into()));
        }
    }

    #[test]
    fn alt_makes_no_difference_unless_somebody_wants_that() {
        let mut keys = Keys::default();
        assert_eq!(does(&keys, "alt-j"), Some(Command::LineDown));
        assert_eq!(does(&keys, "alt-left"), Some(Command::Back));
        assert_eq!(does(&keys, "left"), None);
        assert_eq!(does(&keys, "ctrl-s"), None);
        keys.set("alt-j", "none").unwrap();
        assert_eq!(does(&keys, "alt-j"), None);
    }

    #[test]
    fn the_help_names_the_keys_of_the_user() {
        let mut keys = Keys::default();
        let help = keys.help();
        assert!(
            help.starts_with("  j k Down Up        Scroll by a line\n"),
            "{help}"
        );
        assert!(help.contains("\n  1 to 9             Go to the tab"));
        keys.set("q", "none").unwrap();
        keys.set("Q", "none").unwrap();
        keys.set("m", "none").unwrap();
        keys.set("ctrl-q", "quit").unwrap();
        let help = keys.help();
        assert!(help.contains("\n  Ctrl-q (none)      Quit."));
        assert!(!help.contains("Save the page as a bookmark"));
    }

    #[test]
    fn keys_are_found_by_their_names() {
        let key = |list: &str, col| key_at(list, "  ", col).map(|key| key.to_string());
        let list = "f:pick  J K:switch  Tab:type  Ctrl-x F2:both  :::colon";
        let found = |col| key(list, col).unwrap_or_default();
        assert_eq!([0, 5].map(found), ["f"; 2]);
        assert_eq!([6, 7, 28, 90].map(found), [""; 4]);
        assert_eq!([8, 9, 10, 17].map(found), ["J", "J", "K", "J"]);
        assert_eq!([20, 27].map(found), ["Tab"; 2]);
        assert_eq!(
            [30, 35, 37, 41].map(found),
            ["Ctrl-x", "Ctrl-x", "F2", "Ctrl-x"]
        );
        assert_eq!(found(46), ":");
        assert_eq!(key_at("a page: title", ", ", 0), None);
        assert_eq!(key_at("Enter to send", ", ", 9), Key::parse("enter"));
    }
}
