//! Finds the links of a PDF and where they lead.

use std::collections::HashMap;

use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Number, Object, ObjectIdentifier, String as Text,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Point, Rect};

/// More than this on one page are from a mistake.
const MOST_ON_PAGE: usize = 5000;
/// How deep the list of named places can be.
const DEEPEST: usize = 32;

#[derive(Clone, PartialEq, Debug)]
pub struct Link {
    /// Where it is on its page, from the upper left corner.
    pub place: Rect,
    pub goal: Goal,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Goal {
    /// An address as the file has it.
    Address(String),
    Spot(Spot),
}

/// A place in the same file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    /// The number of the page, starting with zero.
    pub page: usize,
    /// How far down it is on that page.
    pub down: Option<f64>,
}

/// Knows all pages and places of a file by their names.
pub struct Guide<'a> {
    pdf: &'a Pdf,
    pages: HashMap<ObjectIdentifier, usize>,
    /// The places that somebody has asked for.
    known: HashMap<Vec<u8>, Option<Spot>>,
}

impl<'a> Guide<'a> {
    pub fn new(pdf: &'a Pdf) -> Self {
        let pages = pdf.pages().iter().enumerate();
        let pages = pages.filter_map(|(index, page)| Some((page.raw().obj_id()?, index)));
        Self {
            pdf,
            pages: pages.collect(),
            known: HashMap::new(),
        }
    }

    /// The links on a page.
    pub fn links(&mut self, page: &Page<'a>) -> Vec<Link> {
        let Some(notes) = page.raw().get::<Array<'_>>("Annots") else {
            return Vec::new();
        };
        let notes = notes.iter::<Dict<'_>>().take(MOST_ON_PAGE);
        notes.filter_map(|note| self.link(page, &note)).collect()
    }

    fn link(&mut self, page: &Page<'a>, note: &Dict<'a>) -> Option<Link> {
        let kind = note.get::<Name<'_>>("Subtype")?;
        // Some buttons of forms lead somewhere as well.
        if !matches!(kind.as_str(), "Link" | "Widget") {
            return None;
        }
        let sides: Vec<f64> = note.get::<Array<'_>>("Rect")?.iter::<f64>().collect();
        let [x0, y0, x1, y1] = sides[..] else {
            return None;
        };
        let place = Rect::from_points((x0, y0), (x1, y1));
        let place = (page.initial_transform(true).to_kurbo()).transform_rect_bbox(place);
        let goal = self.goal_of(note)?;
        Some(Link { place, goal })
    }

    /// Where a link or a chapter leads.
    pub fn goal_of(&mut self, from: &Dict<'a>) -> Option<Goal> {
        let Some(action) = from.get::<Dict<'_>>("A") else {
            return self.goal(from.get::<Object<'_>>("Dest")?);
        };
        match action.get::<Name<'_>>("S")?.as_str() {
            "URI" => {
                let address = read_address(action.get::<Text<'_>>("URI")?.as_bytes());
                Some(Goal::Address(address))
            }
            "GoTo" => self.goal(action.get::<Object<'_>>("D")?),
            _ => None,
        }
    }

    fn goal(&mut self, goal: Object<'a>) -> Option<Goal> {
        let spot = match goal {
            Object::Array(places) => self.spot(&places),
            Object::String(name) => self.named(name.as_bytes()),
            Object::Name(name) => self.named(name.as_str().as_bytes()),
            _ => None,
        };
        spot.map(Goal::Spot)
    }

    /// Reads a place as links have it: a page, and how much of it to show.
    fn spot(&self, places: &Array<'a>) -> Option<Spot> {
        let page = match places.raw_iter().next()? {
            MaybeRef::Ref(page) => *self.pages.get(&page.into())?,
            // Links to other files say it like this, and some programs do so for all.
            MaybeRef::NotRef(Object::Number(number)) => usize::try_from(number.as_i64()).ok()?,
            MaybeRef::NotRef(_) => return None,
        };
        let on_page = self.pdf.pages().get(page)?;
        let mut rest = places.iter::<Object<'_>>().skip(1);
        let kind = match rest.next() {
            Some(Object::Name(kind)) => kind.as_str().to_owned(),
            _ => String::new(),
        };
        let number = |object: Option<Object<'_>>| match object {
            Some(Object::Number(number)) => Some(Number::as_f64(&number)),
            _ => None,
        };
        let height = match kind.as_str() {
            "XYZ" => number(rest.nth(1)),
            "FitH" | "FitBH" => number(rest.next()),
            "FitR" => number(rest.nth(3)),
            _ => None,
        };
        let transform = on_page.initial_transform(true).to_kurbo();
        // On a page that is turned, this would be somewhere else.
        let is_straight = transform.as_coeffs()[1] == 0.0;
        let down = height.filter(|_| is_straight);
        let down = down.map(|height| (transform * Point::new(0.0, height)).y);
        Some(Spot {
            page,
            down: down.filter(|down| *down > 0.0),
        })
    }

    /// The place with a name.
    pub fn named(&mut self, name: &[u8]) -> Option<Spot> {
        if let Some(known) = self.known.get(name) {
            return *known;
        }
        let spot = self.look_up(name);
        self.known.insert(name.to_owned(), spot);
        spot
    }

    fn look_up(&self, name: &[u8]) -> Option<Spot> {
        let xref = self.pdf.xref();
        let root: Dict<'a> = xref.get(xref.root_id())?;
        let old = root.get::<Dict<'_>>("Dests");
        let found = old.and_then(|old| old.get::<Object<'_>>(name));
        let found = found.or_else(|| {
            let names = root.get::<Dict<'_>>("Names")?.get::<Dict<'_>>("Dests")?;
            look_in(&names, name, 0)
        })?;
        match found {
            Object::Array(places) => self.spot(&places),
            Object::Dict(around) => self.spot(&around.get::<Array<'_>>("D")?),
            _ => None,
        }
    }
}

/// Looks for a name in a sorted tree of them.
fn look_in<'a>(node: &Dict<'a>, name: &[u8], depth: usize) -> Option<Object<'a>> {
    if depth > DEEPEST {
        return None;
    }
    if let Some(limits) = node.get::<Array<'_>>("Limits") {
        let ends: Vec<_> = limits.iter::<Text<'_>>().collect();
        if let [first, last] = &ends[..]
            && !(first.as_bytes()..=last.as_bytes()).contains(&name)
        {
            return None;
        }
    }
    if let Some(names) = node.get::<Array<'_>>("Names") {
        let mut all = names.iter::<Object<'_>>();
        while let (Some(key), Some(value)) = (all.next(), all.next()) {
            if matches!(key, Object::String(key) if key.as_bytes() == name) {
                return Some(value);
            }
        }
    }
    let children = node.get::<Array<'_>>("Kids")?;
    let mut children = children.iter::<Dict<'_>>();
    children.find_map(|child| look_in(&child, name, depth + 1))
}

fn read_address(bytes: &[u8]) -> String {
    super::read_text(bytes).trim().to_owned()
}
