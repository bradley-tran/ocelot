//! Lists that the user can see instead of the page: their bookmarks, the pages that they have been to, the files that
//! they have saved, and the chapters and notes of a PDF.

use jiff::tz::TimeZone;

use super::*;
use crate::bookmarks::Bookmark;
use crate::find::{Letters, has_words};
use crate::paper::{Chapter, Note};
use crate::saved::{SavedFile, name_of};
use crate::times::{WIDEST, when};
use crate::visited::{Known, now};

/// Which list the user sees.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum List {
    Bookmarks,
    History,
    Files,
    /// The chapters of the PDF on screen.
    Contents,
    /// What people have written on its pages.
    Notes,
}

/// A list that is on screen.
pub struct Listing {
    pub list: List,
    /// Only what has these words is shown.
    pub filter: Prompt,
    /// Position among what is shown.
    pub picked: usize,
    /// The file that is picked. Others can come and go while the user looks at the list.
    file: Option<PathBuf>,
}

/// Something in a list.
enum Item<'a> {
    Bookmark(&'a Bookmark),
    Page(&'a Known),
    /// A file on its way.
    Download(&'a Download),
    /// A file that nobody is getting the rest of.
    Start(&'a Unfinished),
    File(&'a SavedFile),
    /// A chapter with the address of the file.
    Chapter(Rc<[Chapter]>, usize, &'a Url),
    /// The same for a note on a page.
    Note(Rc<[Note]>, usize, &'a Url),
}

/// The same, for doing something with it.
enum Thing {
    Page(Url),
    /// A note, by the number of its page and its own.
    Note(Url, u32, u32),
    Download(PathBuf),
    Start(Box<Unfinished>),
    File(PathBuf),
}

impl Item<'_> {
    fn thing(&self) -> Option<Thing> {
        Some(match self {
            Self::Bookmark(mark) => Thing::Page(mark.url.clone()),
            Self::Page(known) => Thing::Page(Url::parse(&known.address).ok()?),
            Self::Download(download) => Thing::Download(download.path()),
            Self::Start(start) => Thing::Start(Box::new((*start).clone())),
            Self::File(file) => Thing::File(file.path.clone()),
            Self::Chapter(all, index, file) => {
                let mut url = (*file).clone();
                url.set_fragment(Some(&all[*index].address()));
                Thing::Page(url)
            }
            Self::Note(all, index, file) => {
                let mut url = (*file).clone();
                url.set_fragment(Some(&all[*index].address()));
                Thing::Note(url, all[*index].page, *index as u32)
            }
        })
    }

    fn file(&self) -> Option<PathBuf> {
        match self {
            Self::Bookmark(_) | Self::Page(_) | Self::Chapter(..) | Self::Note(..) => None,
            Self::Download(download) => Some(download.path()),
            Self::Start(start) => Some(start.path()),
            Self::File(file) => Some(file.path.clone()),
        }
    }
}

/// What a row of a list says.
struct Entry {
    name: String,
    more: String,
    end: String,
    is_faint: bool,
}

impl Viewer {
    /// Shows a list, unless there is nothing in it.
    pub(super) fn show_list(&mut self, list: List) {
        let result = match list {
            List::Bookmarks => self.bookmarks.refresh(),
            List::History => {
                self.note_visits();
                self.visited.refresh()
            }
            List::Files => {
                self.starts = self.shelf.free();
                self.saved_files.refresh()
            }
            List::Contents | List::Notes => Ok(()),
        };
        if let Err(message) = result {
            self.message = Some(message);
        } else if self.items(list, "").is_empty() {
            self.message = Some(match list {
                List::Bookmarks => {
                    let press = self.keys.press(Command::Bookmark);
                    format!("No bookmarks yet. {press} to save the page you are on")
                }
                List::History => "You have not been to any page yet".into(),
                List::Files => "No file has been saved yet".into(),
                List::Contents => "This PDF has no table of contents".into(),
                List::Notes => "Nobody has written a note in this PDF".into(),
            });
        } else {
            self.show_listing(list, Prompt::default(), 0);
        }
    }

    /// Shows the chapters of a PDF, where the one is picked that the user is in.
    pub(super) fn show_contents(&mut self) {
        let chapter = {
            let page = self.page();
            let page = page.as_ref().map(|page| page.borrow());
            let Some(paper) = page.as_ref().and_then(|page| page.paper.as_ref()) else {
                return self.message = Some("Only a PDF can have a table of contents here".into());
            };
            if paper.chapters.is_none() {
                return self.message = Some("The table of contents is not there yet".into());
            }
            // Going to a chapter leaves a row above it.
            paper.chapter_at(self.top() + 2)
        };
        self.show_list(List::Contents);
        if let Mode::List(listing) = &mut self.mode {
            listing.picked = chapter.unwrap_or(0);
        }
    }

    /// Shows what people have written on the pages of a PDF. The first note is picked that is not above the screen.
    pub(super) fn show_notes(&mut self) {
        let first = {
            let page = self.page();
            let page = page.as_ref().map(|page| page.borrow());
            let Some(paper) = page.as_ref().and_then(|page| page.paper.as_ref()) else {
                return self.message = Some("Only a PDF can have notes here".into());
            };
            if paper.notes.is_empty() && page.as_ref().is_some_and(|page| page.awaits_letters()) {
                return self.message = Some("The notes are not there yet".into());
            }
            let mut notes = paper.notes.values().flat_map(|notes| notes.iter());
            let top = self.top();
            notes.position(|note| paper.row_of(&note.address()).is_some_and(|row| row >= top))
        };
        self.show_list(List::Notes);
        if let Mode::List(listing) = &mut self.mode {
            listing.picked = first.unwrap_or(0);
        }
    }

    fn show_listing(&mut self, list: List, filter: Prompt, picked: usize) {
        let items = self.items(list, filter.text());
        let file = items.get(picked).and_then(Item::file);
        self.mode = Mode::List(Listing {
            list,
            filter,
            picked,
            file,
        });
    }

    /// What a list has with all of these words.
    fn items(&self, list: List, words: &str) -> Vec<Item<'_>> {
        match list {
            List::Bookmarks => {
                let marks = self.bookmarks.search(words);
                marks.into_iter().map(Item::Bookmark).collect()
            }
            List::History => {
                let words: Vec<_> = words.split_whitespace().map(Letters::new).collect();
                let has_words = |known: &&Known| {
                    let letters = known.letters();
                    words.iter().all(|word| letters.place_of(word).is_some())
                };
                let pages = self.visited.all().iter().rev();
                match words.is_empty() {
                    true => pages.map(Item::Page).collect(),
                    false => pages.filter(has_words).map(Item::Page).collect(),
                }
            }
            List::Files => {
                let downloads = self.downloads.iter().map(Item::Download);
                let starts = self.starts.iter().map(Item::Start);
                let files = self.saved_files.all().iter().rev().map(Item::File);
                let all = downloads.chain(starts).chain(files);
                all.filter(|item| {
                    let Entry { name, more, .. } = self.entry(item);
                    has_words(&format!("{name} {more}"), words)
                })
                .collect()
            }
            List::Contents => {
                let chapters = self.page().and_then(|page| {
                    let page = page.borrow();
                    page.paper.as_ref()?.chapters.clone()
                });
                let entry = self.tab.history.get(self.tab.current);
                let (Some(all), Some(entry)) = (chapters, entry) else {
                    return Vec::new();
                };
                let found = (0..all.len()).filter(|index| has_words(&all[*index].title, words));
                found
                    .map(|index| Item::Chapter(all.clone(), index, &entry.url))
                    .collect()
            }
            List::Notes => self.notes(words),
        }
    }

    fn notes(&self, words: &str) -> Vec<Item<'_>> {
        let notes = self.page().and_then(|page| {
            let page = page.borrow();
            let notes = page.paper.as_ref()?.notes.values().cloned();
            Some(notes.collect::<Vec<_>>())
        });
        let entry = self.tab.history.get(self.tab.current);
        let (Some(pages), Some(entry)) = (notes, entry) else {
            return Vec::new();
        };
        let has_words = |note: &Note| {
            let said = note.said.iter();
            let all: Vec<_> = said
                .map(|said| format!("{} {}", said.author, said.text))
                .collect();
            has_words(&all.join(" "), words)
        };
        let on_page = |all: Rc<[Note]>| {
            let found: Vec<_> = (0..all.len())
                .filter(|index| has_words(&all[*index]))
                .collect();
            let items = found.into_iter();
            items.map(move |index| Item::Note(all.clone(), index, &entry.url))
        };
        pages.into_iter().flat_map(on_page).collect()
    }

    pub(super) fn key_in_list(&mut self, key: KeyEvent, listing: Listing) {
        let Listing {
            list,
            mut filter,
            mut picked,
            ..
        } = listing;
        let items = self.items(list, filter.text());
        let (count, thing) = (items.len(), items.get(picked).and_then(Item::thing));
        match (key.code, thing) {
            (KeyCode::Esc, _) => return,
            (KeyCode::Enter, Some(Thing::Page(url))) => {
                return self.open_in(url, key.modifiers.contains(KeyModifiers::ALT));
            }
            (KeyCode::Enter, Some(Thing::Note(url, page, number))) => {
                self.open(url);
                return self.read_note(page, number);
            }
            (KeyCode::Enter, Some(Thing::File(file))) => return self.show_file(file),
            (KeyCode::Enter, Some(Thing::Start(start))) => {
                self.go_on_saving(&start);
                self.starts = self.shelf.free();
            }
            (KeyCode::Enter, Some(Thing::Download(file))) => {
                let name = shorten_middle(&name_of(&file), saving::LONGEST_NAME);
                self.message = Some(format!("{name} is not saved yet"));
            }
            (KeyCode::Delete, Some(thing)) if !matches!(list, List::Contents | List::Notes) => {
                self.remove(list, thing);
                picked = picked.min(count.saturating_sub(2));
                if self.items(list, "").is_empty() {
                    return;
                }
            }
            (KeyCode::Enter | KeyCode::Delete, None) => {}
            (KeyCode::Delete, _) if matches!(list, List::Contents | List::Notes) => {}
            _ => self.list_key(key, &mut filter, &mut picked, count),
        }
        self.show_listing(list, filter, picked);
    }

    fn remove(&mut self, list: List, thing: Thing) {
        let result = match thing {
            Thing::Page(url) if list == List::Bookmarks => self.bookmarks.remove(&url),
            Thing::Page(url) => self.visited.forget(url.as_str()),
            Thing::Download(file) => {
                let place = self.downloads.iter().position(|it| it.path() == file);
                if let Some(place) = place {
                    let download = self.downloads.remove(place);
                    let name = shorten_middle(&download.name, saving::LONGEST_NAME);
                    self.message = Some(format!("Stopped saving {name}"));
                    download.stop();
                }
                Ok(())
            }
            Thing::Start(start) => {
                self.delete_start(&start);
                self.starts = self.shelf.free();
                Ok(())
            }
            Thing::File(file) => self.saved_files.forget(&file),
            Thing::Note(..) => Ok(()),
        };
        self.report(result);
    }

    /// Whether the user looks at their files, so that they see what becomes of them.
    pub(super) fn sees_files(&self) -> bool {
        matches!(&self.mode, Mode::List(listing) if listing.list == List::Files)
    }

    /// Stays at the file that the user has picked, because others have come or gone.
    pub(super) fn follow_picked_file(&mut self) {
        if !self.sees_files() {
            return;
        }
        self.starts = self.shelf.free();
        let Mode::List(listing) = &self.mode else {
            return;
        };
        let items = self.items(listing.list, listing.filter.text());
        let same = |item: &Item| item.file().is_some() && item.file() == listing.file;
        let place = items.iter().position(same);
        let picked = place.unwrap_or(listing.picked.min(items.len().saturating_sub(1)));
        if let Mode::List(listing) = &mut self.mode {
            listing.picked = picked;
        }
    }

    pub(super) fn click_list(&mut self, mut listing: Listing, place: Place, in_tab: bool) {
        let index = first_shown(listing.picked, self.rows) + place.row;
        let items = self.items(listing.list, listing.filter.text());
        let thing = items.get(index).and_then(Item::thing);
        // There is no reason to stay in the list if there is nothing behind it.
        let stays = in_tab && !self.tab.history.is_empty();
        match thing {
            Some(Thing::Page(url)) if !stays => return self.open(url),
            Some(Thing::Page(url)) => self.open_tab(Request::get(url), false, None),
            Some(_) if !in_tab => {
                listing.picked = index;
                return self.key_in_list(KeyCode::Enter.into(), listing);
            }
            _ => {}
        }
        self.mode = Mode::List(listing);
    }

    /// The part of a list that is on screen, if the user is looking at one.
    pub(super) fn list_rows(&self) -> Option<Vec<String>> {
        let Mode::List(listing) = &self.mode else {
            return None;
        };
        let items = self.items(listing.list, listing.filter.text());
        let first = first_shown(listing.picked, self.rows);
        let names = match listing.list {
            // All of them, so that the addresses stay where they are while the user scrolls.
            List::Bookmarks | List::History => {
                let titles = items.iter().map(|item| match item {
                    Item::Bookmark(mark) => mark.title.as_str(),
                    Item::Page(known) => known.title.as_str(),
                    _ => "",
                });
                title_cols(titles, self.cols)
            }
            List::Files => {
                let names: Vec<_> = items.iter().map(|item| self.entry(item).name).collect();
                title_cols(names.iter().map(String::as_str), self.cols)
            }
            // Who has written it comes first.
            List::Notes => {
                let names = items.iter().map(|item| width(&self.entry(item).name));
                names.max().unwrap_or(0).min(self.cols / 4)
            }
            // There is nothing else but the numbers of the pages.
            List::Contents => {
                let titles = items.iter().map(|item| width(&self.entry(item).name));
                titles.max().unwrap_or(0).min(self.cols.saturating_sub(12))
            }
        };
        let shown = items.iter().enumerate().skip(first).take(self.rows);
        let entries: Vec<_> = shown
            .map(|(index, item)| (index == listing.picked, self.entry(item)))
            .collect();
        let ends = entries.iter().map(|(_, entry)| width(&entry.end)).max();
        let sizes = (names, ends.unwrap_or(0), self.cols);
        let rows = entries.into_iter().map(|(is_picked, entry)| {
            let style = match is_picked {
                true => (self.palette.active.as_str(), ""),
                false if entry.is_faint => ("\x1b[0;2m", ""),
                false => ("\x1b[0m", "\x1b[2m"),
            };
            let name = match listing.list {
                List::Files => shorten_middle(&entry.name, names),
                _ => icons::shorten(&entry.name, names),
            };
            row_of([" ", &name, &entry.more, &entry.end], sizes, style)
        });
        Some(rows.collect())
    }

    fn entry(&self, item: &Item) -> Entry {
        let place = |file: &Path, address: Option<&Url>| {
            let folder = saving::in_folder(file.parent().unwrap_or(file));
            match address.and_then(Url::host_str) {
                Some(host) => format!("{folder} from {host}"),
                None => folder,
            }
        };
        match item {
            Item::Bookmark(mark) => Entry {
                name: mark.title.clone(),
                more: short_address(&mark.url),
                end: String::new(),
                is_faint: false,
            },
            Item::Page(known) => Entry {
                name: known.title.clone(),
                more: Url::parse(&known.address)
                    .map_or(known.address.clone(), |url| short_address(&url)),
                end: when(known.last, now(), &TimeZone::system()),
                is_faint: false,
            },
            Item::Download(download) => {
                let share = saving::share_text(download.saved(), download.size());
                let waits = if download.is_waiting() {
                    " (waiting)"
                } else {
                    ""
                };
                Entry {
                    name: download.name.clone(),
                    more: place(&download.path(), Some(&download.address)),
                    end: format!("↓ {share}{waits}"),
                    is_faint: false,
                }
            }
            Item::Start(start) => Entry {
                name: start.name(),
                more: place(&start.path(), Some(&start.address)),
                end: format!(
                    "{} is here",
                    saving::share_text(start.saved(), start.about.size)
                ),
                is_faint: false,
            },
            Item::File(file) => Entry {
                name: file.name(),
                more: place(&file.path, file.address.as_ref()),
                end: match file.is_gone {
                    true => "gone".into(),
                    false => {
                        let time = when(file.time, now(), &TimeZone::system());
                        format!("{}  {time:>WIDEST$}", size_text(file.size))
                    }
                },
                is_faint: file.is_gone,
            },
            Item::Chapter(all, index, _) => {
                let chapter = &all[*index];
                Entry {
                    name: "  ".repeat(chapter.depth.into()) + &chapter.title,
                    more: String::new(),
                    end: (chapter.page + 1).to_string(),
                    is_faint: false,
                }
            }
            Item::Note(all, index, _) => {
                let note = &all[*index];
                let (first, answers) = (&note.said[0], note.said.len() - 1);
                let answers = match answers {
                    0 => String::new(),
                    1 => "1 answer  ".into(),
                    count => format!("{count} answers  "),
                };
                Entry {
                    name: first.author.clone(),
                    more: first.text.split_whitespace().collect::<Vec<_>>().join(" "),
                    end: format!("{answers}{}", note.page + 1),
                    is_faint: false,
                }
            }
        }
    }
}

/// The address of a page without what is the same for most of them.
fn short_address(url: &Url) -> String {
    let address = address::readable(url);
    match address.strip_prefix("https://") {
        Some(rest) => rest.to_owned(),
        None => address,
    }
}

/// How many cells a list has for the titles of pages. The rest is for addresses, which are the only thing
/// that some pages have.
pub fn title_cols<'a>(titles: impl Iterator<Item = &'a str>, cols: usize) -> usize {
    let widest = titles.map(width).max();
    widest.unwrap_or(0).min(cols.saturating_sub(2) * 3 / 5)
}

/// A row of a list of pages, with a style for the title and what is different for the address.
pub fn page_row(
    mark: &str,
    title: &str,
    url: &Url,
    titles: usize,
    cols: usize,
    style: (&str, &str),
) -> String {
    let title = icons::shorten(title, titles);
    row_of(
        [mark, &title, &short_address(url), ""],
        (titles, 0, cols),
        style,
    )
}

/// A row of a list with a mark, a name, more about it, and what is at the right. The names and the ends each have
/// some cells in every row.
fn row_of(
    [mark, name, more, end]: [&str; 4],
    (names, ends, cols): (usize, usize, usize),
    (style, faint): (&str, &str),
) -> String {
    let gap = |size: usize| if size == 0 { 0 } else { size + 2 };
    let space = cols.saturating_sub(2);
    let edge = (cols - space) / 2;
    // What is at the end is only worth it if there is something before it.
    let ends = if gap(names) + gap(ends) < space {
        ends
    } else {
        0
    };
    let end = match ends {
        0 => String::new(),
        _ => " ".repeat((2 + ends).saturating_sub(width(end))) + end,
    };
    let name = match names {
        0 => String::new(),
        _ => fit(name, names) + "  ",
    };
    let more = fit(more, space.saturating_sub(gap(names) + gap(ends)));
    let (mark, last) = (fit(mark, edge), fit("", edge));
    format!("{style}{mark}{name}{faint}{more}{end}{last}\x1b[0m")
}

#[cfg(test)]
mod tests;
