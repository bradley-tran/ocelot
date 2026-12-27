//! Finds the article of a page.
//!
//! No page says for sure what its article is. The best sign are paragraphs, which are long and have few
//! links. The article is the element that has most of them.

use std::collections::HashSet;

use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use kurbo::Rect;
use rustc_hash::{FxHashMap, FxHashSet};
use style::computed_values::position::T as Position;
use style::computed_values::visibility::T as Visibility;
use style::values::specified::box_::{DisplayInside, DisplayOutside};
use url::Url;

use super::names::{self, Source, Word};
use crate::dom::{attr, is_frame, is_picture, plain_text, shown_around, tag};
use crate::forms::Control;
use crate::paint::{Sight, look};
use crate::screen::width;
use crate::slots::SHADOW;

/// Text with fewer cells than this can be anything, such as a caption or the name of a menu.
const PARAGRAPH: usize = 60;
/// An article has at least this much in its paragraphs.
const LEAST: usize = 500;
/// This is enough if the page has a heading that says the same as its title.
const LEAST_WITH_HEADING: usize = 150;
/// What a site says about one of its other pages is shorter than this, and what there is next to buttons.
const LONGEST_TEASER: usize = 200;
/// Fewer of these are not a list.
const LEAST_TEASERS: usize = 3;
/// Shorter text can be the same as a part of the title by accident.
const SHORTEST_NAME: usize = 12;

/// Where an element is in the reading view.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// Around the article.
    Way,
    Part,
    Out,
}

impl Place {
    /// What the styles in `page.rs` call it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Way => "way",
            Self::Part => "part",
            Self::Out => "out",
        }
    }
}

/// What there is to read in an element. All sizes are cells.
#[derive(Clone, Copy, Default, Debug)]
struct Tally {
    text: usize,
    /// How much of the text the user can pick, such as links and buttons.
    picks: usize,
    /// How much there is in paragraphs, without what the user can pick there.
    prose: usize,
    links: usize,
    controls: usize,
    /// How many headings lead to other pages of the site.
    teasers: usize,
    has_picture: bool,
    /// Whether it says who has written something, or when.
    has_byline: bool,
    /// Whether something that the page calls a paragraph has enough text for one, however many links it has.
    has_paragraph: bool,
    /// Whether a heading leads to another site, as for something that the page is about.
    has_goal: bool,
    /// Whether there is anything in it that starts a line of its own.
    has_blocks: bool,
    /// Its place among all elements, and the one after everything in it.
    start: usize,
    end: usize,
}

impl Tally {
    fn add(&mut self, other: &Self) {
        self.text += other.text;
        self.picks += other.picks;
        self.prose += other.prose;
        self.links += other.links;
        self.controls += other.controls;
        self.teasers += other.teasers;
        self.has_picture |= other.has_picture;
        self.has_byline |= other.has_byline;
        self.has_paragraph |= other.has_paragraph;
        self.has_goal |= other.has_goal;
        self.has_blocks |= other.has_blocks;
    }

    /// Adds text that has ended here. It is a paragraph if there is enough of it.
    fn end_line(&mut self, line: &mut Self) {
        let own = line.text - line.picks;
        if !line.has_blocks && own >= PARAGRAPH && line.picks <= own {
            line.prose = own;
        }
        self.add(line);
        *line = Self::default();
    }

    fn has(&self, other: &Self) -> bool {
        self.start <= other.start && other.end <= self.end
    }
}

/// Where the boxes of elements are on the page.
pub type Boxes = FxHashMap<NodeId, Rect>;

/// The article of a page.
pub struct Found {
    /// The element that has most of it.
    pub article: NodeId,
    /// What to show and to hide. Everything else is in one of these.
    pub places: Vec<(NodeId, Place)>,
    /// The first part of the article and everything that starts together with it.
    pub starts: Vec<NodeId>,
    /// What only makes room above that.
    pub room: Vec<NodeId>,
}

/// Finds the article. Gives nothing if the page has none. It has to be laid out before.
pub fn find(doc: &BaseDocument) -> Option<Found> {
    let mut finder = Finder::new(doc, true)?;
    let article = finder.article().or_else(|| {
        // Some pages use these names for the article itself, or consist only of such things.
        finder.takes_extras = true;
        finder.article()
    })?;
    let title = finder.title(article);
    let mut choice = Choice::default();
    choice.places.push((finder.root.id, Place::Way));
    if article.id == finder.body.id {
        choice.places.push((article.id, Place::Part));
        finder.clean(article, &mut choice);
    } else {
        choice.places.push((finder.body.id, Place::Way));
        finder.arrange(finder.body, article, title, &mut choice);
    }
    let (mut places, mut headings) = (choice.places, choice.headings);
    headings.close(0);
    places.extend(headings.empty.into_iter().map(|id| (id, Place::Out)));
    let first = places.iter().find(|(_, place)| *place == Place::Part);
    let (starts, room) = first.map_or_else(Default::default, |(id, _)| finder.starts(*id));
    Some(Found {
        article: article.id,
        places,
        starts,
        room,
    })
}

/// Where everything is, and the elements with paragraphs in them.
pub fn texts(doc: &BaseDocument) -> (Boxes, FxHashSet<NodeId>) {
    let Some(finder) = Finder::new(doc, false) else {
        return Default::default();
    };
    let texts = finder.tallies.iter().filter(|(_, tally)| tally.prose > 0);
    let texts = texts.map(|(id, _)| *id).collect();
    (finder.boxes, texts)
}

/// What an element is in.
#[derive(Clone, Copy, Default)]
struct Around {
    is_pick: bool,
    is_heading: bool,
    /// Whether the box is outside the page.
    is_out: bool,
}

struct Finder<'a> {
    doc: &'a BaseDocument,
    root: &'a Node,
    body: &'a Node,
    /// What is in the elements that can be seen.
    tallies: FxHashMap<NodeId, Tally>,
    headings: Vec<&'a Node>,
    /// The headings and other elements that say what the page is called.
    titled: FxHashSet<NodeId>,
    /// Whether one of the headings does.
    has_titled_heading: bool,
    /// Those that are not headings, or only small ones.
    named: Vec<&'a Node>,
    /// What the page is called, in all ways that its title can be read. See [`titles`].
    titles: HashSet<String>,
    /// How many cells the title has.
    longest_name: usize,
    boxes: Boxes,
    /// How wide the page is.
    window: f64,
    next: usize,
    /// Whether it looks for the article, or only for paragraphs.
    counts_all: bool,
    /// Whether extras and what others have said count when it looks for the article.
    takes_extras: bool,
}

impl<'a> Finder<'a> {
    fn new(doc: &'a BaseDocument, counts_all: bool) -> Option<Self> {
        let root = doc.try_root_element()?;
        let mut children = root.children.iter().filter_map(|id| doc.get_node(*id));
        let body = children.find(|node| tag(node) == "body")?;
        let title = doc.find_title_node().filter(|_| counts_all);
        let title = title.map(plain_text).unwrap_or_default();
        let mut boxes = Boxes::default();
        look(doc, &mut |node, sight| {
            if let Sight::Box { place, .. } = sight {
                boxes.insert(node.id, place);
            }
        });
        let mut this = Self {
            doc,
            root,
            body,
            tallies: FxHashMap::default(),
            headings: Vec::new(),
            titled: FxHashSet::default(),
            has_titled_heading: false,
            named: Vec::new(),
            titles: titles(&title),
            longest_name: width(&title),
            boxes,
            window: doc.viewport().window_size.0.into(),
            next: 0,
            counts_all,
            takes_extras: false,
        };
        this.count(body, Around::default());
        let mut headings = this.headings.iter();
        this.has_titled_heading = headings.any(|node| this.says_title(node));
        Some(this)
    }

    /// Whether a box is completely above the page or beside it. What is in it can still stick out of it.
    fn is_outside(&self, node: &Node) -> Option<bool> {
        let place = self.boxes.get(&node.id)?;
        Some(place.x1 <= 0.0 || place.x0 >= self.window || place.y1 <= 0.0)
    }

    fn tally(&self, node: &Node) -> Tally {
        self.tallies.get(&node.id).copied().unwrap_or_default()
    }

    /// The elements in this one that can be seen.
    fn inside(&self, node: &'a Node) -> impl Iterator<Item = &'a Node> {
        let children = self.doc.shown_children(node).iter();
        let children = children.filter_map(|id| self.doc.get_node(*id));
        children.filter(|child| self.tallies.contains_key(&child.id))
    }

    /// Counts what is in an element that can be seen.
    fn count(&mut self, node: &'a Node, around: Around) -> Option<Tally> {
        if !is_shown(node) {
            return None;
        }
        let is_out = self.is_outside(node).unwrap_or(around.is_out);
        let level = level(node);
        // Headings often have a link to themselves.
        let is_own = |link: &str| around.is_heading && link.starts_with('#');
        let is_link = tag(node) == "a" && attr(node, "href").is_some_and(|link| !is_own(link));
        let is_control = Control::of(node).is_some()
            || tag(node) == "label"
            || attr(node, "role") == Some("button");
        let is_pick = around.is_pick || is_link || is_control;
        let mut all = Tally {
            links: is_link.into(),
            controls: is_control.into(),
            has_picture: !is_out && (is_picture(node) || is_frame(node)),
            has_byline: self.counts_all
                && (tag(node) == "time" || names::find(node, Word::Byline).is_some()),
            has_blocks: !is_inline(node),
            start: self.next,
            ..Tally::default()
        };
        self.next += 1;
        if level.is_some() && !is_out && self.counts_all {
            self.headings.push(node);
            let goal = self.goal(node);
            let here = self.doc.base_url();
            let is_here = |url: &Url| url.host() == here.host();
            let is_other = |url: &Url| (url.path(), url.query()) != (here.path(), here.query());
            // Another page of this site, or another site.
            all.teasers = goal
                .as_ref()
                .is_some_and(|url| is_here(url) && is_other(url))
                .into();
            all.has_goal = goal.is_some_and(|url| url.has_host() && !is_here(&url));
        }
        let around = Around {
            is_pick,
            is_out,
            is_heading: around.is_heading || level.is_some(),
        };
        let mut line = Tally::default();
        // What there is to choose from is not part of the text.
        let children = self
            .doc
            .shown_children(node)
            .iter()
            .filter(|_| tag(node) != "select");
        for child in children.filter_map(|id| self.doc.get_node(*id)) {
            if let Some(text) = child.text_data() {
                if is_out {
                    continue;
                }
                let size = width(text.content.trim());
                line.text += size;
                line.picks += if is_pick { size } else { 0 };
                continue;
            }
            let Some(inside) = self.count(child, around) else {
                continue;
            };
            if inside.has_blocks {
                all.end_line(&mut line);
                all.add(&inside);
            } else {
                line.add(&inside);
            }
        }
        if all.has_blocks {
            all.end_line(&mut line);
        } else {
            all.add(&line);
        }
        all.has_paragraph |= tag(node) == "p" && all.text - all.picks >= PARAGRAPH;
        if is_out && all.text == 0 && !all.has_picture {
            return None;
        }
        all.end = self.next;
        self.tallies.insert(node.id, all);
        let can_be_name = (SHORTEST_NAME..=self.longest_name).contains(&all.text);
        if (can_be_name || level.is_some())
            && !self.titles.is_empty()
            && self.titles.contains(&letters(&plain_text(node)))
        {
            self.titled.insert(node.id);
            self.named.extend(can_be_name.then_some(node));
        }
        Some(all)
    }

    /// The element that has most of the paragraphs.
    fn article(&self) -> Option<&'a Node> {
        let mut prose = FxHashMap::default();
        if self.takes_extras {
            let total = self.prose(self.body, &|node| self.is_apart(node), &mut prose);
            return (total >= LEAST).then(|| self.densest(&prose));
        }
        // What others have said about an article is often longer.
        let others =
            |node: &Node| self.is_apart(node) || self.is_reply(node) || self.has_teasers(node);
        let total = self.prose(self.body, &others, &mut prose);
        let is_extra = |node: &Node| others(node) || self.is_extra(node, total);
        prose.clear();
        let total = self.prose(self.body, &is_extra, &mut prose);
        let is_title = |node: &&'a Node| self.is_heading(node) && self.says_title(node);
        let has_heading = || self.headings.iter().any(is_title);
        let is_enough = total >= LEAST || (total >= LEAST_WITH_HEADING && has_heading());
        is_enough.then(|| self.densest(&prose))
    }

    /// Goes to the smallest element that still has most of the paragraphs.
    fn densest(&self, prose: &FxHashMap<NodeId, usize>) -> &'a Node {
        let prose = |node: &Node| prose.get(&node.id).copied().unwrap_or(0);
        let mut found = self.body;
        while let Some(most) = self.inside(found).max_by_key(|node| prose(node)) {
            let is_text = is_text(most) || !self.tally(most).has_blocks;
            if is_text || prose(most) * 4 < prose(found) * 3 {
                break;
            }
            found = most;
        }
        // These only make sense in their table.
        while matches!(tag(found), "tr" | "tbody" | "thead" | "tfoot")
            && let Some(around) = self
                .doc
                .shown_parent(found)
                .and_then(|id| self.doc.get_node(id))
        {
            found = around;
        }
        found
    }

    /// Adds up the paragraphs in an element that are not in extras.
    fn prose(
        &self,
        node: &'a Node,
        is_extra: &impl Fn(&Node) -> bool,
        all: &mut FxHashMap<NodeId, usize>,
    ) -> usize {
        let mut prose = self.tally(node).prose;
        if prose == 0 || is_extra(node) {
            return 0;
        }
        for child in self.inside(node) {
            // Lines are only paragraphs for the element that they end in.
            let whole = self.tally(child);
            if whole.has_blocks {
                prose -= whole.prose - self.prose(child, is_extra, all);
            }
        }
        all.insert(node.id, prose);
        prose
    }

    /// The heading of the article, if that is before it and not in it.
    fn title(&self, article: &Node) -> Option<&'a Node> {
        let place = self.tally(article);
        let headings = self.headings.iter().filter(|node| self.is_heading(node));
        let headings: Vec<_> = headings.collect();
        let headings = || headings.iter().copied();
        let inside = || headings().filter(|node| place.has(&self.tally(node)));
        let is_before = |node: &&&Node| self.tally(node).start < place.start;
        let before = || headings().filter(is_before);
        let is_largest = |node: &&Node| level(node) == Some(1);
        if inside().any(|node| self.says_title(node)) {
            return None;
        }
        // Sites also put their own name there, which is shorter.
        let named = before().filter(|node| self.says_title(node));
        if let Some(found) = named.max_by_key(|node| self.tally(node).text) {
            return Some(found);
        }
        if inside().any(is_largest) {
            return None;
        }
        // Smaller ones can belong to anything else, unless they are close.
        let mut around = shown_around(self.doc, article.id);
        let near = around.find(|node| tag(node) == "article");
        let is_near =
            |node: &&&Node| near.is_some_and(|near| self.tally(near).has(&self.tally(node)));
        let found = before().rfind(|node| is_largest(node));
        let found = found.or_else(|| before().rfind(is_near));
        found.or_else(|| self.named().find(is_before)).copied()
    }

    /// The elements that say what the page is called although it has no heading for that.
    fn named(&self) -> impl Iterator<Item = &&'a Node> {
        let named = self.named.iter().filter(|_| !self.has_titled_heading);
        named.filter(|node| self.is_heading(node))
    }

    /// Whether a heading is for a part of the page, and not for a menu or the site as a whole.
    fn is_heading(&self, node: &Node) -> bool {
        let mut around = shown_around(self.doc, node.id);
        !self.leads_home(node) && !around.any(|node| self.is_apart(node))
    }

    fn says_title(&self, node: &Node) -> bool {
        self.titled.contains(&node.id)
    }

    /// Where a heading leads if it is a link.
    fn goal(&self, heading: &Node) -> Option<Url> {
        let inside = crate::dom::inside(self.doc, heading.id);
        let around = shown_around(self.doc, heading.id);
        let mut links = inside.chain(around).filter(|node| tag(node) == "a");
        let link = links.find_map(|node| attr(node, "href"))?;
        self.doc.base_url().join(link).ok()
    }

    /// Whether a heading is a link to the start of a site.
    fn leads_home(&self, heading: &Node) -> bool {
        self.goal(heading)
            .is_some_and(|url| url.path() == "/" && url.query().is_none())
    }

    /// Whether something lists other pages of the site, each with a picture and maybe a few words.
    fn has_teasers(&self, node: &Node) -> bool {
        if self.tally(node).teasers < LEAST_TEASERS {
            return false;
        }
        let is_teaser = |tally: &Tally| {
            let is_short = tally.prose < LONGEST_TEASER * tally.teasers;
            tally.teasers > 0 && tally.has_picture && is_short
        };
        let items = self.inside(node).map(|node| self.tally(node));
        let items: Vec<_> = items.filter(|tally| tally.has_blocks).collect();
        let teasers = items.iter().filter(|tally| is_teaser(tally)).count();
        teasers >= LEAST_TEASERS && teasers * 4 >= items.len() * 3
    }

    /// Sorts what is around the article into what belongs to it and what does not.
    fn arrange(
        &self,
        around: &'a Node,
        article: &'a Node,
        title: Option<&'a Node>,
        choice: &mut Choice,
    ) {
        let main = self.tally(article);
        let head = title.map(|title| self.tally(title));
        let children = self.doc.shown_children(around).iter();
        let children = children.filter_map(|id| self.doc.get_node(*id));
        for node in children.filter(|node| node.is_element()) {
            let Some(tally) = self.tallies.get(&node.id) else {
                // It may show something later.
                choice.places.push((node.id, Place::Out));
                continue;
            };
            let is_title = title.is_some_and(|title| title.id == node.id);
            let is_between =
                head.is_some_and(|head| head.end <= tally.start && tally.end <= main.start);
            let is_wanted = (is_between && self.is_wanted(node)) || self.is_next(node, article);
            if node.id == article.id || is_title || is_wanted {
                choice.places.push((node.id, Place::Part));
                self.clean(node, choice);
            } else if tally.has(&main) || head.is_some_and(|head| tally.has(&head)) {
                choice.places.push((node.id, Place::Way));
                self.arrange(node, article, title, choice);
            } else {
                choice.places.push((node.id, Place::Out));
            }
        }
    }

    /// Whether something after the article is one more part of it.
    fn is_next(&self, node: &Node, article: &Node) -> bool {
        let is_after = self.tally(node).start >= self.tally(article).end;
        let is_same = tag(node) == tag(article) && attr(node, "class") == attr(article, "class");
        let is_beside = self.doc.shown_parent(node) == self.doc.shown_parent(article);
        is_after && is_beside && is_same && self.tally(node).prose > 0 && self.is_wanted(node)
    }

    /// Hides the extras in a part of the article.
    fn clean(&self, around: &'a Node, choice: &mut Choice) {
        for node in self
            .doc
            .shown_children(around)
            .iter()
            .filter_map(|id| self.doc.get_node(*id))
        {
            let Some(tally) = self.tallies.get(&node.id) else {
                let text = node.text_data();
                if text.is_some_and(|text| !text.content.trim().is_empty()) {
                    choice.headings.open.clear();
                }
                // It would come into view in the column.
                if self.is_outside(node) == Some(true) {
                    choice.places.push((node.id, Place::Out));
                }
                continue;
            };
            if !self.is_wanted(node) {
                choice.places.push((node.id, Place::Out));
                choice.headings.lose();
                continue;
            }
            if let Some(level) = level(node).filter(|_| !self.says_title(node)) {
                choice.headings.open(node.id, level);
                let headings = std::mem::take(&mut choice.headings);
                self.clean(node, choice);
                choice.headings = headings;
                continue;
            }
            let has_more = !is_whole(node) && !is_picture(node) && !is_frame(node);
            if has_more {
                self.clean(node, choice);
            } else if tally.text > 0 || tally.has_picture {
                choice.headings.open.clear();
            }
        }
    }

    /// Finds an element and everything that starts together with it, and what only makes room above that.
    fn starts(&self, id: NodeId) -> (Vec<NodeId>, Vec<NodeId>) {
        let (mut starts, mut room) = (Vec::new(), Vec::new());
        let mut next = self.doc.get_node(id);
        while let Some(node) = next.take() {
            starts.push(node.id);
            for child in self
                .doc
                .shown_children(node)
                .iter()
                .filter_map(|id| self.doc.get_node(*id))
            {
                let text = child.text_data();
                if text.is_some_and(|text| !text.content.trim().is_empty()) {
                    break;
                }
                let tally = self.tally(child);
                if tally.text > 0 || tally.has_picture {
                    next = tally.has_blocks.then_some(child);
                    break;
                }
                if tally.has_blocks {
                    room.push(child.id);
                }
            }
        }
        (starts, room)
    }

    /// Whether something in the article or before it belongs there.
    fn is_wanted(&self, node: &Node) -> bool {
        // Whatever has most of the text cannot be an extra.
        let total = self.tally(self.body).prose;
        !self.is_apart(node)
            && !self.is_reply(node)
            && !self.is_extra(node, total)
            && !self.is_menu(node)
            && (self.takes_extras || !self.has_teasers(node))
    }

    /// Whether something consists of links or buttons.
    fn is_menu(&self, node: &Node) -> bool {
        let tally = self.tally(node);
        let has_text = tally.prose > 0 || tally.has_paragraph;
        let is_text = has_text || is_whole(node) || level(node).is_some();
        let is_offer = tally.has_goal;
        if !tally.has_blocks || is_text || is_offer || attr(node, "role") == Some("note") {
            return false;
        }
        let is_picked = tally.picks * 2 > tally.text;
        let has_buttons =
            tally.controls > 0 && (is_picked || tally.text == 0) && !tally.has_picture;
        let has_links = tally.links > 1 && is_picked;
        let has_title = || self.named().any(|name| tally.has(&self.tally(name)));
        (has_buttons || has_links) && !tally.has_byline && !self.has_list(node) && !has_title()
    }

    /// Whether there is a list in an element with a mark for each of its items, which menus do not have.
    fn has_list(&self, node: &Node) -> bool {
        crate::dom::inside(self.doc, node.id).any(|node| {
            let data = node
                .element_data()
                .and_then(|it| it.list_item_data.as_ref());
            tag(node) == "li" && data.is_some() && self.tallies.contains_key(&node.id)
        })
    }

    /// Whether the page itself says that something is not part of its text.
    fn is_apart(&self, node: &Node) -> bool {
        let role = attr(node, "role").unwrap_or_default();
        let has_text = self.tally(node).prose * 5 >= self.tally(self.body).prose * 2;
        let stays = node.primary_styles().is_some_and(|style| {
            let position = style.get_box().position;
            position == Position::Fixed
                || (position == Position::Sticky && self.tally(node).prose == 0 && !is_text(node))
        });
        // Slots only stand for what is in them.
        let mut around = shown_around(self.doc, node.id);
        let around = around.find(|node| !matches!(tag(node), "slot" | SHADOW));
        let is_source = around.is_some_and(|it| matches!(tag(it), "blockquote" | "figure"));
        match tag(node) {
            "nav" | "dialog" => true,
            "aside" => role != "note" && names::find(node, Word::Note).is_none(),
            "footer" => !is_source,
            _ if has_text => false,
            "form" => true,
            _ => {
                stays
                    || matches!(
                        role,
                        "navigation"
                            | "complementary"
                            | "contentinfo"
                            | "banner"
                            | "search"
                            | "dialog"
                            | "alertdialog"
                            | "menu"
                            | "menubar"
                            | "toolbar"
                            | "tablist"
                    )
            }
        }
    }

    fn is_reply(&self, node: &Node) -> bool {
        let place = self.tally(node);
        let is_heading = |heading: &&Node| level(heading) == Some(1) || self.says_title(heading);
        self.is_named(node, Word::Reply)
            && !is_page(node)
            && !self
                .headings
                .iter()
                .any(|it| place.has(&self.tally(it)) && is_heading(it))
    }

    /// Whether the names of an element say that it is an extra. Pages also use these words for what is around
    /// such things.
    fn is_extra(&self, node: &Node, total: usize) -> bool {
        let prose = self.tally(node).prose;
        let most = match names::find(node, Word::Tool) {
            Some(Source::Class) => LONGEST_TEASER,
            _ => 1,
        };
        let is_tool = || prose < most && self.is_named(node, Word::Tool);
        (self.is_named(node, Word::Extra) || is_tool()) && !is_page(node) && prose * 5 < total * 2
    }

    /// Whether the names of an element have a word, and mean it.
    fn is_named(&self, node: &Node, word: Word) -> bool {
        match names::find(node, word) {
            Some(Source::Class) => attr(node, "role") != Some("note"),
            Some(Source::Id) => level(node).is_none() && !self.is_section(node),
            None => false,
        }
    }

    /// Whether an element is one of several beside each other that have text and look the same.
    fn is_section(&self, node: &Node) -> bool {
        const LEAST_SECTIONS: usize = 3;
        let around = self
            .doc
            .shown_parent(node)
            .and_then(|id| self.doc.get_node(id));
        let beside = around
            .iter()
            .flat_map(|around| self.doc.shown_children(around));
        let beside = beside.filter_map(|id| self.doc.get_node(*id));
        let is_like = |other: &&Node| {
            tag(other) == tag(node)
                && attr(other, "class") == attr(node, "class")
                && self.tally(other).prose > 0
        };
        beside.filter(is_like).count() >= LEAST_SECTIONS
    }
}

/// What is shown and hidden so far.
#[derive(Default)]
struct Choice {
    places: Vec<(NodeId, Place)>,
    headings: Headings,
}

/// Finds the headings under which nothing is left. The boxes that pages put around a heading do not matter for
/// that.
#[derive(Default)]
struct Headings {
    /// Those that have nothing under them so far, each in the part of the one before it. The last value tells
    /// whether something has been hidden there.
    open: Vec<(NodeId, u8, bool)>,
    empty: Vec<NodeId>,
}

impl Headings {
    fn open(&mut self, id: NodeId, level: u8) {
        self.close(level);
        self.open.push((id, level, false));
    }

    fn lose(&mut self) {
        if let Some((_, _, has_lost)) = self.open.last_mut() {
            *has_lost = true;
        }
    }

    /// Ends the parts whose headings are not larger than this level.
    fn close(&mut self, level: u8) {
        while let Some((id, _, has_lost)) = self.open.pop_if(|(_, own, _)| *own >= level) {
            if has_lost {
                self.empty.push(id);
                self.lose();
            } else {
                // The larger ones have this one.
                self.open.clear();
            }
        }
    }
}

/// Whether an element only makes sense with everything that is in it.
fn is_whole(node: &Node) -> bool {
    matches!(tag(node), "p" | "pre" | "figure" | "table" | "math" | "svg")
}

/// Whether an element is only a part of an article, however much there is in it.
fn is_text(node: &Node) -> bool {
    is_whole(node) && tag(node) != "table"
        || matches!(
            tag(node),
            "blockquote" | "ul" | "ol" | "li" | "dl" | "dt" | "dd" | "th" | "thead"
        )
        || level(node).is_some()
}

fn is_page(node: &Node) -> bool {
    matches!(tag(node), "html" | "body" | "main")
}

/// How large a heading is, from one for the largest.
fn level(node: &Node) -> Option<u8> {
    let level = tag(node).strip_prefix('h')?.parse().ok()?;
    (1..=6).contains(&level).then_some(level)
}

/// Only the letters and digits of a text, all of them small.
fn letters(text: &str) -> String {
    let letters = text.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// The ways to read the title of a page, which often has the name of the site in it as well.
fn titles(title: &str) -> HashSet<String> {
    const MARKS: [&str; 9] = [
        " - ", " – ", " — ", " | ", " · ", " » ", " « ", " :: ", ": ",
    ];
    let mut ends = vec![(0, 0)];
    for mark in MARKS {
        ends.extend(
            title
                .match_indices(mark)
                .map(|(at, _)| (at, at + mark.len())),
        );
    }
    ends.sort_unstable();
    ends.push((title.len(), title.len()));
    let mut titles = HashSet::new();
    for (index, (_, start)) in ends.iter().enumerate() {
        titles.extend(
            ends[index + 1..]
                .iter()
                .filter_map(|(end, _)| title.get(*start..*end))
                .map(letters),
        );
    }
    titles.remove("");
    titles
}

fn is_shown(node: &Node) -> bool {
    node.primary_styles().is_some_and(|style| {
        let display = style.clone_display();
        !display.is_none()
            && style.get_effects().opacity != 0.0
            && style.get_inherited_box().visibility == Visibility::Visible
    })
}

fn is_inline(node: &Node) -> bool {
    node.primary_styles().is_some_and(|style| {
        let display = style.clone_display();
        display.outside() == DisplayOutside::Inline || display.inside() == DisplayInside::Contents
    }) && tag(node) != "br"
}
