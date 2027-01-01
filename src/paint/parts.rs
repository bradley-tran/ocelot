//! Draws only the rows of a page that the user can see, which is enough to answer a click.
//!
//! The drawing is as long as that of the whole page, and has the same areas in it, but most of its rows are empty. Who
//! has an older drawing of the page [puts the others in there](Painting::put_in). Whatever is out of sight stays as
//! it was until the whole page is drawn again.

use std::hash::Hash;

use super::*;
use crate::grid::Same;

/// How far beyond its place something can be drawn, in pixels: shadows, lines around boxes, labels that make way for
/// others.
const AROUND: f64 = 6.0 * CELL_H;

/// What a drawing has to have in common with another one, so that rows of it fit in there.
#[derive(PartialEq)]
pub struct Form {
    cols: usize,
    rows: usize,
    page_rows: Option<usize>,
    panes: Vec<Pane>,
    openings: Vec<NodeId>,
}

impl Form {
    pub fn of(painting: &Painting) -> Self {
        let panes = painting.panes.iter().map(|pane| Pane {
            scroll: 0,
            is_moved: false,
            is_main: false,
            name: String::new(),
            ..pane.clone()
        });
        Self {
            cols: painting.grid.cols,
            rows: painting.whole().height(),
            page_rows: painting.page_rows,
            panes: panes.collect(),
            openings: painting.openings.iter().map(|it| it.node).collect(),
        }
    }

    /// Whether the page itself has as many rows as this.
    pub fn has_rows(&self, rows: usize) -> bool {
        self.page_rows.unwrap_or(self.rows) == rows
    }

    /// How many rows there are with those of the areas.
    pub fn rows(&self) -> usize {
        self.rows
    }
}

/// What a painter knows if it only draws some of the rows.
pub(super) struct Part {
    /// How far up and down all goes that is drawn with an element. This counts from where the box starts that
    /// contains it.
    extents: FxHashMap<NodeId, (f32, f32)>,
    /// What has to be drawn wherever it is, because it makes room for something, or has something like that in it.
    kept: FxHashSet<NodeId>,
    /// Where something has to be to be drawn now.
    pub seen: Range<f64>,
    /// The rows of the page that are complete afterwards, and then those of each area.
    pub rows: Vec<Range<usize>>,
    /// The elements that something in them has been left out of.
    pub torn: FxHashSet<NodeId>,
}

impl Part {
    pub fn new(doc: &BaseDocument, unfolded: &Unfolded, rows: Range<usize>) -> Self {
        let mut this = Self {
            extents: FxHashMap::default(),
            kept: FxHashSet::default(),
            seen: around(&rows),
            rows: vec![rows],
            torn: FxHashSet::default(),
        };
        let mut special: FxHashSet<_> = unfolded.panes.iter().copied().collect();
        special.extend(unfolded.pins.keys());
        special.extend(unfolded.lifts.ids());
        if let Some(root) = doc.try_root_element() {
            this.measure(doc, (&unfolded.lifts, &special), root, Point::ZERO);
        }
        this
    }

    /// Finds out how far up and down an element goes with all that is in it, and whether it has to be drawn.
    fn measure(
        &mut self,
        doc: &BaseDocument,
        known: (&Lifts, &FxHashSet<NodeId>),
        node: &Node,
        origin: Point,
    ) -> Option<(f64, f64, bool)> {
        let (lifts, special) = known;
        let element = node.element_data()?;
        let style = node.primary_styles()?;
        if style.clone_display().outside() == DisplayOutside::None {
            return None;
        }
        let place = upright_box(doc, node, origin);
        let (mut top, mut end) = (place.y0, place.y1);
        if let Some(text) = &element.inline_layout_data {
            let layout = node.unrounded_layout();
            let start = f64::from(layout.border.top + layout.padding.top + text.block_offset);
            end = end.max(place.y0 + start + f64::from(text.layout.height()));
        }
        let mut is_kept = special.contains(&node.id) || is_frame(node);
        let inside = origin_inside(node, place);
        for level in [Level::Behind, Level::InFront] {
            each_child(doc, lifts, node, level, |child| {
                let clip = Rect::ZERO;
                let (origin, _) = place_of_child(doc, lifts, child, node, (inside, clip));
                if let Some(found) = self.measure(doc, known, child, origin) {
                    (top, end) = (top.min(found.0), end.max(found.1));
                    is_kept |= found.2;
                }
            });
        }
        if let Some(turned) = turned::turned_rows(node, origin, top..end) {
            (top, end) = (top.min(turned.start), end.max(turned.end));
        }
        if is_kept {
            self.kept.insert(node.id);
        } else {
            let extent = ((top - origin.y) as f32, (end - origin.y) as f32);
            self.extents.insert(node.id, extent);
        }
        Some((top, end, is_kept))
    }

    /// Whether nothing of an element is in the rows that are drawn.
    fn misses(&self, node: NodeId, origin: Point) -> bool {
        let extent = self.extents.get(&node);
        extent.is_some_and(|(top, end)| {
            let (top, end) = (origin.y + f64::from(*top), origin.y + f64::from(*end));
            end < self.seen.start || top > self.seen.end
        })
    }

    /// Notes that there is another area, of which this can be seen. Takes the one that it is in, and its place there.
    pub fn open(&mut self, outer: Option<usize>, place: &Range<usize>, seen: Range<usize>) {
        let outer = &self.rows[outer.map_or(0, |outer| outer + 1)];
        let is_seen = place.start < outer.end && outer.start < place.end;
        let seen = if is_seen {
            seen
        } else {
            seen.start..seen.start
        };
        self.seen = match is_seen {
            true => around(&seen),
            false => f64::MAX..f64::MIN,
        };
        self.rows.push(seen);
    }
}

fn around(rows: &Range<usize>) -> Range<f64> {
    rows.start as f64 * CELL_H - AROUND..rows.end as f64 * CELL_H + AROUND
}

impl Painter<'_> {
    /// Whether an element does not have to be drawn, because nobody can see it. Notes where it is.
    pub(super) fn leaves_out(&mut self, node: &Node, origin: Point, clip: Rect) -> bool {
        // What is turned or drawn a second time is somewhere else.
        let is_moved = self.is_copy || self.turn.is_some() || self.opened.is_some();
        let part = self.part.as_mut().filter(|_| !is_moved);
        if !part.as_ref().is_some_and(|it| it.misses(node.id, origin)) {
            return false;
        }
        if let Some((part, around)) = part.zip(node.parent) {
            part.torn.insert(around);
        }
        let top = upright_box(self.doc, node, origin).y0;
        self.anchor(node, cell_row(top.min(clip.y1).max(clip.y0)));
        true
    }

    /// Notes that links and buttons show something if that has been left out.
    pub(super) fn note_torn(&mut self) {
        let torn = self
            .part
            .as_mut()
            .map(|part| std::mem::take(&mut part.torn));
        for id in torn.into_iter().flatten() {
            let node = self.doc.get_node(id);
            if let Some(actor) = node.and_then(|node| self.actor(node)) {
                self.shown.insert(actor.id);
            }
        }
    }
}

impl Painting {
    /// Puts the rows of another drawing in here that it has. Both must have the same [`Form`].
    pub fn put_in(&mut self, mut new: Self) {
        let rows = new.part.take().unwrap_or_default();
        let stays = |(old, new): (&Pane, &Pane)| old.scroll == new.scroll;
        let has_scrolled = !self.panes.iter().zip(&new.panes).all(stays);
        self.panes = std::mem::take(&mut new.panes);
        self.view = new.view;
        let seen = match rows.first() {
            Some(rows) if !has_scrolled => rows.clone(),
            _ => 0..self.height(),
        };
        self.change_whole(|this| this.take_rows(new, &rows));
        self.arrange_rows(seen);
    }

    /// Makes sure that the rows that this drawing has are the same as in one of the whole page.
    pub fn check_part(&self, whole: &Self) {
        let prints = |own: Id, other: Id| {
            let keys = (&self.prints[own as usize], &whole.prints[other as usize]);
            keys.0 == keys.1
        };
        let actions =
            |own: Id, other: Id| self.actions[own as usize] == whole.actions[other as usize];
        let images = |own: Id, other: Id| self.images[own as usize] == whole.images[other as usize];
        for rows in self.part.iter().flatten() {
            let same = (&actions as Same, &images as Same, &prints as Same);
            if let Some((row, own, other)) = self.grid.difference(&whole.grid, rows, same) {
                panic!("row {row} of a part ({rows:?}) is\n{own}\ninstead of\n{other}");
            }
        }
    }

    fn take_rows(&mut self, mut new: Self, rows: &[Range<usize>]) {
        if let Some(own) = self.own.take() {
            self.parts.clear();
            self.leave_frames(own);
        }
        let shift = Shift {
            action: self.actions.len() as Id,
            image: self.images.len() as Id,
            piece: self.grid.last_piece(),
            print: self.prints.len() as Id,
        };
        for rows in rows {
            self.grid.take_rows(&mut new.grid, rows.clone(), shift);
        }
        self.actions.append(&mut new.actions);
        self.images.append(&mut new.images);
        self.prints.append(&mut new.prints);
        let is_in = |row: usize| rows.iter().any(|rows| rows.contains(&row));
        let old = std::mem::take(&mut self.fields);
        let is_gone = |field: &Field| is_in(field.area.rows.start);
        self.fields = join(old, new.fields, |field| field.id, is_gone);
        let old = std::mem::take(&mut self.sliders);
        let is_gone = |slider: &Slider| is_in(slider.area.rows.start);
        self.sliders = join(old, new.sliders, |slider| slider.node, is_gone);
        self.sliders.truncate(MOST_SLIDERS);
        let old = std::mem::take(&mut self.wide_texts);
        let is_gone = |text: &WideText| is_in(text.area.rows.start);
        self.wide_texts = join(old, new.wide_texts, |text| text.node, is_gone);
        self.rows = join_rows(std::mem::take(&mut self.rows), new.rows, rows);
        self.anchors.retain(|_, row| !is_in(*row));
        self.anchors.extend(new.anchors);
        // All of them are there, but not their places.
        for media in new.media.iter_mut().filter(|it| it.area.is_none()) {
            let same = self.media.iter().find(|old| old.node == media.node);
            let old = same.filter(|old| old.area.as_ref().is_some_and(|it| !is_in(it.rows.start)));
            if let Some(old) = old {
                (media.area, media.is_hidden) = (old.area.clone(), old.is_hidden);
            }
        }
        self.media = new.media;
        self.openings = new.openings;
        self.base = new.base;
    }
}

/// Where everything starts after some rows have been drawn again.
pub fn join_rows(old: Vec<Start>, new: Vec<Start>, rows: &[Range<usize>]) -> Vec<Start> {
    let is_gone = |start: &Start| rows.iter().any(|rows| rows.contains(&start.row));
    join(old, new, |start| start.node, is_gone)
}

/// Puts what is new in its place among the others, which are in the same order. What is in both is taken from the new
/// ones, and what `is_gone` is left out otherwise.
fn join<T, K: Hash + Eq>(
    old: Vec<T>,
    new: Vec<T>,
    key: impl Fn(&T) -> K,
    is_gone: impl Fn(&T) -> bool,
) -> Vec<T> {
    let places: FxHashMap<K, usize> = new.iter().map(&key).zip(0..).collect();
    let mut all = Vec::with_capacity(old.len().max(new.len()));
    let mut new = new.into_iter();
    let mut taken = 0;
    for it in old {
        match places.get(&key(&it)) {
            Some(place) => {
                let count = (place + 1).saturating_sub(taken);
                all.extend(new.by_ref().take(count));
                taken += count;
            }
            None if is_gone(&it) => {}
            None => all.push(it),
        }
    }
    all.extend(new);
    all
}
