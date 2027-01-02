//! Reads the table of contents that many PDFs have beside their pages.

use std::collections::HashSet;

use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Dict, String as Text};

use super::links::{Goal, Guide, Spot};
use crate::paper::Chapter;

/// Nobody can find anything in a longer one.
const MOST: usize = 5000;
/// How deep chapters can be in each other.
const DEEPEST: usize = 12;

/// A chapter, and where it starts if the file says that in a way that Ocelot knows.
struct Found {
    title: String,
    depth: u8,
    spot: Option<Spot>,
}

/// The chapters of a file in their order. None if it does not say anything about that.
pub fn read<'a>(pdf: &'a Pdf, guide: &mut Guide<'a>) -> Vec<Chapter> {
    let xref = pdf.xref();
    let root = xref.get::<Dict<'a>>(xref.root_id());
    let Some(outline) = root.and_then(|root| root.get::<Dict<'_>>("Outlines")) else {
        return Vec::new();
    };
    let mut reader = Reader {
        guide,
        seen: HashSet::new(),
        found: Vec::new(),
    };
    reader.children(&outline, 0);
    let mut found = reader.found;
    // Some parts of a book only have a name. They start where their first chapter does.
    let mut next = None;
    for chapter in found.iter_mut().rev() {
        next = chapter.spot.or(next);
        chapter.spot = next;
    }
    found
        .into_iter()
        .filter_map(|chapter| {
            let spot = chapter.spot?;
            let height = f64::from(pdf.pages().get(spot.page)?.render_dimensions().1);
            Some(Chapter {
                title: chapter.title,
                depth: chapter.depth,
                page: spot.page as u32,
                down: (spot.down.unwrap_or(0.0) / height.max(1.0)).clamp(0.0, 1.0) as f32,
            })
        })
        .collect()
}

struct Reader<'a, 'g> {
    guide: &'g mut Guide<'a>,
    /// Where each chapter is in the file. Broken files lead back to one that was there already.
    seen: HashSet<usize>,
    found: Vec<Found>,
}

impl<'a> Reader<'a, '_> {
    fn children(&mut self, parent: &Dict<'a>, depth: usize) {
        let mut next = parent.get::<Dict<'_>>("First");
        while let Some(chapter) = next {
            let place = chapter.data().as_ptr() as usize;
            if depth > DEEPEST || self.found.len() >= MOST || !self.seen.insert(place) {
                return;
            }
            let title = chapter.get::<Text<'_>>("Title");
            let title = title.map(|title| super::read_text(title.as_bytes()));
            let title = tidy(&title.unwrap_or_default());
            let spot = match self.guide.goal_of(&chapter) {
                Some(Goal::Spot(spot)) => Some(spot),
                _ => None,
            };
            let depth_here = match title.is_empty() {
                // Its chapters may still be good for something.
                true => depth,
                false => {
                    self.found.push(Found {
                        title,
                        depth: depth as u8,
                        spot,
                    });
                    depth + 1
                }
            };
            self.children(&chapter, depth_here);
            next = chapter.get::<Dict<'_>>("Next");
        }
    }
}

/// A title in one line, without letters that only say how to write something.
pub fn tidy(title: &str) -> String {
    let title: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}
