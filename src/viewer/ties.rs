//! Pages that know each other because a script of one has opened the tab of the other. They can exchange
//! messages, which logins in a window of their own need. As long as the user looks at one of them, both
//! are running.

use super::tabs::{Presence, TabId};
use super::*;
use crate::page::{Caller, PageId};
use crate::policy::is_same_site;
use crate::wire::{Glimpse, Post, Posted};

/// How the page in another tab has opened a tab.
#[derive(Clone)]
pub struct Opening {
    pub tab: TabId,
    pub page: PageId,
    /// The frame of that page with the script.
    pub frame: FrameId,
    /// What it calls the tab. Empty if it has no name for it.
    pub name: String,
    /// Whether the pages know each other.
    pub is_tied: bool,
}

/// The next thing that happens to one of the pages that run although the user does not see them.
pub async fn awake_news(pages: Vec<(TabId, Rc<RefCell<Page>>)>) -> (TabId, FrameId, News) {
    poll_fn(|cx| {
        for (tab, page) in &pages {
            if let Poll::Ready((frame, news)) = page.borrow_mut().poll_news(cx) {
                return Poll::Ready((*tab, frame, news));
            }
        }
        Poll::Pending
    })
    .await
}

impl Viewer {
    fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.others.iter().chain([&self.tab])
    }

    fn tabs_mut(&mut self) -> impl Iterator<Item = &mut Tab> {
        self.others.iter_mut().chain([&mut self.tab])
    }

    fn tab_with(&self, id: TabId) -> Option<&Tab> {
        self.tabs().find(|tab| tab.id == id)
    }

    /// The page that a tab shows.
    fn page_in(&self, id: TabId) -> Option<Rc<RefCell<Page>>> {
        self.tab_with(id)?.page()
    }

    /// The tab that a page has opened with a script, by the name that it has there.
    fn tab_opened_by(&self, tab: TabId, name: &str) -> Option<TabId> {
        let page = self.page_in(tab)?.borrow().id;
        let is_it = |opening: &Opening| {
            let is_known = opening.is_tied && opening.name == name;
            is_known && opening.tab == tab && opening.page == page
        };
        let found = self
            .tabs()
            .find(|tab| tab.opening.as_ref().is_some_and(is_it));
        found.map(|tab| tab.id)
    }

    /// The page that has opened a tab, for the next page there.
    pub(super) fn caller_of(&self, tab: &Tab) -> Option<Caller> {
        let opening = tab.opening.as_ref().filter(|opening| opening.is_tied)?;
        let page = self.page_in(opening.tab)?;
        let page = page.borrow();
        Some(Caller {
            asker: page.asker_in(opening.frame)?,
            name: opening.name.clone(),
            before: tab.stance.clone().unwrap_or_else(|| page.stance()),
            is_first: tab.stance.is_none(),
        })
    }

    /// Tells the pages that know each other what has become of the others.
    pub(super) fn tend_ties(&mut self) {
        self.check_ties();
        self.rest_others();
        for tab in self.tabs() {
            let Some(opening) = tab.opening.as_ref().filter(|opening| opening.is_tied) else {
                continue;
            };
            let (own, other) = (tab.page(), self.page_in(opening.tab));
            let asker = |page: &Option<Rc<RefCell<Page>>>, frame| {
                let page = page.as_ref()?;
                page.borrow().asker_in(frame)
            };
            let (it, by) = (asker(&own, 0), asker(&other, opening.frame));
            if let (Some(own), Some(it), Some(by)) = (&own, &it, &by) {
                own.borrow_mut().glimpse(0, Window::Opener, by.seen_by(it));
            }
            let glimpse = match (&it, &by) {
                (Some(it), Some(by)) => it.seen_by(by),
                (None, Some(_)) if tab.history.is_empty() => Glimpse::Empty,
                _ => continue,
            };
            if let Some(other) = other.filter(|page| page.borrow().id == opening.page) {
                let window = Window::Opened(opening.name.clone());
                other.borrow_mut().glimpse(opening.frame, window, glimpse);
            }
        }
    }

    /// Ends the ties of a tab that has gone to a page whose server does not want them.
    fn check_ties(&mut self) {
        let mut lost = Vec::new();
        for tab in self.tabs() {
            let Some(page) = tab.page() else { continue };
            let now = page.borrow().stance();
            if tab.stance.as_ref() == Some(&now) {
                continue;
            }
            let keeps = match (&tab.stance, &tab.opening) {
                (Some(before), _) => before.leads_to(&now, false),
                (None, Some(opening)) => self
                    .page_in(opening.tab)
                    .is_none_or(|page| page.borrow().stance().leads_to(&now, true)),
                (None, None) => true,
            };
            lost.push((tab.id, now, keeps));
        }
        for (id, now, keeps) in lost {
            if !keeps {
                self.cut_ties(id);
            }
            if let Some(tab) = self.tabs_mut().find(|tab| tab.id == id) {
                tab.stance = Some(now);
            }
        }
    }

    /// Lets the page of a tab and the others no longer know each other. To them it is as if the other tab
    /// was closed.
    pub(super) fn cut_ties(&mut self, id: TabId) {
        let mut cut = Vec::new();
        for tab in self.tabs_mut() {
            let (own, page) = (tab.id, tab.page());
            let Some(opening) = &mut tab.opening else {
                continue;
            };
            if opening.is_tied && (own == id || opening.tab == id) {
                opening.is_tied = false;
                cut.push(opening.clone());
                if let Some(page) = page {
                    let mut page = page.borrow_mut();
                    page.glimpse(0, Window::Opener, Glimpse::Closed);
                }
            }
        }
        for Opening {
            tab,
            frame,
            name,
            page: opener,
            ..
        } in cut
        {
            let page = self.page_in(tab).filter(|page| page.borrow().id == opener);
            if let Some(page) = page {
                let mut page = page.borrow_mut();
                page.glimpse(frame, Window::Opened(name), Glimpse::Closed);
            }
        }
    }

    /// Puts the tabs to sleep that the user does not see, unless they and the one on screen know each other.
    pub(super) fn rest_others(&mut self) {
        let manner = self.manner(Reuse::Allowed);
        let own = (self.tab.id, self.tab.opening.as_ref());
        for tab in &mut self.others {
            let is_tied = |opening: Option<&Opening>, id| {
                opening.is_some_and(|opening| opening.is_tied && opening.tab == id)
            };
            let is_awake = is_tied(own.1, tab.id) || is_tied(tab.opening.as_ref(), own.0);
            let presence = if is_awake {
                Presence::Awake
            } else {
                Presence::Asleep
            };
            tab.rest(presence, &self.loader, manner);
        }
    }

    /// The pages that run although the user does not see them. Nobody listens to them while the user is in
    /// the middle of something else, because they could close the tab.
    pub(super) fn awake_pages(&self) -> Vec<(TabId, Rc<RefCell<Page>>)> {
        if !self.can_listen() {
            return Vec::new();
        }
        let is_awake = |tab: &&Tab| tab.presence == Presence::Awake;
        let awake = self.others.iter().filter(is_awake);
        awake
            .filter_map(|tab| Some((tab.id, tab.page()?)))
            .collect()
    }

    /// Does what such a page asks for, as long as the user does not have to see it.
    pub(super) fn take_awake_news(&mut self, id: TabId, frame: FrameId, news: News) {
        let Some(page) = self.page_in(id) else { return };
        let rest = page.borrow_mut().take_news(frame, news);
        let Some(tab) = self.others.iter_mut().find(|tab| tab.id == id) else {
            return;
        };
        if page.borrow().is_finished() {
            tab.came = None;
        }
        match rest {
            Some(News::Message(message)) => match message {
                FromPage::Open(open) => {
                    let is_replacement = open.is_replacement;
                    let goal = page.borrow_mut().goal(frame, open);
                    match goal {
                        Ok(Some((Goal::Frame(0), request))) => {
                            self.steer(id, request, is_replacement);
                        }
                        Ok(Some((Goal::Frame(to), request))) => {
                            page.borrow_mut().send_frame(frame, to, request, false);
                        }
                        Ok(Some((Goal::New { name, .. }, request))) => {
                            if let Some(to) = self.tab_opened_by(id, &name) {
                                self.steer(to, request, is_replacement);
                            }
                        }
                        Ok(Some((Goal::Opener, request))) => {
                            self.steer_opener(id, request, is_replacement);
                        }
                        _ => {}
                    }
                }
                FromPage::Entry {
                    entry,
                    url,
                    is_replacement,
                } => {
                    tab.enter(&page, entry, &url, is_replacement);
                }
                FromPage::Post(post) => self.deliver(id, frame, post),
                FromPage::Developed { tile, pixels } => {
                    self.take_pixels(&page, frame, tile, pixels);
                }
                FromPage::Filmed { reel, made } => self.take_film(&page, frame, reel, made),
                FromPage::Close(window) => self.close_window(id, frame, &window),
                FromPage::View(_) | FromPage::Ask { .. } | FromPage::Say(_) => {
                    page.borrow_mut().hold(frame, message);
                }
                _ => {}
            },
            Some(News::Crashed) => {
                let press = self.keys.press(Command::Reload);
                tab.note = Some(format!("{STOPPED}. {press} to load it again"));
            }
            Some(News::File(offer)) => self.offers.push_back(offer),
            _ => {}
        }
    }

    /// Goes to another page in a tab, whether the user sees it or not.
    fn steer(&mut self, id: TabId, request: Request, is_replacement: bool) {
        let Some(tab) = self.tab_with(id) else { return };
        let target = if is_replacement && !tab.history.is_empty() {
            Target::Existing(tab.current)
        } else {
            Target::New
        };
        let loading = self.loading(tab, request, target, Reuse::Allowed);
        let manner = self.manner(Reuse::Allowed);
        if id == self.tab.id {
            self.tab.loading = Some(loading);
        } else if let Some(tab) = self.others.iter_mut().find(|tab| tab.id == id) {
            tab.loading = Some(loading);
            if tab.presence == Presence::Asleep {
                tab.load_on(&self.loader, manner);
            }
        }
    }

    /// Lets a page send the one that has opened it somewhere else. Only pages of the same site can do that,
    /// or others could put a page there that looks like the one that the user has left.
    pub(super) fn steer_opener(&mut self, id: TabId, request: Request, is_replacement: bool) {
        let opening = self.tab_with(id).and_then(|tab| tab.opening.clone());
        let Some(opening) = opening.filter(|opening| opening.is_tied) else {
            return;
        };
        let asker = |tab, frame| {
            let page = self.page_in(tab)?;
            let asker = page.borrow().asker_in(frame)?;
            (!asker.is_nobody).then_some(asker.page)
        };
        if let (Some(own), Some(other)) = (asker(id, 0), asker(opening.tab, opening.frame))
            && is_same_site(&own, &other)
        {
            let page = self.page_in(opening.tab);
            if let Some(page) = page.filter(|_| opening.frame != 0) {
                let mut page = page.borrow_mut();
                page.send_frame(opening.frame, opening.frame, request, false);
            } else {
                self.steer(opening.tab, request, is_replacement);
            }
        }
    }

    /// Shows what the current page wants to have in a window of its own. That is a new tab, or the one
    /// that the page has given this name before. If a script wants it, it says from which frame, and whether
    /// the pages should know each other.
    pub(super) fn open_window(
        &mut self,
        name: &str,
        request: Request,
        script: Option<(FrameId, bool)>,
        is_replacement: bool,
    ) {
        let Some(page) = self.page() else { return };
        let is_wanted = script.is_none_or(|(frame, _)| page.borrow_mut().take_opening(frame));
        let own = self.tab.opening.as_ref();
        if is_wanted && !name.is_empty() && own.is_some_and(|own| own.name == name) {
            return self.go_to(request);
        }
        let (frame, is_tied) = script.unwrap_or_default();
        let opening = Opening {
            tab: self.tab.id,
            page: page.borrow().id,
            frame,
            name: name.to_owned(),
            is_tied,
        };
        // What the user types must not end up somewhere else.
        let is_free = is_wanted
            && match self.mode {
                Mode::Normal => true,
                Mode::Edit { .. } => self.has_entered,
                _ => false,
            };
        let is_known = |other: &Opening| {
            let is_ours = other.tab == opening.tab && other.name == name;
            // A page can always send the windows that it knows somewhere else.
            let is_ours_still = other.is_tied && is_tied && other.page == opening.page;
            !name.is_empty() && is_ours && (is_wanted || is_ours_still)
        };
        let mut others = self.others.iter();
        let found = others.position(|tab| tab.opening.as_ref().is_some_and(is_known));
        let Some(index) = found else {
            if is_free {
                self.leave_mode();
            }
            if is_wanted {
                self.open_tab(request, is_free, Some(opening));
            }
            return;
        };
        let tab = &mut self.others[index];
        let id = tab.id;
        if is_tied {
            tab.opening = Some(opening);
        }
        self.steer(id, request, is_replacement);
        if is_free {
            self.leave_mode();
            self.others[index].opener = Some(self.tab.id);
            self.show_tab(if index < self.place { index } else { index + 1 });
        }
    }

    /// Gives a message from the scripts of a page to those of the page that has opened it, or of one that it
    /// has opened.
    pub(super) fn deliver(&mut self, from: TabId, frame: FrameId, post: Post) {
        let sender = self.page_in(from);
        let sender = sender.and_then(|page| page.borrow().asker_in(frame));
        let opening = self.tab_with(from).and_then(|tab| tab.opening.clone());
        let to = match post.to {
            Window::Opener => opening
                .filter(|opening| opening.is_tied)
                .map(|it| (it.tab, it.frame, Window::Opened(it.name))),
            Window::Opened(name) => {
                let tab = self.tab_opened_by(from, &name);
                tab.map(|tab| (tab, 0, Window::Opener))
            }
            _ => None,
        };
        if let (Some(sender), Some((tab, frame, relation))) = (sender, to)
            && let Some(page) = self.page_in(tab)
        {
            let posted = Posted {
                from: relation,
                site: sender.origin(),
                text: post.text,
                bytes: post.bytes,
                ports: post.ports,
            };
            page.borrow_mut().hand_over(frame, &post.site, posted);
        }
    }

    /// Closes the tab of a page that asks for it, or one that it has opened. Scripts cannot close what the
    /// user has opened.
    pub(super) fn close_window(&mut self, from: TabId, frame: FrameId, window: &Window) {
        let id = match window {
            Window::Own if frame == 0 => Some(from),
            Window::Opened(name) => self.tab_opened_by(from, name),
            _ => None,
        };
        let Some(tab) = id.and_then(|id| self.tab_with(id)) else {
            return;
        };
        let Some(opener) = tab.opening.as_ref().map(|opening| opening.tab) else {
            return;
        };
        if tab.id == self.tab.id {
            if !self.others.is_empty() {
                self.mode = Mode::Normal;
                self.tab.opener = Some(opener);
                self.close_tab();
            }
        } else if let Some(index) = self.others.iter().position(|it| it.id == tab.id) {
            self.close_tab_at(if index < self.place { index } else { index + 1 });
        }
    }
}

#[cfg(test)]
mod tests;
