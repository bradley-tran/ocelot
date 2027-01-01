//! Puts the video that plays on the page in front of what the page has drawn there.
//!
//! Many pages have a player of their own around it. It shows a picture for as long as nothing plays, or says that the
//! video cannot be played. All of that would lie over the video. Whatever the page puts in front of the whole player
//! stays there.

use super::*;
use crate::film;

/// In a smaller video, nobody could make out anything.
const SMALLEST: (f32, f32) = (64.0, 48.0);
/// A smaller box around a video that cannot be seen is not a player, but a button or a part of a text.
const SMALLEST_PLAYER: (f32, f32) = (160.0, 90.0);
/// By how much the width or height of boxes can differ if they belong to the same player.
const ALIKE: f32 = 0.15;

/// Where the video is that plays.
#[derive(Default)]
pub(super) struct Stage {
    video: Option<NodeId>,
    /// Whether it leaves the texts there, see [`Playing`].
    is_clip: bool,
    /// All elements of its player.
    player: FxHashSet<NodeId>,
    /// The outermost one of them.
    outermost: Option<NodeId>,
    is_inside: bool,
    /// Where all of the video goes, and what can be seen of that.
    place: Option<(Rect, Rect)>,
}

impl Stage {
    pub fn new(doc: &BaseDocument, playing: Option<Playing>) -> Self {
        let video = playing.map(|playing| playing.node);
        let outermost = video.and_then(|video| player_of(doc, video));
        let elements = outermost.map(|player| crate::dom::inside(doc, player.id));
        Self {
            video,
            is_clip: playing.is_some_and(|playing| playing.is_clip),
            player: elements.into_iter().flatten().map(|it| it.id).collect(),
            outermost: outermost.map(|player| player.id),
            ..Self::default()
        }
    }

    /// Notes that an element is drawn now. Tells whether the video has to get in front of it afterwards. That is so
    /// for each part of the player that is drawn by itself.
    pub fn enter(&mut self, node: NodeId) -> bool {
        !self.is_inside && self.player.contains(&node) && {
            self.is_inside = true;
            true
        }
    }

    /// Notes where a video or sound of the page is.
    pub fn see(&mut self, node: NodeId, content: Rect, clip: Rect) {
        if self.video == Some(node) && is_as_large(content.size(), SMALLEST) {
            self.place = Some((content, clip));
        }
    }
}

fn is_as_large(size: Size, least: (f32, f32)) -> bool {
    size.width >= least.0.into() && size.height >= least.1.into()
}

fn size_of(node: &Node) -> (f32, f32) {
    let size = node.unrounded_layout().size;
    (size.width, size.height)
}

/// The outermost element that is about as large as a video. If the video itself has no size, this is about the box
/// around it that would show it.
pub(super) fn player_of(doc: &BaseDocument, video: NodeId) -> Option<&Node> {
    let around = std::iter::successors(doc.get_node(video), |node| doc.get_node(node.parent?));
    let mut around = around
        .take_while(|node| !is_page(doc, node))
        // The video can stick out of these.
        .filter(|node| size_of(node).0 > 0.0 && size_of(node).1 > 0.0);
    let first = around.find(|node| {
        let (width, height) = size_of(node);
        let least = match node.id == video {
            true => SMALLEST,
            false => SMALLEST_PLAYER,
        };
        is_as_large(Size::new(width.into(), height.into()), least)
    })?;
    let (width, height) = size_of(first);
    let window = doc.viewport().window_size;
    if first.id != video && height > window.1 as f32 {
        // This has more in it than a player.
        return None;
    }
    let is_alike = |node: &&Node| {
        let (other_width, other_height) = size_of(node);
        let is_near = |a: f32, b: f32| (a - b).abs() <= a.min(b) * ALIKE;
        is_near(width, other_width) && is_near(height, other_height)
    };
    Some(around.take_while(is_alike).last().unwrap_or(first))
}

impl Painter<'_> {
    /// Puts the video in front of its player, or of a part of that. `origin` is where the box starts that contains
    /// this element.
    pub(super) fn raise_video(&mut self, node: &Node, origin: Point, clip: Rect) {
        self.stage.is_inside = false;
        let is_shown = || {
            let style = node.primary_styles();
            style.is_some_and(|it| it.get_inherited_box().visibility == Visibility::Visible)
        };
        if self.stage.place.is_none() && self.stage.outermost == Some(node.id) && is_shown() {
            self.stage.place = Some((upright_box(self.doc, node, origin), clip));
        }
        let Some((whole, clip)) = self.stage.place.filter(|_| !self.is_copy) else {
            return;
        };
        // More than this would have no place in memory either.
        let most = f64::from(film::LARGEST);
        let room = Size::new(most * CELL_W, most * CELL_H);
        let shown = Rect::from_center_size(whole.center(), whole.size().min(room));
        let (cols, rows) = cells(shown);
        let (seen_cols, seen_rows) = cells(shown.intersect(clip));
        let count = |range: &Range<i64>| u32::try_from(range.end - range.start).unwrap_or(0);
        let size = (
            count(&cols).min(film::LARGEST),
            count(&rows).min(film::LARGEST),
        );
        if seen_cols.is_empty() || seen_rows.is_empty() || size.0 == 0 || size.1 == 0 {
            return;
        }
        let print = Print::screen((cols.start, rows.start), size);
        let id = match self.prints.iter().position(|print| print.is_screen) {
            Some(index) => {
                self.prints[index] = print;
                index
            }
            None => {
                self.prints.push(print);
                self.prints.len() - 1
            }
        };
        let is_clip = self.stage.is_clip;
        let (cols, rows) = (seen_cols.clone(), seen_rows.clone());
        self.grid.show_video(cols, rows, id as Id, is_clip);
        // Something that only looks nice can lie between the clip and the link around it.
        let video = self.stage.video.filter(|_| is_clip);
        let video = video.and_then(|video| self.doc.get_node(video));
        if let Some(action) = video.and_then(|video| self.action_of(video)) {
            self.grid.add_action(seen_cols, seen_rows, action);
        }
    }
}
