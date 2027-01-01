//! Says in the status bar where a link leads before the user opens it. It is about what the mouse is on, or
//! the label that the user has gone to.

use super::videos::Playable;
use super::*;
use crate::screen::shorten;

/// With less than this, an address does not even show its site.
const SHORTEST: usize = 20;
/// The mouse rests somewhere if it has not moved for this long.
const REST: Duration = Duration::from_millis(150);
/// The same after the wheel, which people turn step by step.
const REST_AFTER_WHEEL: Duration = Duration::from_millis(300);

/// Where the mouse is.
pub struct Pointer {
    pub place: Place,
    /// Whether the user has used the mouse last. If not, things can come under it that they do not think about.
    pub is_used: bool,
    /// What the link there says. It may have moved away since.
    lead: Option<String>,
    /// Whether the user has not done anything else since the mouse came to this link.
    is_new: bool,
    /// The message at that time. A later one matters more.
    message: Option<String>,
    /// When it counts as resting. Nothing if the user does something else, or if the page knows that it does.
    rests_at: Option<Instant>,
}

/// The labels on screen, and what the user has done with them.
pub struct Hints {
    pub kind: Hint,
    pub labels: Vec<Label>,
    /// The start of a label.
    pub typed: String,
    /// Position of the label that the user has gone to with the arrow keys.
    pub picked: Option<usize>,
}

impl Hints {
    pub fn new(kind: Hint, spots: &[Spot], cols: usize) -> Self {
        Self {
            kind,
            labels: labels::label(spots, cols),
            typed: String::new(),
            picked: None,
        }
    }

    /// The labels that start with what the user has typed.
    pub fn shown(&self) -> impl Iterator<Item = (usize, &Label)> {
        let all = self.labels.iter().enumerate();
        all.filter(|(_, label)| label.text.starts_with(&self.typed))
    }

    /// Goes to the next label, or to the one before. After the last one comes the first.
    fn step(&mut self, back: bool) {
        let shown: Vec<_> = self.shown().map(|(index, _)| index).collect();
        let place = shown.iter().position(|index| Some(*index) == self.picked);
        let next = match (place, back) {
            (None, false) => 0,
            (None | Some(0), true) => shown.len() - 1,
            (Some(place), false) => (place + 1) % shown.len(),
            (Some(place), true) => place - 1,
        };
        self.picked = shown.get(next).copied();
    }

    fn picked(&self) -> Option<Spot> {
        Some(self.labels[self.picked?].spot)
    }

    fn help(&self) -> &'static str {
        match self.kind {
            Hint::Action => "Type a label to pick it",
            Hint::Tab => "Type a label to open it in a new tab",
            Hint::Copy => "Type a label to copy its address",
            Hint::Image => "Type a label to open its image",
            Hint::Video => "Type a label to play it",
            Hint::Width => "Type a label to switch the width of its box",
        }
    }
}

impl Viewer {
    pub(super) fn hint_key(&mut self, key: KeyEvent, mut hints: Hints) {
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter if let Some(spot) = hints.picked() => {
                return self.pick_label(hints.kind, spot);
            }
            KeyCode::Tab | KeyCode::Down | KeyCode::Right => hints.step(false),
            KeyCode::BackTab | KeyCode::Up | KeyCode::Left => hints.step(true),
            KeyCode::Backspace => {
                hints.typed.pop();
            }
            KeyCode::Char(c) => {
                hints.typed.push(c.to_ascii_lowercase());
                let first = hints.shown().next().map(|(index, _)| index);
                match first.map(|index| &hints.labels[index]) {
                    Some(label) if label.text == hints.typed => {
                        return self.pick_label(hints.kind, label.spot);
                    }
                    Some(_) => {
                        let is_shown = |index: &usize| {
                            let text = &hints.labels[*index].text;
                            text.starts_with(&hints.typed)
                        };
                        hints.picked = hints.picked.filter(is_shown);
                    }
                    None => {
                        hints.typed.pop();
                    }
                }
            }
            _ => {}
        }
        self.mode = Mode::Hints(hints);
    }

    /// What the status bar says while there are labels.
    pub(super) fn hint_text(&self, hints: &Hints, space: usize) -> String {
        let Some(spot) = hints.picked() else {
            let more = match hints.kind {
                Hint::Width => "  (Esc to cancel)",
                _ => "  (Tab: where they lead, Esc to cancel)",
            };
            return format!("{}{more}", hints.help());
        };
        let verb = match hints.kind {
            Hint::Copy => "copy",
            Hint::Video => match self.playable_at(spot) {
                Some(Playable::Picture(mover)) if self.is_moving(mover) => "stop",
                _ => "play",
            },
            Hint::Width => "switch",
            Hint::Action | Hint::Tab | Hint::Image => "open",
        };
        let lead = self.lead(hints.kind, spot);
        let (lead, verb) = match lead {
            Some(lead) => (lead, verb),
            None => (self.use_of(spot).into(), "use"),
        };
        let help = format!("  (Enter to {verb} it, Esc to cancel)");
        let space = space.saturating_sub(width(&help)).max(SHORTEST);
        shorten(&lead, space) + &help
    }

    /// Takes notice of where the mouse is now.
    pub(super) fn hover(&mut self, place: Place) {
        let lead = self.lead_at(place);
        match &mut self.pointer {
            // It is still on the same link.
            Some(pointer) if pointer.lead == lead => {
                (pointer.place, pointer.is_used) = (place, true);
                pointer.rests_at = Some(Instant::now() + REST);
            }
            pointer => {
                *pointer = Some(Pointer {
                    place,
                    is_used: true,
                    lead,
                    is_new: true,
                    message: self.message.clone(),
                    rests_at: Some(Instant::now() + REST),
                });
            }
        }
    }

    /// The mouse only rests somewhere while the user does something else.
    pub(super) fn ignore_pointer(&mut self) {
        if let Some(pointer) = &mut self.pointer {
            (pointer.is_new, pointer.is_used) = (false, false);
            pointer.rests_at = None;
        }
    }

    /// Takes notice of what the wheel has brought under the mouse.
    pub(super) fn hover_again(&mut self, place: Place) {
        self.pointer = None;
        self.hover(place);
        if let Some(pointer) = &mut self.pointer {
            pointer.rests_at = Some(Instant::now() + REST_AFTER_WHEEL);
        }
    }

    /// How long it takes until the mouse rests, if it does not do that yet.
    pub(super) fn rest_pause(&self) -> Option<Duration> {
        let rests_at = self.pointer.as_ref()?.rests_at?;
        Some(rests_at.saturating_duration_since(Instant::now()))
    }

    /// Tells the scripts of the page where the mouse rests.
    pub(super) fn rest_pointer(&mut self) {
        let Some(pointer) = &mut self.pointer else {
            return;
        };
        if pointer.rests_at.take().is_none() {
            return;
        }
        let place = pointer.place;
        let found = self.pointed_at(place);
        let old = self.pointed.take();
        if let Some((page, frame)) = old {
            let is_same = |new: &(Rc<RefCell<Page>>, FrameId, Pointed)| {
                std::ptr::eq(page.as_ptr(), Rc::as_ptr(&new.0)) && frame == new.1
            };
            if !found.as_ref().is_some_and(is_same)
                && let Some(page) = page.upgrade()
            {
                page.borrow_mut().tell(frame, ToPage::Point(None));
            }
        }
        if let Some((page, frame, pointed)) = found {
            page.borrow_mut().tell(frame, ToPage::Point(Some(pointed)));
            self.pointed = Some((Rc::downgrade(&page), frame));
        }
    }

    /// What the mouse is on, for the page in the frame there. Nothing if there is something else than the page.
    fn pointed_at(&self, place: Place) -> Option<(Rc<RefCell<Page>>, FrameId, Pointed)> {
        let is_free = matches!(self.mode, Mode::Normal | Mode::Play | Mode::Edit { .. });
        if place.row >= self.rows || !is_free || self.fills_screen() {
            return None;
        }
        let shared = self.page()?;
        let page = shared.borrow();
        let on_page = self.top() + place.row;
        let (frame, row, col) = page.cell_in(on_page, place.col);
        let action = page.painting.grid.action_at(on_page, place.col);
        let action = action.and_then(|action| page.painting.action(action));
        let node = action
            .filter(|(owner, _)| *owner == frame)
            .and_then(|it| match it.1 {
                Action::Use(node) | Action::Click { node, .. } => Some(*node),
                _ => None,
            });
        drop(page);
        let pointed = Pointed {
            node,
            row,
            col,
            plays_clips: self.plays_clips(),
        };
        Some((shared, frame, pointed))
    }

    /// Where the link under the mouse leads, if the user wants to know that now.
    pub(super) fn pointed(&self) -> Option<String> {
        let pointer = self.pointer.as_ref()?;
        // Scripts may have put something else there.
        let lead = || self.lead_at(pointer.place);
        (pointer.is_new && pointer.message == self.message).then(lead)?
    }

    fn lead_at(&self, place: Place) -> Option<String> {
        match &self.mode {
            Mode::Normal | Mode::Edit { .. } | Mode::Play => {}
            Mode::Hints(hints) => {
                let row = self.tab.history.get(self.tab.current)?.scroll + place.row;
                let mut shown = hints.shown();
                if let Some((_, label)) = shown.find(|(_, label)| label.covers(row, place.col)) {
                    return self.lead(hints.kind, label.spot);
                }
            }
            _ => return None,
        }
        self.lead(Hint::Action, self.spot_at(place)?)
    }

    /// Where something leads that has a label, such as `→ https://a.test/`. Gives nothing if it does not
    /// have an address, or if that only makes sense to the page.
    fn lead(&self, kind: Hint, spot: Spot) -> Option<String> {
        match kind {
            Hint::Action | Hint::Tab | Hint::Copy => self.look_at(spot, |page, action| {
                let sign = match action {
                    Action::Play(_) => '▶',
                    _ => '→',
                };
                let url = page.complete(action.file()?).ok()?;
                Some(format!("{sign} {}", destination(&url, Some(&page.url))?))
            })?,
            Hint::Image => {
                let page = self.page()?;
                let page = page.borrow();
                let (frame, source) = page.painting.image(spot.id)?;
                let part = page.part(frame).unwrap_or(&page);
                let url = part.resolve_image(source).ok()?;
                Some(format!("→ {}", destination(&url, None)?))
            }
            Hint::Video => match self.playable_at(spot)? {
                Playable::Video(video, _) => Some(format!("▶ {}", destination(&video.url, None)?)),
                Playable::Picture(mover) => Some(match self.is_moving(mover) {
                    true => "A picture that moves".into(),
                    false => "A picture that can move".into(),
                }),
            },
            Hint::Width => Some(match self.slider_of(spot)?.is_wide {
                true => "Something in its original width".into(),
                false => "Something that wraps".into(),
            }),
        }
    }

    /// Says what something is that has no address.
    fn use_of(&self, spot: Spot) -> &'static str {
        let element = self.look_at_node(spot);
        match element.and_then(|element| self.control(element)) {
            Some(Control::Text { .. }) => "A text field",
            Some(Control::Select) => "A menu",
            Some(Control::File) => "A field for files",
            Some(Control::Check | Control::Radio) => "A box to check",
            Some(Control::Submit) => "A button that sends the form",
            Some(Control::Reset) => "A button that empties the form",
            Some(Control::Summary) => "A part that opens and closes",
            None => "Only the page knows what this does",
        }
    }

    fn look_at_node(&self, spot: Spot) -> Option<Element> {
        let page = self.page()?;
        let page = page.borrow();
        let (frame, action) = page.painting.action(spot.id)?;
        match action {
            Action::Use(node) | Action::Click { node, .. } => Some(Element { frame, node: *node }),
            _ => None,
        }
    }
}

/// An address as a person would like to see it before they go there. A link to another part of its own page
/// only has the name of that part.
fn destination(url: &Url, page: Option<&Url>) -> Option<String> {
    /// More than this never fits, and some pages have whole pictures in their addresses.
    const LONGEST: usize = 2000;
    let whole = |url: &Url| url[..Position::AfterQuery].to_owned();
    let is_same = page.is_some_and(|page| whole(page) == whole(url));
    match url.scheme() {
        "javascript" | "blob" => None,
        "data" => Some(url.as_str().split([',', ';']).next()?.to_owned()),
        _ if url.as_str().len() > LONGEST => Some(url.as_str()[..LONGEST].to_owned()),
        _ if is_same && url.fragment().is_some() => {
            let whole = address::readable(url);
            Some(whole[whole.find('#')?..].to_owned())
        }
        _ => Some(address::readable(url)),
    }
}

#[cfg(test)]
mod tests;
