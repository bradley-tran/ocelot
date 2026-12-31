//! What the user has decided on in the file `settings`, which has lines like `search = https://…`.
//! It is read whenever it is needed, so that changes have an effect at once.

use std::path::Path;

use reqwest::Proxy;
use url::Url;
use url::form_urlencoded::byte_serialize;

use crate::files;
use crate::keys::Keys;
use crate::palette::Palette;
use crate::proxy;

/// Needs scripts. Its page for browsers without them has asked for proof that Ocelot is no robot.
const SEARCH: &str = "https://duckduckgo.com/?q=%s";

/// Which colors pages should have.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Colors {
    /// Those that go with the background of the terminal.
    Terminal,
    Light,
    Dark,
}

#[derive(PartialEq, Debug)]
pub struct Settings {
    /// The address of a search, with `%s` in place of the words.
    search: String,
    /// Whether the user can click on things. If not, the terminal selects text with the mouse.
    pub mouse: bool,
    /// Whether the tabs come back the next time.
    pub remember: bool,
    /// Whether to keep a list of the pages that the user has been to.
    pub history: bool,
    pub colors: Colors,
    /// Whether the terminal draws pictures itself if it can. If not, they consist of blocks everywhere.
    pub sharp_pictures: bool,
    /// Whether titles have large letters if the terminal can draw them.
    pub large_titles: bool,
    /// Whether some areas of a page scroll by themselves. If not, the page shows all that is in them.
    pub areas_scroll: bool,
    /// Whether pictures with several frames move by themselves.
    pub motion: bool,
    /// Whether videos have a window of their own, also if the terminal could show them on the page.
    pub windows: bool,
    pub keys: Keys,
    pub palette: Palette,
}

impl Settings {
    /// Gives the usual settings if there is no such file.
    pub fn read(file: Option<&Path>) -> Result<Self, String> {
        Self::look_into(file, Self::parse)
    }

    /// Only the proxy, which other mistakes in the file do not change.
    pub fn proxy(file: Option<&Path>) -> Result<Option<(Url, Proxy)>, String> {
        Self::look_into(file, Self::parse_proxy)
    }

    fn look_into<T>(
        file: Option<&Path>,
        parse: impl Fn(&str) -> Result<T, String>,
    ) -> Result<T, String> {
        let content = file.map(files::read).transpose();
        let explain = |error| match file {
            Some(file) => format!("{}: {error}", files::readable(file)),
            None => error,
        };
        let content = content.map_err(explain)?.flatten().unwrap_or_default();
        let content = String::from_utf8(content).map_err(|_| explain("not text".into()))?;
        parse(&content).map_err(explain)
    }

    fn parse_proxy(content: &str) -> Result<Option<(Url, Proxy)>, String> {
        let mut found = None;
        for (index, line) in content.lines().enumerate() {
            let explain = |problem: &str| format!("{problem} in line {}", index + 1);
            let Some(rest) = line.trim().strip_prefix("proxy") else {
                continue;
            };
            let address = rest.trim_start().strip_prefix('=');
            let address = address.ok_or_else(|| explain("there is no ="))?;
            let proxy = proxy::parse(address.trim()).map_err(|problem| explain(&problem))?;
            found = Some(proxy);
        }
        Ok(found)
    }

    fn parse(content: &str) -> Result<Self, String> {
        let mut settings = Self {
            search: SEARCH.into(),
            mouse: true,
            remember: true,
            history: true,
            colors: Colors::Terminal,
            sharp_pictures: true,
            large_titles: true,
            areas_scroll: true,
            motion: true,
            windows: false,
            keys: Keys::default(),
            palette: Palette::default(),
        };
        for (index, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let explain = |problem: &str| format!("{problem} in line {}", index + 1);
            // The key can be an equals sign itself.
            if let Some((key, command)) = line
                .strip_prefix("key ")
                .and_then(|rest| rest.rsplit_once('='))
            {
                let result = settings.keys.set(key.trim(), command.trim());
                result.map_err(|problem| explain(&problem))?;
                continue;
            }
            let (name, value) = line
                .split_once('=')
                .ok_or_else(|| explain("there is no ="))?;
            match (name.trim(), value.trim()) {
                ("search", address) => address.clone_into(&mut settings.search),
                ("mouse", "on") => settings.mouse = true,
                ("mouse", "off") => settings.mouse = false,
                ("mouse", _) => return Err(explain("mouse can be on or off")),
                ("remember", "on") => settings.remember = true,
                ("remember", "off") => settings.remember = false,
                ("remember", _) => return Err(explain("remember can be on or off")),
                ("history", "on") => settings.history = true,
                ("history", "off") => settings.history = false,
                ("history", _) => return Err(explain("history can be on or off")),
                ("colors", "terminal") => settings.colors = Colors::Terminal,
                ("colors", "light") => settings.colors = Colors::Light,
                ("colors", "dark") => settings.colors = Colors::Dark,
                ("colors", _) => return Err(explain("colors can be terminal, light or dark")),
                (name, color) if let Some(name) = name.strip_prefix("color ") => {
                    let result = settings.palette.set(name.trim(), color);
                    result.map_err(|problem| explain(&problem))?;
                }
                // This is for the start, when nothing has been asked for yet.
                ("proxy", address) => {
                    proxy::parse(address).map_err(|problem| explain(&problem))?;
                }
                ("pictures", "sharp") => settings.sharp_pictures = true,
                ("pictures", "blocks") => settings.sharp_pictures = false,
                ("pictures", _) => return Err(explain("pictures can be sharp or blocks")),
                ("areas", "scroll") => settings.areas_scroll = true,
                ("areas", "open") => settings.areas_scroll = false,
                ("areas", _) => return Err(explain("areas can be scroll or open")),
                ("titles", "large") => settings.large_titles = true,
                ("titles", "small") => settings.large_titles = false,
                ("titles", _) => return Err(explain("titles can be large or small")),
                ("motion", "on") => settings.motion = true,
                ("motion", "off") => settings.motion = false,
                ("motion", _) => return Err(explain("motion can be on or off")),
                ("videos", "page") => settings.windows = false,
                ("videos", "window") => settings.windows = true,
                ("videos", _) => return Err(explain("videos can be page or window")),
                _ => return Err(explain("there is no such setting")),
            }
            if settings.search_for("x").is_err() || !settings.search.contains("%s") {
                return Err(explain("search needs an address with %s for the words"));
            }
        }
        Ok(settings)
    }

    /// The address that searches the web for some words.
    pub fn search_for(&self, words: &str) -> Result<Url, String> {
        // A plus only means a space in some parts of an address.
        let words = byte_serialize(words.as_bytes()).collect::<String>();
        let address = self.search.replace("%s", &words.replace('+', "%20"));
        let url = Url::parse(&address).map_err(|error| error.to_string())?;
        match url.scheme() {
            "http" | "https" => Ok(url),
            scheme => Err(format!("cannot search with {scheme}: addresses")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Command, Key};

    fn search(content: &str, words: &str) -> Result<String, String> {
        let url = Settings::parse(content)?.search_for(words)?;
        Ok(url.into())
    }

    #[test]
    fn words_become_part_of_an_address() {
        let found = |words| search("", words).unwrap();
        let start = "https://duckduckgo.com/?q=";
        assert_eq!(found("margay cat"), format!("{start}margay%20cat"));
        assert_eq!(
            found("c++ & #1 100%"),
            format!("{start}c%2B%2B%20%26%20%231%20100%25")
        );
        assert_eq!(found("mèo rừng"), format!("{start}m%C3%A8o%20r%E1%BB%ABng"));
    }

    #[test]
    fn people_can_use_another_search_engine() {
        let content = "# mine\n\n  search=https://a.test/find/%s?again=%s \n";
        assert_eq!(
            search(content, "a/b").unwrap(),
            "https://a.test/find/a%2Fb?again=a%2Fb"
        );
        for (content, expected) in [
            (
                "search = https://a.test/",
                "with %s for the words in line 1",
            ),
            ("\nsearch = a.test/%s", "with %s for the words in line 2"),
            ("search = file:///%s", "with %s for the words in line 1"),
            ("serach = https://a.test/%s", "no such setting in line 1"),
            ("search https://a.test/%s", "no = in line 1"),
        ] {
            let problem = search(content, "x").unwrap_err();
            assert!(problem.ends_with(expected), "{content}: {problem}");
        }
    }

    #[test]
    fn things_can_be_turned_off() {
        let mouse = |content| Settings::parse(content).map(|settings| settings.mouse);
        assert_eq!(mouse(""), Ok(true));
        assert_eq!(mouse("mouse = off"), Ok(false));
        assert_eq!(mouse("mouse=off\nmouse=on"), Ok(true));
        let problem = "mouse can be on or off in line 2".to_owned();
        assert_eq!(mouse("#\nmouse = no"), Err(problem));
        let remember = |content| Settings::parse(content).map(|settings| settings.remember);
        assert_eq!(
            (remember(""), remember("remember = off")),
            (Ok(true), Ok(false))
        );
        assert!(
            remember("remember = no")
                .unwrap_err()
                .starts_with("remember can be")
        );
        let history = |content| Settings::parse(content).map(|settings| settings.history);
        assert_eq!(
            (history(""), history("history = off")),
            (Ok(true), Ok(false))
        );
        let problem = "history can be on or off in line 1".to_owned();
        assert_eq!(history("history = 5"), Err(problem));
    }

    #[test]
    fn people_can_choose_the_colors_of_pages() {
        let colors = |content| Settings::parse(content).map(|settings| settings.colors);
        assert_eq!(colors(""), Ok(Colors::Terminal));
        assert_eq!(colors("colors = dark"), Ok(Colors::Dark));
        assert_eq!(colors("colors = dark\ncolors = light"), Ok(Colors::Light));
        let problem = "colors can be terminal, light or dark in line 1".to_owned();
        assert_eq!(colors("colors = blue"), Err(problem));
    }

    #[test]
    fn pictures_can_consist_of_blocks() {
        let are_sharp = |content| Settings::parse(content).map(|it| it.sharp_pictures);
        assert_eq!(are_sharp(""), Ok(true));
        assert_eq!(are_sharp("pictures = blocks"), Ok(false));
        assert_eq!(are_sharp("pictures = blocks\npictures = sharp"), Ok(true));
        let problem = "pictures can be sharp or blocks in line 1".to_owned();
        assert_eq!(are_sharp("pictures = off"), Err(problem));
    }

    #[test]
    fn titles_can_stay_small() {
        let are_large = |content| Settings::parse(content).map(|it| it.large_titles);
        assert_eq!(are_large(""), Ok(true));
        assert_eq!(are_large("titles = small"), Ok(false));
        assert_eq!(are_large("titles = small\ntitles = large"), Ok(true));
        let problem = "titles can be large or small in line 1".to_owned();
        assert_eq!(are_large("titles = 2"), Err(problem));
    }

    #[test]
    fn areas_can_be_open() {
        let do_scroll = |content| Settings::parse(content).map(|it| it.areas_scroll);
        assert_eq!(do_scroll(""), Ok(true));
        assert_eq!(do_scroll("areas = open"), Ok(false));
        assert_eq!(do_scroll("areas = open\nareas = scroll"), Ok(true));
        let problem = "areas can be scroll or open in line 1".to_owned();
        assert_eq!(do_scroll("areas = closed"), Err(problem));
    }

    #[test]
    fn pictures_can_stand_still() {
        let may_move = |content| Settings::parse(content).map(|it| it.motion);
        assert_eq!(may_move(""), Ok(true));
        assert_eq!(may_move("motion = off"), Ok(false));
        assert_eq!(may_move("motion = off\nmotion = on"), Ok(true));
        let problem = "motion can be on or off in line 1".to_owned();
        assert_eq!(may_move("motion = slow"), Err(problem));
    }

    #[test]
    fn videos_can_have_a_window() {
        let have_windows = |content| Settings::parse(content).map(|it| it.windows);
        assert_eq!(have_windows(""), Ok(false));
        assert_eq!(have_windows("videos = window"), Ok(true));
        assert_eq!(have_windows("videos = window\nvideos = page"), Ok(false));
        let problem = "videos can be page or window in line 1".to_owned();
        assert_eq!(have_windows("videos = tab"), Err(problem));
    }

    #[test]
    fn people_can_choose_their_own_keys_and_colors() {
        let content = "key ctrl-x = close tab\nkey = = open\nkey q=none\ncolor menu = #000000";
        let settings = Settings::parse(content).unwrap();
        let hint = |command| settings.keys.hint(command).map(|key| key.to_string());
        assert_eq!(hint(Command::Quit), None);
        let press = |name| settings.keys.command(Key::parse(name).unwrap().into());
        assert_eq!(press("="), Some(Command::Open));
        assert_eq!(press("ctrl-x"), Some(Command::CloseTab));
        assert_ne!(settings.palette, Palette::default());
        for (content, problem) in [
            ("key ctrl-x = dance", "no key can do \"dance\" in line 1"),
            ("\nkey esc = quit", "Esc always does the same in line 2"),
            ("key x", "there is no = in line 1"),
            ("color menu = red", "a color looks like #ffcc00 in line 1"),
            (
                "color sky = #0000ff",
                "the color can be active, menu, found, current, selected or label in line 1",
            ),
        ] {
            assert_eq!(Settings::parse(content), Err(problem.into()));
        }
    }

    #[test]
    fn nothing_goes_around_a_proxy_by_mistake() {
        let find = |content: &str| {
            let found = Settings::parse_proxy(content)?;
            Ok::<_, String>(found.map(|(url, _)| url.to_string()))
        };
        assert_eq!(find("mouse = off\n# proxy = x"), Ok(None));
        let address = "socks5h://127.0.0.1:9050";
        let expected = Ok(Some(address.to_owned()));
        // Mistakes in other lines make no difference.
        assert_eq!(find(&format!("mouse = of\n proxy={address}")), expected);
        assert!(Settings::parse(&format!("proxy = {address}")).is_ok());
        for content in [
            "\nproxy = 127.0.0.1:9050",
            "\nproxy socks5h://a",
            "\nproxy =",
        ] {
            assert!(
                find(content).unwrap_err().ends_with("in line 2"),
                "{content}"
            );
            assert!(Settings::parse(content).is_err(), "{content}");
        }
    }

    #[test]
    fn a_file_with_a_mistake_is_named() {
        let usual = Settings::parse("").unwrap();
        assert_eq!(Settings::read(None), Ok(usual));
        let temp = files::Temp::new("settings");
        std::fs::create_dir_all(&temp.0).unwrap();
        let file = temp.0.join("settings");
        assert_eq!(Settings::read(Some(&file)), Settings::parse(""));
        std::fs::write(&file, "x = 1").unwrap();
        let problem = Settings::read(Some(&file)).unwrap_err();
        let expected = format!("{}: there is no such setting in line 1", file.display());
        assert_eq!(problem, expected);
        std::fs::write(&file, b"\xff").unwrap();
        assert!(
            Settings::read(Some(&file))
                .unwrap_err()
                .ends_with("not text")
        );
    }
}
