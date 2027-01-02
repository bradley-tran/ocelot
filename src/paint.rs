//! Draws a laid-out page onto a grid of terminal cells.
//!
//! This follows the order in which Blitz's own painter visits the page, so overlapping elements
//! end up in the right order.

use std::collections::HashMap;
use std::ops::{Deref, Range};
use std::rc::Rc;

use blitz_dom::node::{
    ImageData, ListItemLayoutPosition, Marker, SpecialElementData, SvgImageData, TextBrush,
};
use blitz_dom::text::Icon;
use blitz_dom::{BaseDocument, CopyStyleGetters, Node, NodeId};
use kurbo::{Affine, Point, Rect, Size, Vec2};
use parley::layout::BreakReason;
use parley::{GlyphRun, Layout, Line as TextLine, PositionedInlineBox, PositionedLayoutItem};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use style::color::{AbsoluteColor, ColorSpace};
use style::computed_values::{
    object_fit::T as ObjectFit, position::T as Position, visibility::T as Visibility,
};
use style::properties::ComputedValues;
use style::values::computed::{
    ClipRectOrAuto, LengthOrAuto, Overflow, TextDecorationLine, font::FontStyle,
};
use style::values::specified::box_::{AlignmentBaseline, DisplayOutside};
use style::values::specified::color::{ColorSchemeFlags, SystemColor};
use style::values::specified::text::{TextAlignKeyword, TextOverflowSide};

use crate::cell_font::{BASELINE, CELL_H, CELL_W, char_width, room_for};
use crate::colors::{darkened_text, is_readable, plain_on, readable};
use crate::corners::Corners;
use crate::dom::{attr, is_described, is_frame, is_picture, shown_around, tag};
use crate::drawing::{self, Drawings, Placed, Spot, scale_in};
use crate::filters::{Filter, opacity_of};
use crate::forms::{self, Choice, Control, Entered};
use crate::glyphs;
use crate::grid::{Grid, Half, Id, LineStart, Mask, Piece, Rgb, Shift, Style, blend};
use crate::media::{self, Media, is_media};
use crate::overlays::Lifts;
use crate::page::frames::FrameId;
use crate::panes::{Laid, MOST_PANES, Pane};
use crate::picture::{Look, OnTerminal, Picture, part_of};
use crate::pins::{Pin, View};
use crate::prints::{Below, Negative, Negatives, Original, Print, Source, TILE};
use crate::prompt::{mask, wrap};
use crate::screen::{fit, shorten_middle, width};
use crate::shapes::{Cut, Rest, Shape};
use crate::sliders::{MOST_SLIDERS, Slider, WideText};
use crate::toggles::{Toggle, Toggles};
use crate::unfold::{Unfolded, place, reach};
use crate::vector;

mod backdrops;
mod borders;
mod lines;
mod marks;
mod masks;
mod names;
mod parts;
mod pieces;
mod shadows;
mod stage;
mod turned;
mod wide;

use backdrops::{Cover, Drawn, Edges, Emblem, Ink, Shell, area_of, color_behind, letter_color};
pub use backdrops::{has_mask, has_picture};
use lines::is_underlined;
use parts::Part as Piecework;
pub use parts::{Form, Moves, join_rows};
use pieces::Bit;
use stage::Stage;
pub use turned::is_turned;
use turned::{clip_shape, flat_box, shift, upright_box};

pub const WHITE: Rgb = [255; 3];
const IMAGE_COLOR: [f32; 4] = [0.5, 0.5, 0.5, 0.35];
/// What a video looks like without a picture, and what is behind its name.
const MEDIA_COLOR: [f32; 4] = [0.2, 0.2, 0.2, 1.0];
const LABEL_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// How much of its text color a field's background gets. Borders are not drawn, so an empty field
/// would be invisible without this.
const FIELD_SHADE: f32 = 0.1;
/// Links and buttons smaller than this, in pixels, are hidden on purpose.
pub const SMALLEST_ICON: f64 = 4.0;
/// Keeps places in the middle of two cells, which are common, from going either way because of tiny
/// errors in calculations. In pixels.
const NUDGE: f64 = 0.01;
/// The largest text that counts as a label on a picture, in cells.
const LARGEST_LABEL: (f64, f64) = (30.0, 3.0);
/// Names with less room than this, in cells, are not worth a change of place.
const SHORTEST_NAME: usize = 6;
/// How far a label can move to get out of the way of other text, in cells.
const LABEL_REACH: (i64, i64) = (10, 2);
/// Stops a broken layout from asking for an enormous grid. The longest pages of the web have about 200,000
/// rows, and much further down, the numbers of the layout are not exact enough for places in a row.
const MAX_ROWS: f64 = 500_000.0;
/// Frames smaller than this, in pixels, are not there to be seen.
const SMALLEST_FRAME: (f64, f64) = (4.0 * CELL_W, CELL_H);
/// How many cells a frame can have in each direction. No window is larger.
const LARGEST_FRAME: usize = 1000;
/// How many frames a page can have. Only a few of them are loaded, see `page/frames.rs`.
const MOST_OPENINGS: usize = 200;

#[derive(Serialize, Deserialize)]
pub struct Painting {
    pub grid: Grid,
    /// What the cells of the grid do. They refer to these by position.
    pub actions: Vec<Action>,
    /// Image addresses as the page wrote them, which cells refer to in the same way.
    pub images: Vec<String>,
    /// What these addresses are relative to, if that is not the page itself.
    pub base: Option<String>,
    /// The text fields and menus that can be seen, in page order.
    pub fields: Vec<Field>,
    /// What the user can play in another program.
    pub media: Vec<Media>,
    /// The row where each element with an `id` starts.
    pub anchors: HashMap<String, usize>,
    /// The row where every element starts, in the order they were drawn.
    pub rows: Vec<Start>,
    /// Where the page has left room for frames. Cells refer to these by position.
    pub openings: Vec<Opening>,
    /// The pictures that the terminal can draw itself. Cells refer to these by position.
    pub prints: Vec<Print>,
    /// What these are made from. The page keeps it for itself.
    #[serde(skip)]
    pub negatives: Negatives,
    /// The areas that scroll by themselves. Those in others come after them.
    pub panes: Vec<Pane>,
    /// The boxes that can have their original width, see `sliders.rs`.
    pub sliders: Vec<Slider>,
    /// All that is in those of them that are wider than what can be seen of them.
    pub wide_texts: Vec<WideText>,
    /// How many rows belong to the page itself, if there are any of these areas.
    pub page_rows: Option<usize>,
    /// Which rows are there, if that is only a part: first those of the page, and then those of each area. See
    /// `paint/parts.rs`.
    pub part: Option<Vec<Range<usize>>>,
    /// What the user sees of it.
    #[serde(skip)]
    pub view: View,
    /// What the page is put together from then, see `panes.rs`.
    #[serde(skip)]
    pub laid: Option<Box<Laid>>,
    /// The frames that have been drawn in there, with those that are in other frames.
    #[serde(skip)]
    parts: Vec<Part>,
    /// What was there before that.
    #[serde(skip)]
    own: Option<Own>,
}

/// Where a page wants to show another page.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Opening {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    /// The column and row where it starts, which can be out of sight.
    pub corner: (i64, i64),
    /// The cells where it can be seen.
    pub area: Area,
    /// How many columns and rows the page wants it to have.
    pub size: (usize, usize),
    /// What is behind it.
    pub background: Rgb,
    /// Whether the page has dark colors there.
    pub is_dark: bool,
    pub content: Content,
    /// What links and scripts know it by. Empty if it has no name.
    pub name: String,
    /// What the page says about it. Empty if it says nothing.
    pub title: String,
    /// What the page allows it to do, or nothing if there is no limit.
    pub sandbox: Option<String>,
    /// Whether nobody can see it, but a script waits for a message from there.
    pub is_unseen: bool,
}

/// What is in a frame at first.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Content {
    /// Nothing, but links and scripts can still show a page there.
    Nothing,
    /// The page at an address as the page around it wrote it.
    Address(String),
    /// A page that is a part of the page around it.
    Markup(String),
}

/// Where the things of a frame start in the lists of a [`Painting`].
#[derive(Clone, Copy)]
struct Part {
    frame: FrameId,
    actions: usize,
    images: usize,
    fields: usize,
    media: usize,
    prints: usize,
}

/// How many things in a [`Painting`] do not belong to a frame.
#[derive(Clone, Copy)]
struct Own {
    actions: usize,
    images: usize,
    fields: usize,
    media: usize,
    prints: usize,
    pieces: Id,
}

impl Painting {
    /// What a page looks like that has not drawn anything.
    pub fn empty(cols: usize) -> Self {
        Self::plain(Grid::new(cols, 0, WHITE))
    }

    /// A drawing with nothing in it that the user can use.
    pub fn plain(grid: Grid) -> Self {
        Self {
            grid,
            actions: Vec::new(),
            images: Vec::new(),
            base: None,
            fields: Vec::new(),
            media: Vec::new(),
            anchors: HashMap::new(),
            rows: Vec::new(),
            openings: Vec::new(),
            prints: Vec::new(),
            negatives: Negatives::default(),
            panes: Vec::new(),
            sliders: Vec::new(),
            wide_texts: Vec::new(),
            page_rows: None,
            part: None,
            view: View::default(),
            laid: None,
            parts: Vec::new(),
            own: None,
        }
    }

    /// Draws what frames show, each in the opening with the given position. This takes the place of
    /// what they have shown before.
    pub fn fill<'a>(&mut self, frames: impl Iterator<Item = (usize, FrameId, &'a Self)>) {
        self.change_whole(|this| this.fill_whole(frames));
        self.arrange();
    }

    fn fill_whole<'a>(&mut self, frames: impl Iterator<Item = (usize, FrameId, &'a Self)>) {
        let own = *self.own.get_or_insert_with(|| Own {
            actions: self.actions.len(),
            images: self.images.len(),
            fields: self.fields.len(),
            media: self.media.len(),
            prints: self.prints.len(),
            pieces: self.grid.last_piece(),
        });
        self.parts.clear();
        self.leave_frames(own);
        let mut pieces = own.pieces;
        for (index, frame, content) in frames {
            let Some(opening) = self.openings.get(index) else {
                continue;
            };
            let start = |frame, inner: [usize; 5]| Part {
                frame,
                actions: self.actions.len() + inner[0],
                images: self.images.len() + inner[1],
                fields: self.fields.len() + inner[2],
                media: self.media.len() + inner[3],
                prints: self.prints.len() + inner[4],
            };
            let inner = content.parts.iter();
            let inner = inner.map(|part| {
                let Part {
                    actions,
                    images,
                    fields,
                    media,
                    prints,
                    ..
                } = *part;
                (part.frame, [actions, images, fields, media, prints])
            });
            let parts: Vec<_> = std::iter::once((frame, [0; 5]))
                .chain(inner)
                .map(|(frame, inner)| start(frame, inner))
                .collect();
            let shift = Shift {
                action: self.actions.len() as Id,
                image: self.images.len() as Id,
                piece: pieces,
                print: self.prints.len() as Id,
            };
            let Opening { corner, area, .. } = opening;
            let place = (&area.cols, &area.rows);
            self.grid
                .fill_frame(index as Id, place, *corner, &content.grid, shift);
            let fields = content.fields.iter().map(|field| Field {
                area: field.area.seen_through(*corner, area),
                ..field.clone()
            });
            self.fields.extend(fields);
            let media = content.media.iter().map(|media| {
                let place = media.area.as_ref();
                let place = place.map(|it| it.seen_through(*corner, area));
                Media {
                    area: place.filter(|area| !area.is_empty()),
                    ..media.clone()
                }
            });
            self.media.extend(media);
            let prints = content.prints.iter().map(|print| Print {
                corner: (print.corner.0 + corner.0, print.corner.1 + corner.1),
                ..*print
            });
            self.prints.extend(prints);
            self.actions.extend(content.actions.iter().cloned());
            self.images.extend(content.images.iter().cloned());
            self.parts.extend(parts);
            pieces += content.grid.last_piece();
        }
    }

    /// Takes out what frames show.
    fn leave_frames(&mut self, own: Own) {
        self.actions.truncate(own.actions);
        self.images.truncate(own.images);
        self.fields.truncate(own.fields);
        self.media.truncate(own.media);
        self.prints.truncate(own.prints);
        for (index, opening) in self.openings.iter().enumerate() {
            let Area { cols, rows } = &opening.area;
            self.grid.empty_frame(index as Id, (cols, rows));
        }
    }

    /// The frame that something in one of the lists belongs to, or zero if it is the page's own.
    fn owner(&self, index: usize, start: impl Fn(&Part) -> usize) -> FrameId {
        let later = self.parts.partition_point(|part| start(part) <= index);
        let part = later.checked_sub(1).map(|last| &self.parts[last]);
        part.map_or(0, |part| part.frame)
    }

    /// What a cell does, and the frame that it is in.
    pub fn action(&self, id: Id) -> Option<(FrameId, &Action)> {
        let index = id as usize;
        let action = self.actions.get(index)?;
        Some((self.owner(index, |part| part.actions), action))
    }

    /// The address of an image, and the frame that it is in.
    pub fn image(&self, id: Id) -> Option<(FrameId, &str)> {
        let index = id as usize;
        let image = self.images.get(index)?;
        Some((self.owner(index, |part| part.images), image))
    }

    /// A picture that the terminal can draw, and the frame that it is in.
    pub fn print(&self, id: Id) -> Option<(FrameId, &Print)> {
        let index = id as usize;
        let print = self.prints.get(index)?;
        Some((self.owner(index, |part| part.prints), print))
    }

    /// Everything to play, with the frame that it is in.
    pub fn all_media(&self) -> impl Iterator<Item = (FrameId, &Media)> {
        let media = self.media.iter().enumerate();
        media.map(|(index, media)| (self.owner(index, |part| part.media), media))
    }

    /// All text fields and menus that can be seen, with the frame that they are in.
    pub fn all_fields(&self) -> impl Iterator<Item = (FrameId, &Field)> {
        let fields = self.fields.iter().enumerate();
        fields.map(|(index, field)| (self.owner(index, |part| part.fields), field))
    }

    /// The fields that do not belong to frames.
    pub fn own_fields(&self) -> impl Iterator<Item = &Field> {
        let count = self.own.map_or(self.fields.len(), |own| own.fields);
        self.fields[..count].iter()
    }

    pub fn text_of(&self, field: NodeId) -> Option<&String> {
        let field = self.own_fields().find(|other| other.id == field);
        field.map(|field| &field.text)
    }

    /// Whether what the process of a page has drawn can be shown. See [`Grid::is_valid`].
    pub fn is_valid(&self) -> bool {
        let height = self.grid.height();
        let fits = |range: &Range<usize>, end| range.start <= range.end && range.end <= end;
        self.grid.is_valid()
            && self.has_valid_panes()
            && self.has_valid_part()
            && self.rows.iter().all(|start| start.row <= height)
            && self.anchors.values().all(|row| *row <= height)
            && self.fields.iter().all(|field| {
                fits(&field.area.cols, self.grid.cols) && fits(&field.area.rows, height)
            })
            && self.media.iter().all(|media| {
                let area = media.area.as_ref();
                area.is_none_or(|it| fits(&it.cols, self.grid.cols) && fits(&it.rows, height))
            })
            && self.sliders.len() <= MOST_SLIDERS
            && self.sliders.iter().all(|slider| {
                let Area { cols, rows } = &slider.area;
                slider.is_valid() && fits(cols, self.grid.cols) && fits(rows, height)
            })
            && self.wide_texts.len() <= self.sliders.len()
            && self.wide_texts.iter().all(|text| {
                let Area { cols, rows } = &text.area;
                text.is_valid() && fits(cols, self.grid.cols) && fits(rows, height)
            })
            && self.grid.has_prints(self.prints.len())
            && self.prints.iter().all(Print::is_valid)
            && self.openings.len() <= MOST_OPENINGS
            && self.grid.has_frames(self.openings.len())
            && self.openings.iter().all(|opening| {
                let (cols, rows) = opening.size;
                fits(&opening.area.cols, self.grid.cols)
                    && fits(&opening.area.rows, height)
                    && [cols, rows].iter().all(|size| *size <= LARGEST_FRAME)
                    && [opening.corner.0, opening.corner.1]
                        .iter()
                        .all(|place| place.unsigned_abs() <= u64::from(u32::MAX))
            })
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Start {
    #[serde(with = "crate::dom::id")]
    pub node: NodeId,
    pub row: usize,
    /// Whether it is in a box that is drawn where the user is, see `overlays.rs`.
    pub is_lifted: bool,
}

/// A text field or menu.
#[derive(Clone, Serialize, Deserialize)]
pub struct Field {
    #[serde(with = "crate::dom::id")]
    pub id: NodeId,
    /// The cells where it shows its value.
    pub area: Area,
    pub control: Control,
    /// Whether the user can change its value.
    pub is_usable: bool,
    /// What a text field holds.
    pub text: String,
    /// What a menu lets the user choose.
    pub choices: Vec<Choice>,
    #[serde(with = "crate::dom::ids")]
    pub chosen: Vec<NodeId>,
    pub takes_several: bool,
    /// How many letters fit in a text field of a PDF. Other pages see to that themselves.
    pub longest: Option<usize>,
}

/// What only pages with scripts have.
#[derive(Clone, Copy)]
pub struct Scripted<'a> {
    /// Tells whether scripts do something when an element is picked.
    pub is_clickable: &'a dyn Fn(&Node) -> bool,
    pub drawings: &'a Drawings,
    /// What scripts have put in frames.
    pub frames: &'a HashMap<NodeId, String>,
    /// The frames that are needed even if nobody can see them.
    pub awaited: &'a [NodeId],
    /// Which videos scripts have made silent, or not silent any more.
    pub silenced: &'a HashMap<NodeId, bool>,
}

/// Something that Ocelot plays on the page.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Playing {
    pub node: NodeId,
    /// Whether it only plays because the mouse is there. What the page has written over it stays then, and can still
    /// be picked.
    pub is_clip: bool,
}

/// What a page is drawn on.
#[derive(Clone, Copy, PartialEq)]
pub struct Ground {
    pub cols: usize,
    /// What can be seen where the page itself has no color.
    pub color: Rgb,
    /// Whether that is what a page with dark colors has around it. One with other colors has its own ground.
    pub is_dark: bool,
    /// Whether to show the pictures that the page has behind its texts.
    pub has_backdrops: bool,
    /// Whether to say what the terminal can draw itself.
    pub has_prints: bool,
    /// Whether some areas scroll by themselves. If not, the page shows all that is in them.
    pub has_panes: bool,
    /// The video or sound of the page that Ocelot plays.
    pub playing: Option<Playing>,
}

impl Ground {
    pub fn white(cols: usize, has_backdrops: bool) -> Self {
        Self {
            cols,
            color: WHITE,
            is_dark: false,
            has_backdrops,
            has_prints: false,
            has_panes: false,
            playing: None,
        }
    }
}

/// What happens when the user picks something on the page.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Action {
    /// Follow a link, to an address as the page wrote it.
    Open {
        address: String,
        /// The name of the window that shows it. Empty if it is the one that the link is in.
        window: String,
    },
    /// Use a form control.
    Use(#[serde(with = "crate::dom::id")] NodeId),
    /// Let the page's scripts decide what a click does.
    Click {
        #[serde(with = "crate::dom::id")]
        node: NodeId,
        /// Where it leads as the page wrote it, if it is a link.
        address: Option<String>,
    },
    /// Play a video or sound, with an address as the page wrote it.
    Play(String),
    /// Read a note in a PDF, by the number of its page and its own on there.
    Read(u32, u32),
}

impl Action {
    /// Where a link leads.
    pub fn address(&self) -> Option<&str> {
        match self {
            Self::Open { address, .. } => Some(address),
            Self::Click { address, .. } => address.as_deref(),
            Self::Use(_) | Self::Play(_) | Self::Read(..) => None,
        }
    }

    /// The address of a link, or of something to play.
    pub fn file(&self) -> Option<&str> {
        match self {
            Self::Play(source) => Some(source),
            _ => self.address(),
        }
    }
}

/// The same cells as an area. Nothing comes before the start of the page.
fn area_on_page(cols: &Range<i64>, rows: &Range<i64>) -> Area {
    let place = |cell: i64| usize::try_from(cell).unwrap_or(0);
    let range = |range: &Range<i64>| place(range.start)..place(range.end);
    Area {
        cols: range(cols),
        rows: range(rows),
    }
}

/// A part of the grid. It is at least one cell large, except for something in a frame that is out of
/// sight, or for the frame itself.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Area {
    pub cols: Range<usize>,
    pub rows: Range<usize>,
}

impl Area {
    /// Where this part of a frame is on the page around it, which can only be seen in `window`.
    pub fn seen_through(&self, (left, top): (i64, i64), window: &Self) -> Self {
        let place = |range: &Range<usize>, start: i64, window: &Range<usize>| {
            let place = |cell: usize| {
                let cell = usize::try_from(cell as i64 + start).unwrap_or(0);
                cell.clamp(window.start, window.end)
            };
            place(range.start)..place(range.end)
        };
        Self {
            cols: place(&self.cols, left, &window.cols),
            rows: place(&self.rows, top, &window.rows),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cols.is_empty() || self.rows.is_empty()
    }
}

pub fn paint(
    doc: &BaseDocument,
    entered: &Entered,
    scripted: Option<Scripted<'_>>,
    unfolded: &Unfolded,
    ground: Ground,
) -> Painting {
    paint_rows(doc, entered, scripted, unfolded, ground, None)
}

/// The same, but if some rows are given, only what can be seen there is drawn, see `paint/parts.rs`.
pub fn paint_rows(
    doc: &BaseDocument,
    entered: &Entered,
    scripted: Option<Scripted<'_>>,
    unfolded: &Unfolded,
    ground: Ground,
    part: Option<Range<usize>>,
) -> Painting {
    let mut painter = Painter::new(doc, entered, scripted, unfolded, ground);
    let (mut page_rows, mut wide_texts) = (0, Vec::new());
    if let Some(root) = doc.try_root_element() {
        let rows = (drawn_height(doc, &unfolded.lifts) / CELL_H)
            .ceil()
            .clamp(0.0, MAX_ROWS) as usize;
        page_rows = rows;
        painter.part = part.map(|seen| {
            // What comes after the page are its areas.
            let seen = seen.start.min(rows)..seen.end.min(rows);
            Piecework::new(doc, unfolded, seen)
        });
        painter.canvas(root, ground.cols, rows, ground_of(doc, root, ground));
        let end = match unfolded.panes.is_empty() && unfolded.pins.is_empty() {
            true => f64::MAX,
            // What comes further down is in these.
            false => rows as f64 * CELL_H,
        };
        painter.element(root, Point::ZERO, Rect::new(0.0, 0.0, f64::MAX, end));
        painter.grid.layer = None;
        painter.name_media();
        painter.clear_torn_icons();
        painter.mark_toggles();
        painter.note_torn();
        painter.name_icons();
        painter.close_panes();
        painter.unseen_frames();
        painter.grid.draw_lines();
        let numbers = in_reading_order(doc, &painter.owners);
        painter.grid.number_pieces(&numbers);
        wide_texts = painter.wide_texts();
    }
    painter.media.cut(painter.grid.cols, painter.grid.height());
    Painting {
        grid: painter.grid,
        actions: painter.actions,
        images: painter.images,
        base: (doc.base_url() != doc.own_url()).then(|| doc.base_url().to_string()),
        fields: painter.fields,
        media: media::find(doc, painter.media, |node| {
            scripted.and_then(|it| it.silenced.get(&node).copied())
        }),
        anchors: painter.anchors,
        rows: painter.rows,
        openings: painter.openings,
        prints: painter.prints,
        negatives: painter.negatives,
        page_rows: (!painter.panes.is_empty()).then_some(page_rows),
        panes: painter.panes,
        sliders: painter.sliders,
        wide_texts,
        part: painter.part.map(|part| part.rows),
        view: View::default(),
        laid: None,
        parts: Vec::new(),
        own: None,
    }
}

/// What can be seen where the page has no color. A page in a frame shows what is around it, unless one of them has
/// dark colors and the other one does not.
fn ground_of(doc: &BaseDocument, root: &Node, ground: Ground) -> Rgb {
    let is_dark = is_dark(doc, root);
    if is_dark == ground.is_dark {
        return ground.color;
    }
    let scheme = match is_dark {
        true => ColorSchemeFlags::DARK,
        false => ColorSchemeFlags::LIGHT,
    };
    let device = doc.stylist().device();
    let canvas = srgb(&device.system_color(SystemColor::Canvas, scheme));
    blend(canvas, WHITE)
}

/// Whether an element has dark colors, because the page allows it and the user prefers them.
fn is_dark(doc: &BaseDocument, node: &Node) -> bool {
    let style = node.primary_styles();
    let scheme = style.map(|style| style.get_inherited_ui().color_scheme_bits());
    scheme.is_some_and(|scheme| doc.stylist().device().is_dark_color_scheme(scheme))
}

/// How long a page is, in pixels.
pub fn height(doc: &BaseDocument) -> f64 {
    measure(doc, |_, _| {})
}

/// The same for its drawing, where some boxes are further down than in the window.
fn drawn_height(doc: &BaseDocument, lifts: &Lifts) -> f64 {
    let mut end = height(doc);
    if lifts.has_places() {
        look_with(doc, lifts, &mut |_, sight| {
            if let Sight::Thing(place) = sight {
                end = end.max(place.y1);
            }
        });
    }
    end
}

/// How long a page is, in pixels. Shows where its elements are on the way.
pub fn measure(doc: &BaseDocument, mut see_box: impl FnMut(&Node, Rect)) -> f64 {
    let Some(root) = doc.try_root_element() else {
        return 0.0;
    };
    let height = f64::from(root.final_layout().size.height);
    let height = root.scrollable_overflow().y1.max(height);
    // What a box cuts off does not make the page longer, but what the page has placed somewhere else does.
    let (waiting, end) = Lifts::waiting(doc);
    let mut end = height.max(end);
    look_with(doc, &waiting, &mut |node, sight| match sight {
        Sight::Box { place, .. } => see_box(node, place),
        Sight::Thing(place) => end = end.max(place.y1),
    });
    end
}

/// Something that comes up while looking through a page.
pub enum Sight {
    /// An element that takes part in the drawing.
    Box {
        place: Rect,
        /// The part of the page where it can be seen.
        clip: Rect,
        /// What [`text_place`] says about it.
        text: Option<Rect>,
    },
    /// A text or something to use, as far as it can be seen.
    Thing(Rect),
}

/// Goes through what the user can see of a page, like [`Painter::element`] does.
pub fn look(doc: &BaseDocument, see: &mut impl FnMut(&Node, Sight)) {
    look_with(doc, &Lifts::default(), see);
}

/// The same for its drawing, where some boxes are further down than in the window.
pub fn look_with(doc: &BaseDocument, lifts: &Lifts, see: &mut impl FnMut(&Node, Sight)) {
    if let Some(root) = doc.try_root_element() {
        look_at(doc, lifts, root, Point::ZERO, whole_page(doc), see);
    }
}

/// The same for all that is in an area that scrolls by itself, whether it can be seen now or not.
pub fn look_through(doc: &BaseDocument, area: &Node, see: &mut impl FnMut(&Node, Sight)) {
    let origin = place(doc, area).origin();
    let everywhere = Rect {
        x0: f64::MIN,
        y0: f64::MIN,
        ..whole_page(doc)
    };
    let lifts = Lifts::default();
    for level in [Level::Behind, Level::InFront] {
        each_child(doc, &lifts, area, level, |child| {
            let (origin, clip) = place_of_child(doc, &lifts, child, area, (origin, everywhere));
            look_at(doc, &lifts, child, origin, clip, see);
        });
    }
}

/// The same for a box that stays at its place in the window, also for what is above or below that.
pub fn look_in(doc: &BaseDocument, node: &Node, see: &mut impl FnMut(&Node, Sight)) {
    let around = node.containing_block().and_then(|id| doc.get_node(id));
    let origin = around.map_or(Point::ZERO, |around| {
        origin_inside(around, place(doc, around))
    });
    let everywhere = Rect {
        y0: f64::MIN,
        ..whole_page(doc)
    };
    look_at(doc, &Lifts::default(), node, origin, everywhere, see);
}

/// Everywhere that a page can have something to see.
fn whole_page(doc: &BaseDocument) -> Rect {
    let width = doc.viewport().window_size.0.into();
    Rect::new(0.0, 0.0, width, f64::MAX)
}

fn look_at(
    doc: &BaseDocument,
    lifts: &Lifts,
    node: &Node,
    origin: Point,
    clip: Rect,
    see: &mut impl FnMut(&Node, Sight),
) {
    let Some((_, style)) = node.element_data().zip(node.primary_styles()) else {
        return;
    };
    let place = upright_box(doc, node, origin);
    if style.clone_display().outside() == DisplayOutside::None
        || opacity_of(&style) == 0.0
        || is_clipped_away(&style, place.size())
    {
        return;
    }
    let clip = clip_shape(&style, place, clip);
    let inside = clip_inside(doc, node, &style, place, clip);
    if style.get_inherited_box().visibility == Visibility::Visible {
        let text = text_place(node);
        see(node, Sight::Box { place, clip, text });
        let text = text.map(|text| (text + place.origin().to_vec2()).intersect(inside));
        let is_thing = is_picture(node) || is_frame(node) || Control::of(node).is_some();
        let thing = is_thing.then(|| place.intersect(clip));
        for seen in [text, thing].into_iter().flatten() {
            if seen.width() >= SMALLEST_ICON && seen.height() >= SMALLEST_ICON {
                see(node, Sight::Thing(seen));
            }
        }
    }
    let origin = origin_inside(node, place);
    for level in [Level::Behind, Level::InFront] {
        each_child(doc, lifts, node, level, |child| {
            let (origin, clip) = place_of_child(doc, lifts, child, node, (origin, inside));
            look_at(doc, lifts, child, origin, clip, see);
        });
    }
}

/// Where the lines of an element's own text are, measured from the corner of its box.
pub fn text_place(node: &Node) -> Option<Rect> {
    let text = node.element_data()?.inline_layout_data.as_ref()?;
    if !node.flags.is_inline_root() || text.text.trim().is_empty() {
        return None;
    }
    let layout = node.unrounded_layout();
    let inset = layout.border + layout.padding;
    let origin = Vec2::new(inset.left.into(), (inset.top + text.block_offset).into());
    let lines = text.layout.lines().filter_map(|line| {
        let metrics = line.metrics();
        // Preformatted text often ends with an empty line, for which boxes have no room.
        (metrics.advance > metrics.hanging_advance).then(|| {
            Rect::new(
                metrics.offset.into(),
                metrics.block_min_coord.into(),
                // Spaces at the end of a line can stick out.
                (metrics.offset + metrics.advance - metrics.hanging_advance).into(),
                metrics.block_max_coord.into(),
            )
        })
    });
    lines
        .reduce(|all, line| all.union(line))
        .map(|all| all + origin)
}

/// Where an element is, if the box that contains it starts at `origin`.
pub fn border_box(node: &Node, origin: Point) -> Rect {
    flat_box(node, origin) + shift(node)
}

/// What can be seen of what is in an element.
fn clip_inside(
    doc: &BaseDocument,
    node: &Node,
    style: &ComputedValues,
    border_box: Rect,
    clip: Rect,
) -> Rect {
    // The whole page scrolls instead of its root and body, which are often only one screen high.
    if is_page(doc, node) {
        clip
    } else {
        clip_overflow(style, border_box, clip)
    }
}

/// How far in front something is: its `z-index`, and where it is in the page.
type Height = (i32, Vec<usize>);

/// How far in front an element is among those that another one contains, if the page has placed it or something
/// around it. The others are behind those.
fn height_in(doc: &BaseDocument, node: &Node, outer: &Node) -> Option<Height> {
    let (mut z_index, mut place) = (None, Vec::new());
    let mut current = node;
    while current.id != outer.id {
        let style = current.primary_styles();
        if let Some(style) = style.filter(|it| it.get_box().position != Position::Static) {
            z_index = Some(style.clone_z_index().integer_or(z_index.unwrap_or(0)));
        }
        let parent = doc.get_node(current.parent?)?;
        place.push(if parent.before() == Some(current.id) {
            0
        } else {
            let index = parent.children.iter().position(|id| *id == current.id);
            index.map_or(usize::MAX, |index| index + 1)
        });
        current = parent;
    }
    place.reverse();
    Some((z_index?, place))
}

/// Whether this is the root element or the body.
pub fn is_page(doc: &BaseDocument, node: &Node) -> bool {
    let root = doc.try_root_element().map(|root| root.id);
    Some(node.id) == root || (tag(node) == "body" && node.parent == root)
}

/// Where the box starts that contains what is in an element.
fn origin_inside(node: &Node, border_box: Rect) -> Point {
    let scroll = node.scroll_offset();
    border_box.origin() - Vec2::new(scroll.x, scroll.y)
}

/// Where something is that belongs to the drawing of an element.
#[derive(Clone, Copy, PartialEq)]
enum Level {
    /// Between the background of the element and its own text.
    Behind,
    InFront,
}

/// Goes through what belongs to the drawing of an element on one of the levels, from back to front.
fn each_child<'a>(
    doc: &'a BaseDocument,
    lifts: &Lifts,
    node: &Node,
    level: Level,
    mut work: impl FnMut(&'a Node),
) {
    let is_drawn = |child: &&Node| !lifts.hides(child.id) && !is_faded(doc, child, node);
    let mut work = |id| {
        if let Some(child) = doc.get_node(id).filter(is_drawn) {
            work(child);
        }
    };
    let stacking = node.stacking_context.as_deref();
    if level == Level::Behind {
        let below = stacking.map(|it| it.neg_z_hoisted_children());
        below.into_iter().flatten().for_each(|it| work(it.node_id));
        return;
    }
    for id in node.paint_children.borrow().iter().flatten() {
        work(*id);
    }
    let above = stacking.map(|it| it.pos_z_hoisted_children());
    above.into_iter().flatten().for_each(|it| work(it.node_id));
}

/// Whether something between an element and the one that draws it is see-through. What the page has placed
/// freely belongs to the box that it is placed in, which can be further out.
fn is_faded(doc: &BaseDocument, node: &Node, painter: &Node) -> bool {
    if node.oof_containing_block.get().is_none() {
        return false;
    }
    let outer = |node: &Node| doc.get_node(node.layout_parent.get()?);
    let around = std::iter::successors(outer(node), |node| outer(node));
    around
        .take_while(|between| between.id != painter.id)
        .filter_map(Node::primary_styles)
        .any(|style| opacity_of(&style) == 0.0)
}

/// Whether the layout has added a box for what is between others. What pages add with `::before` and `::after`
/// is an element like others.
fn is_added(doc: &BaseDocument, node: &Node) -> bool {
    let parent = node.parent.and_then(|id| doc.get_node(id));
    let is_from_page =
        parent.is_some_and(|parent| [parent.before(), parent.after()].contains(&Some(node.id)));
    node.is_anonymous() && !is_from_page
}

/// How much one can see of what is between an element and the one that draws it. The elements in a line are not
/// drawn on their own.
fn opacity_between(doc: &BaseDocument, node: &Node, painter: &Node) -> f32 {
    let styles = styles_between(doc, node, painter);
    styles.map(|style| opacity_of(&style)).product()
}

/// The styles of the elements between two others, from the inner one.
fn styles_between<'a>(
    doc: &'a BaseDocument,
    node: &'a Node,
    painter: &'a Node,
) -> impl Iterator<Item = impl Deref<Target = style::servo_arc::Arc<ComputedValues>>> {
    let outer = |node: &&'a Node| doc.get_node(node.layout_parent.get()?);
    let mut painters = std::iter::successors(Some(painter), outer);
    let painter = painters.find(|node| !is_added(doc, node));
    let between = painter.into_iter().flat_map(move |painter| {
        shown_around(doc, node.id).take_while(move |between| between.id != painter.id)
    });
    let styles = between.filter_map(Node::primary_styles);
    styles.filter(|style| !style.clone_display().is_contents())
}

/// What the elements between another one and the one that draws it do to its colors, with all around them.
fn filter_between(doc: &BaseDocument, node: &Node, painter: &Node, around: &Filter) -> Filter {
    let styles: Vec<_> = styles_between(doc, node, painter).collect();
    let outer_first = styles.iter().rev();
    outer_first.fold(around.clone(), |filter, style| filter.within(style))
}

/// Whether an element is a part of a line of text.
fn is_in_line(doc: &BaseDocument, node: &Node) -> bool {
    let is_in_line = |style: &ComputedValues| {
        style.clone_display().outside() == DisplayOutside::Inline
            && style.get_box().position == Position::Static
    };
    let mut styles = node.primary_styles().into_iter();
    !is_added(doc, node) && styles.any(|style| is_in_line(&style))
}

/// Where the box starts that contains an element, or where it would start if the element has a place in the
/// window, and where the element can be seen. It belongs to the drawing of `painter`, but may be laid out inside
/// of something that comes in between and that cuts it off.
fn place_of_child(
    doc: &BaseDocument,
    lifts: &Lifts,
    node: &Node,
    painter: &Node,
    (mut origin, mut clip): (Point, Rect),
) -> (Point, Rect) {
    let mut between = Vec::new();
    let mut outer = node.containing_block();
    while let Some(node) = outer
        .filter(|id| *id != painter.id)
        .and_then(|id| doc.get_node(id))
    {
        between.push(node);
        outer = node.containing_block();
    }
    let lift = lifts.of(node.id);
    for node in between.into_iter().rev() {
        let place = flat_box(node, origin);
        if let Some(style) = node.primary_styles().filter(|_| lift.is_none()) {
            clip = clip_inside(doc, node, &style, place, clip);
        }
        origin = origin_inside(node, place);
    }
    (origin + Vec2::new(0.0, lift.unwrap_or(0.0)), clip)
}

struct Painter<'a> {
    doc: &'a BaseDocument,
    entered: &'a Entered,
    scripted: Option<Scripted<'a>>,
    unfolded: &'a Unfolded,
    ground: Ground,
    grid: Grid,
    /// The element whose background is behind the whole page.
    canvas: Option<NodeId>,
    /// How many cells have colors of their own from gradients and pictures behind the texts.
    shades: usize,
    /// The elements whose gradients and pictures are shown.
    backed: FxHashSet<NodeId>,
    drawn: Drawn<'a>,
    emblems: Vec<Emblem>,
    /// Where the texts end that have been drawn, by their row and the column after them.
    ends: FxHashMap<(i64, i64), End>,
    /// The backgrounds that are only shown in the letters in front of them.
    inks: FxHashMap<NodeId, Ink<'a>>,
    openings: Vec<Opening>,
    prints: Vec<Print>,
    negatives: Negatives,
    /// List markers waiting for the first line of text in their item, which sets their row.
    markers: Vec<ListMarker>,
    actions: Vec<Action>,
    /// The number given to each link and control.
    action_nodes: FxHashMap<NodeId, Id>,
    images: Vec<String>,
    /// Which of them the last description stands for.
    described: Option<(NodeId, Id)>,
    fields: Vec<Field>,
    /// Where videos and sounds can be seen.
    media: media::Places,
    /// The names to write on them at the end, with the row and columns and what is there now.
    media_names: Vec<(&'static str, Range<i64>, i64, Vec<String>)>,
    /// The part of each link and button that can be seen, and how much of that. One can have several.
    boxes: Vec<(NodeId, Rect, f32)>,
    /// Check boxes and the like that pages draw themselves.
    toggles: Toggles,
    /// Links and buttons that show something.
    shown: FxHashSet<NodeId>,
    anchors: HashMap<String, usize>,
    /// Elements whose row has been recorded.
    anchored: FxHashSet<NodeId>,
    rows: Vec<Start>,
    /// Whether what is being drawn is a short text that the page has placed freely.
    is_label: bool,
    /// Whether it is in a box that is drawn where the user is.
    is_lifted: bool,
    /// What leads from where it would be to where it is shown, if it is turned.
    turn: Option<Affine>,
    /// How much can be seen of what is being drawn.
    opacity: f32,
    /// What the elements that it is in do to its colors.
    filter: Filter,
    /// The see-through elements that it is in, from the outermost one.
    groups: Vec<Group>,
    /// The control or the box with a gradient that is around it.
    shell: Option<Shell>,
    /// What the text that is being drawn belongs to.
    piece: Piece,
    /// The element that each piece of text comes from. Nothing for copies of what is somewhere else on the page.
    owners: Vec<Option<NodeId>>,
    /// Whether it is a copy of something else on the page.
    is_copy: bool,
    sliders: Vec<Slider>,
    /// Where the box starts that contains each of these.
    origins: Vec<Point>,
    /// The box of which all is drawn that is in it, also what is out of sight at its sides.
    opened: Option<NodeId>,
    /// The text whose boxes are being drawn, if it has any.
    lines: Option<Rc<Lines>>,
    /// The text that what is being drawn is a part of, such as the button in a sentence.
    beside: Option<Rc<Lines>>,
    panes: Vec<Pane>,
    /// Which one of these it is in.
    pane: Option<usize>,
    stage: Stage,
    /// What to draw, if that is not all.
    part: Option<Piecework>,
}

/// A text with boxes in its lines. What a button in it says belongs to the sentence.
struct Lines {
    piece: Id,
    /// The row that the letters of each line stand on.
    starts: Vec<(i64, LineStart)>,
}

impl Lines {
    fn piece_on(&self, row: i64) -> Option<Piece> {
        let mut lines = self.starts.iter();
        let (_, line) = lines.find(|(other, _)| *other == row)?;
        Some(Piece {
            id: self.piece,
            line: *line,
            half: None,
        })
    }
}

/// Something that is drawn as a whole before it lets through what is behind it.
struct Group {
    opacity: f32,
    /// Which parts of it can be seen, if that is not all of it.
    mask: Option<Mask>,
    /// The shape that cuts off the rest of it.
    shape: Option<Shape>,
    /// How many small pictures there were before it.
    emblems: usize,
}

struct ListMarker {
    text: String,
    col: i64,
    style: Style,
    clip: Rect,
}

impl<'a> Painter<'a> {
    fn new(
        doc: &'a BaseDocument,
        entered: &'a Entered,
        scripted: Option<Scripted<'a>>,
        unfolded: &'a Unfolded,
        ground: Ground,
    ) -> Self {
        Self {
            doc,
            entered,
            scripted,
            unfolded,
            ground,
            grid: Grid::new(ground.cols, 0, ground.color),
            canvas: None,
            shades: 0,
            backed: FxHashSet::default(),
            drawn: Drawn::default(),
            emblems: Vec::new(),
            ends: FxHashMap::default(),
            inks: FxHashMap::default(),
            openings: Vec::new(),
            prints: Vec::new(),
            negatives: Negatives::default(),
            markers: Vec::new(),
            actions: Vec::new(),
            action_nodes: FxHashMap::default(),
            images: Vec::new(),
            described: None,
            fields: Vec::new(),
            media: media::Places::default(),
            media_names: Vec::new(),
            boxes: Vec::new(),
            toggles: Toggles::default(),
            shown: FxHashSet::default(),
            anchors: HashMap::new(),
            anchored: FxHashSet::default(),
            rows: Vec::new(),
            is_label: false,
            is_lifted: false,
            turn: None,
            filter: Filter::default(),
            opacity: 1.0,
            groups: Vec::new(),
            shell: None,
            piece: Piece::default(),
            owners: Vec::new(),
            is_copy: false,
            lines: None,
            beside: None,
            panes: Vec::new(),
            sliders: Vec::new(),
            origins: Vec::new(),
            opened: None,
            pane: None,
            stage: Stage::new(doc, ground.playing),
            part: None,
        }
    }

    /// `origin` is where the box that contains this element starts, in page pixels.
    fn element(&mut self, node: &Node, origin: Point, clip: Rect) {
        let Some(element) = node.element_data() else {
            return;
        };
        let Some(style) = node.primary_styles() else {
            return;
        };
        if self.leaves_out(node, origin, clip) {
            return;
        }
        if let SpecialElementData::CopyOf(cell) = element.special_data {
            if let Some(cell) = self.doc.get_node(cell) {
                self.copy(cell, border_box(node, origin), origin, clip);
            }
            return;
        }
        let hidden_input = tag(node) == "input" && attr(node, "type") == Some("hidden");
        let is_box = matches!(Control::of(node), Some(Control::Check | Control::Radio));
        let is_transparent = opacity_of(&style) == 0.0;
        if style.clone_display().outside() == DisplayOutside::None
            || (is_transparent && !is_box)
            || hidden_input
        {
            if is_transparent {
                self.miss_videos(node, upright_box(self.doc, node, origin), clip);
            }
            return;
        }

        let layout = node.unrounded_layout();
        let around = origin;
        let flat = flat_box(node, origin);
        self.turn = self.turn_of(node, flat);
        let upright = upright_box(self.doc, node, origin);
        let (flat, border_box) = match self.turn {
            Some(turn) => (flat, turn.transform_rect_bbox(flat)),
            None => (upright, upright),
        };
        let (origin, size) = (border_box.origin(), flat.size());
        // What a box cuts off is found at the edge of the box.
        self.anchor(node, cell_row(origin.y.min(clip.y1).max(clip.y0)));
        let visible = style.get_inherited_box().visibility == Visibility::Visible;
        if is_transparent || is_clipped_away(&style, size) {
            if visible {
                let entered = self.entered;
                self.toggles
                    .miss(node, entered, is_transparent, border_box, clip);
            }
            return;
        }
        let (clip, shape) = match self.cut_out(&style, flat, border_box, clip) {
            Some((area, shape)) => (clip.intersect(area), shape),
            None => (clip, None),
        };
        let opacity = opacity_of(&style);
        let is_in_line = is_in_line(self.doc, node);
        let is_masked = visible
            && has_mask(&style)
            && !self.is_idle_mask(node, &style, Edges::new(border_box, layout));
        let icon = is_masked
            .then(|| self.cut_icon(node, &style, Edges::new(border_box, layout), clip))
            .flatten();
        let mask = match is_masked && icon.is_none() {
            true => self.mask(node, &style, Edges::new(border_box, layout), clip),
            false => None,
        };
        // Without its mask, an icon that is cut out of a solid color would show as a block.
        let is_block = is_masked && mask.is_none();
        let mut corners = None;
        // Round corners can make a turned box smaller than what is around it.
        let mut room = clip;
        if visible && !is_block && !node.is_inline_with_only_block_children() {
            let is_whole = !matches!(Control::of(node), Some(Control::Summary) | None);
            let area = if is_whole {
                whole_rows(border_box)
            } else {
                self.shell
                    .as_ref()
                    .and_then(|shell| shell.filled_by(border_box))
                    .unwrap_or(border_box)
            };
            if is_whole || has_picture(&style) {
                self.shell = Some(Shell {
                    place: border_box,
                    area,
                });
            }
            let cover = if is_in_line {
                self.line_around(node, area, clip);
                Cover::Nothing
            } else {
                Cover::All
            };
            self.filter = self.filter.within(&style);
            self.start_group(opacity, mask);
            self.start_cut(shape);
            corners = match self.turn {
                Some(_) => self.turned_box(&style, flat, border_box, clip),
                None => self.corners(&style, area, area),
            };
            let area = self.turn.map_or(area, |_| self.turned_area(border_box));
            if let Some(Cut::Shape(shape)) = &corners {
                room = shape.area();
            }
            let edges = Edges::new(area, layout);
            self.shadows_around(node, &style, area, clip);
            let groups = self.groups.len();
            if color_behind(&style)[3] > 0.0 || has_picture(&style) {
                self.start_cut(corners.clone());
            }
            if !self.is_lost() && !self.thin_box(&style, border_box, clip) {
                self.backdrop(node, &style, edges, clip.intersect(room), cover);
            }
            self.end_groups(groups);
            self.shadows_inside(&style, area, clip);
            self.border_image(node, &style, area, clip);
            self.borders(node, &style, layout, (flat, area), clip);
            self.keep_ink(node, &style, edges);
        } else {
            if is_in_line {
                self.line_around(node, Rect::ZERO, clip);
            }
            self.filter = self.filter.within(&style);
            self.start_group(opacity, None);
            self.start_cut(shape);
            if let Some(icon) = icon {
                self.cut_out_icon(node, icon);
            }
        }
        if visible {
            let (doc, entered) = (self.doc, self.entered);
            self.toggles
                .see(doc, node, entered, &style, border_box, clip);
        }

        // These have nothing else in them, and lose the corners of the area that they are shown in.
        let is_shown_alone = matches!(tag(node), "canvas" | "img")
            || is_picture(node)
            || is_frame(node)
            || is_media(node);
        let is_opened = self.opened == Some(node.id);
        let clip = match is_opened {
            true => clip,
            false => clip_inside(self.doc, node, &style, border_box, clip),
        };
        self.slider(node, around, border_box, clip);
        // There is no room for areas below a box that is drawn alone.
        let is_pane = self.opened.is_none() && self.unfolded.panes.contains(&node.id);
        let cuts_overflow = cuts_overflow(&style) && !is_opened;
        if !is_shown_alone && !is_pane && cuts_overflow && !is_page(self.doc, node) {
            self.start_cut(corners);
        }
        let clip = match cuts_overflow {
            true => clip.intersect(room),
            false => clip,
        };
        let pane = is_pane.then(|| self.open_pane(node, border_box, clip));
        let (scrolled, inside) = match pane.flatten() {
            Some((shift, inside)) => (flat.origin() + shift, inside),
            None if is_opened => (flat.origin(), clip),
            None => (origin_inside(node, flat), clip),
        };
        let content = scrolled
            + Vec2::new(
                (layout.border.left + layout.padding.left).into(),
                (layout.border.top + layout.padding.top).into(),
            );
        self.children(node, Level::Behind, scrolled, inside);

        if !visible && tag(node) == "video" {
            self.miss_video(node, border_box, clip);
        }
        if visible {
            let seen = border_box.intersect(clip);
            if seen.width() >= SMALLEST_ICON && seen.height() >= SMALLEST_ICON {
                let actor = self.actor(node).map(|actor| actor.id);
                let shown = actor.or_else(|| self.stands_for_text(node, &style).then_some(node.id));
                let opacity = self.opacity;
                self.boxes.extend(shown.map(|id| (id, seen, opacity)));
            }
            let inset = layout.border + layout.padding;
            let content_box = Rect::new(
                border_box.x0 + f64::from(inset.left),
                border_box.y0 + f64::from(inset.top),
                border_box.x1 - f64::from(inset.right),
                border_box.y1 - f64::from(inset.bottom),
            );
            let groups = self.groups.len();
            if is_shown_alone {
                self.start_cut(self.corners(&style, border_box, content_box));
            }
            if tag(node) == "canvas" {
                self.drawing(node, content_box, clip, &style);
            } else if is_frame(node) {
                self.frame(node, content_box, clip);
            } else if is_media(node) {
                self.media(node, content_box, clip, &style);
            } else {
                self.image(node, content_box, clip, &style);
            }
            self.end_groups(groups);
            self.control(node, border_box, content_box, clip, &style);
        }
        if matches!(
            Control::of(node),
            Some(Control::Text { .. } | Control::Select | Control::File)
        ) {
            // All that is inside is the space that was reserved for the value.
            return;
        }
        if is_media(node) {
            // What is inside is for browsers that do not know these elements.
            return;
        }
        let waiting = self.markers.len();
        if visible
            && let Some(item) = element.list_item_data.as_deref()
            && let ListItemLayoutPosition::Outside(_) = &item.position
        {
            let text = match &item.marker {
                Marker::Char(c) => c.to_string(),
                Marker::String(text) => text.trim().to_owned(),
            };
            let width: usize = text.chars().map(char_width).sum();
            let col = cell_col(content.x) - width as i64 - 1;
            self.markers.push(ListMarker {
                text,
                col,
                style: self.text_style(&style),
                clip: inside,
            });
        }

        let text = element.inline_layout_data.as_deref();
        let text = text.filter(|_| node.flags.is_inline_root()).map(|text| {
            let mut start = content + Vec2::new(0.0, text.block_offset.into());
            if self.is_label {
                start += self.shift_of_label(&text.layout, &text.text, start, inside);
            }
            let lines = self.text(&text.layout, &text.text, start, node.id, inside);
            // A box that scrolls sideways gets dots of its own, where the user can still scroll.
            if self.unfolded.slider(node.id) != Some(true) {
                self.elide(node, &style, &text.layout, &lines, border_box, inside);
            }
            self.lines = Some(lines.clone());
            (text, start, lines)
        });
        self.children(node, Level::InFront, scrolled, inside);
        if let Some((text, start, lines)) = text {
            let place = (scrolled, inside);
            self.raise_text(&text.layout, &text.text, start, node, &lines, place);
        }
        // An item without text still shows its marker.
        if self.markers.len() > waiting {
            self.start_piece(Some(node.id));
            self.draw_markers(waiting, cell_row(content.y));
        }
    }

    /// Leaves room for an area that scrolls by itself, and makes some below everything else for what is in it.
    /// Tells how much further down that is, and where it can be seen.
    fn open_pane(&mut self, node: &Node, border_box: Rect, clip: Rect) -> Option<(Vec2, Rect)> {
        let border = node.unrounded_layout().border;
        let (cols, rows) = cells(Rect::new(
            border_box.x0 + f64::from(border.left),
            border_box.y0 + f64::from(border.top),
            border_box.x1 - f64::from(border.right),
            border_box.y1 - f64::from(border.bottom),
        ));
        let height = usize::try_from(rows.end - rows.start).ok()?.max(1);
        let top = rows.start;
        let area = self.visible_cells(cols, top..top + height as i64, clip)?;
        let (above, below) = reach(node);
        let above = (above / CELL_H).ceil();
        let length = cell_row(border_box.y0 + below) - top + above as i64;
        let length = usize::try_from(length).unwrap_or(0).max(height);
        if self.panes.len() >= MOST_PANES + self.unfolded.pins.len()
            || self.grid.height() + length >= MAX_ROWS as usize
        {
            return None;
        }
        // Something between the parts keeps the lines apart that are around them.
        let start = self.grid.grow(length + 1) + 1;
        let middle = |range: &Range<usize>| ((range.start + range.end) / 2) as i64;
        let color = self.grid.background(middle(&area.cols), middle(&area.rows));
        let [r, g, b] = color.map(|part| f32::from(part) / 255.0);
        let rows = start..start + length;
        let (across, down) = (area.cols.clone(), rows.start as i64..rows.end as i64);
        let across = across.start as i64..across.end as i64;
        self.grid.fill(across, down, [r, g, b, 1.0]);
        let index = self.panes.len();
        self.grid
            .set_hole(area.cols.clone(), area.rows.clone(), index, color);
        let scroll = (node.scroll_offset().y / CELL_H).round() + above;
        let window = self.doc.viewport().window_size;
        let inside = place_of(&Area {
            cols: area.cols.clone(),
            rows: rows.clone(),
        });
        let scroll = (scroll.max(0.0) as usize).min(length - height);
        if let Some(part) = &mut self.part {
            let first = rows.start + scroll;
            let seen = first.saturating_sub(height / 2).max(rows.start)
                ..(first + height + height / 2).min(rows.end);
            part.open(self.pane, &area.rows, seen);
        }
        self.panes.push(Pane {
            node: node.id,
            outer: self.pane,
            area,
            top,
            rows,
            height,
            scroll,
            is_main: border_box.width() >= f64::from(window.0) / 2.0
                && border_box.height() >= f64::from(window.1) / 2.0,
            name: name_of(node),
            is_moved: false,
            pin: None,
        });
        self.pane = Some(index);
        self.shell = None;
        self.grid.outer_groups = self.groups.len();
        let shift = (start as i64 - top) as f64 * CELL_H + above * CELL_H;
        Some((Vec2::new(-node.scroll_offset().x, shift), inside))
    }

    /// Makes room below everything else for a box that stays in sight. What is behind it stays as it is, because it
    /// can be seen once the box has moved. Tells where the box starts that contains it then, and where it can be
    /// seen.
    fn open_pin(&mut self, node: &Node, origin: Point, clip: Rect) -> Option<(Point, Rect)> {
        let stuck = *self.unfolded.pins.get(&node.id)?;
        if self.opened.is_some() {
            return None;
        }
        let place = border_box(node, origin);
        let (cols, rows) = cells(place);
        let area = self.visible_cells(cols, rows.clone(), clip)?;
        if area.rows.len() as i64 != rows.end - rows.start {
            return None;
        }
        // There can be more above and below it, such as an open menu.
        let everywhere = Rect {
            y0: f64::MIN,
            y1: f64::MAX,
            ..clip
        };
        let (mut top, mut end) = (place.y0, place.y1);
        let lifts = &self.unfolded.lifts;
        look_at(
            self.doc,
            lifts,
            node,
            origin,
            everywhere,
            &mut |it, sight| {
                let part = match sight {
                    Sight::Box { place, clip, .. } if has_color(it) => place.intersect(clip),
                    Sight::Box { .. } => return,
                    Sight::Thing(part) => part,
                };
                if part.area() > 0.0 {
                    (top, end) = (top.min(part.y0), end.max(part.y1));
                }
            },
        );
        let above = (rows.start - cell_row(top)).max(0) + 1;
        let length = usize::try_from(cell_row(end).max(rows.end) - rows.start + above + 1).ok()?;
        if self.grid.height() + length >= MAX_ROWS as usize {
            return None;
        }
        self.anchor(node, rows.start);
        let start = self.grid.grow(length + 1) + 1;
        let middle = |range: &Range<usize>| ((range.start + range.end) / 2) as i64;
        let color = self.grid.background(middle(&area.cols), middle(&area.rows));
        let [r, g, b] = color.map(|part| f32::from(part) / 255.0);
        self.grid.set_clear(start..start + length, color);
        let first = start as i64 + above;
        let across = area.cols.start as i64..area.cols.end as i64;
        let down = first..first + area.rows.len() as i64;
        self.grid.fill(across, down, [r, g, b, 1.0]);
        let index = self.panes.len();
        if let Some(part) = &mut self.part {
            // It can be anywhere on the screen.
            part.open(None, &(0..usize::MAX), start..start + length);
        }
        let in_rows = |length: f64| (length / CELL_H).round().clamp(0.0, MAX_ROWS) as usize;
        self.panes.push(Pane {
            node: node.id,
            outer: self.pane,
            area,
            top: rows.start - above,
            rows: start..start + length,
            height: length,
            scroll: 0,
            is_main: false,
            name: String::new(),
            is_moved: false,
            pin: Some(Pin {
                inset: in_rows(stuck.inset),
                limit: in_rows(stuck.limit),
                above: above as usize,
                can_leave: stuck.can_leave,
            }),
        });
        self.pane = Some(index);
        self.shell = None;
        self.grid.outer_groups = self.groups.len();
        let inside = Rect {
            y0: start as f64 * CELL_H,
            y1: (start + length) as f64 * CELL_H,
            ..clip
        };
        let shift = (first - rows.start) as f64 * CELL_H;
        Some((origin + Vec2::new(0.0, shift), inside))
    }

    /// Makes room for the lines beside areas that scroll by themselves, where these never have a text.
    fn close_panes(&mut self) {
        let panes = self.panes.iter().enumerate();
        for (index, pane) in panes.filter(|(_, pane)| pane.pin.is_none()) {
            let Some(node) = self.doc.get_node(pane.node) else {
                continue;
            };
            let border = node.unrounded_layout().border;
            let Range { start, end } = pane.area.cols;
            for (width, col) in [(border.left, start), (border.right, end - 1)] {
                let mut rows = pane.rows.clone().map(|row| row as i64);
                if width > 0.0 && rows.all(|row| self.grid.is_space(col as i64, row)) {
                    let color = self.grid.background(col as i64, pane.rows.start as i64);
                    self.grid
                        .close_hole(col, pane.area.rows.clone(), index, color);
                }
            }
        }
    }

    /// Draws a cell again. A table in parts has the names of its rows in each of them.
    fn copy(&mut self, cell: &Node, copy: Rect, origin: Point, clip: Rect) {
        let Some(style) = cell.primary_styles() else {
            return;
        };
        let text = text_place(cell).map(|text| text.size() - copy.size());
        if text.is_some_and(|more| more.width > 0.5 || more.height > 0.5) {
            return;
        }
        // The space around what is in the cell can be another one here.
        let place = border_box(cell, origin);
        let more = copy.size() - place.size();
        let across = match style.clone_text_align() {
            TextAlignKeyword::Center | TextAlignKeyword::MozCenter => 0.5,
            TextAlignKeyword::Right | TextAlignKeyword::End | TextAlignKeyword::MozRight => 1.0,
            _ => 0.0,
        };
        let along = match style.get_box().slow_clone_alignment_baseline() {
            AlignmentBaseline::Middle => 0.5,
            _ => 0.0,
        };
        let shift = Vec2::new(more.width * across, more.height * along);
        let clip = clip.intersect(copy);
        self.fill(clip, background_color(&style));
        let around = std::mem::replace(&mut self.is_copy, true);
        self.element(
            cell,
            origin + (copy.origin() - place.origin()) + shift,
            clip,
        );
        self.is_copy = around;
    }

    fn draw_markers(&mut self, from: usize, row: i64) {
        for marker in self.markers.split_off(from.min(self.markers.len())) {
            // It belongs to the text beside it.
            self.letters(&marker.text, marker.col, row, marker.clip, marker.style);
        }
    }

    /// Draws the value of a form control, and makes the control something the user can pick.
    fn control(
        &mut self,
        node: &Node,
        border_box: Rect,
        content: Rect,
        clip: Rect,
        computed: &ComputedValues,
    ) {
        let action = self.own_action(node).filter(|_| tag(node) != "a");
        let control = Control::of(node);
        if action.is_none() && control.is_none() {
            return;
        }
        let mut style = self.text_style(computed);
        let middle = cell_row(border_box.center().y - CELL_H / 2.0);
        let is_field = matches!(
            control,
            Some(Control::Text { .. } | Control::Select | Control::File)
        );
        if is_field {
            let [r, g, b, _] = srgb(&computed.clone_color());
            let area = whole_rows(border_box);
            let groups = self.groups.len();
            self.start_cut(self.corners(computed, area, area));
            self.fill(area.intersect(clip), [r, g, b, FIELD_SHADE]);
            self.end_groups(groups);
        }

        let mut rows = middle..middle + 1;
        if matches!(control, Some(Control::Check | Control::Radio)) {
            let Some(area) = self.box_cells(border_box, clip) else {
                return;
            };
            if let Some(toggle) = Toggle::real(node) {
                self.toggles.marked.insert(node.id);
                self.mark(node, toggle, &area, style);
            }
        } else if is_field {
            if let Some(Control::Text {
                multiline: true, ..
            }) = control
            {
                rows = cell_row(content.y0)..cell_row(content.y1);
            }
            // Padding that is less than a cell wide would only leave a gap at one side.
            let edge = |outer: f64, inner: f64| {
                let is_near = (outer - inner).abs() < CELL_W;
                cell_col(if is_near { outer } else { inner })
            };
            let cols = edge(border_box.x0, content.x0)..edge(border_box.x1, content.x1);
            let Some(area) = self.visible_cells(cols, rows.clone(), clip) else {
                return;
            };
            let lines = self.field_text(node, control, &area, &mut style);
            for (row, line) in area.rows.clone().zip(lines) {
                let line = fit(&line, area.cols.len());
                let (place, row) = (place_of(&area), row as i64);
                let text = line.trim_end();
                self.label(node, text, (area.cols.start as i64, row), place, style);
                // Only what something else has left there has to go. The rest can have round corners.
                for col in area.cols.start + width(text)..area.cols.end {
                    if self.grid.has_text(col as i64, row) {
                        self.label(node, " ", (col as i64, row), place, style);
                    }
                }
            }
            self.fields.extend(self.field(node, control, area));
        }
        if let Some(action) = action {
            let cols = cell_col(border_box.x0)..cell_col(border_box.x1);
            if let Some(Area { cols, rows }) = self.visible_cells(cols, rows, clip) {
                let (cols, rows) = (
                    cols.start as i64..cols.end as i64,
                    rows.start as i64..rows.end as i64,
                );
                self.grid.set_action(cols, rows, action);
            }
        }
    }

    /// The cells of a check box or radio button, which are all in one row.
    fn box_cells(&self, border_box: Rect, clip: Rect) -> Option<Area> {
        let row = cell_row(border_box.center().y - CELL_H / 2.0);
        let start = cell_col(border_box.x0);
        let cols = start..cell_col(border_box.x1).max(start + 1);
        self.visible_cells(cols, row..row + 1, clip)
    }

    /// Draws a check box or radio button.
    fn mark(&mut self, node: &Node, toggle: Toggle, area: &Area, mut style: Style) {
        // Pages do not expect their text color to apply to these, so it may be unreadable.
        let (col, row) = (area.cols.start as i64, area.rows.start as i64);
        style.fg = plain_on(self.grid.background(col, row));
        self.label(node, toggle.mark(), (col, row), place_of(area), style);
        self.toggles.marks.push((area.cols.start, area.rows.start));
    }

    fn field(&self, node: &Node, control: Option<Control>, area: Area) -> Option<Field> {
        let is_menu = control == Some(Control::Select);
        let mut choices = Vec::new();
        if is_menu {
            choices = forms::choices(self.doc, node);
            choices.retain(|choice| forms::is_choosable(self.doc, choice.id));
        }
        Some(Field {
            id: node.id,
            area,
            control: control?,
            is_usable: forms::target(self.doc, node).is_some(),
            text: if matches!(control, Some(Control::Text { .. })) {
                self.entered.text(node)
            } else {
                String::new()
            },
            choices,
            chosen: if is_menu {
                self.entered.chosen(self.doc, node)
            } else {
                Vec::new()
            },
            takes_several: forms::takes_several(node),
            longest: None,
        })
    }

    /// The lines of text to show in a field or menu. A hint about what to enter is made fainter.
    fn field_text(
        &self,
        node: &Node,
        control: Option<Control>,
        area: &Area,
        style: &mut Style,
    ) -> Vec<String> {
        let mut soften = || {
            let [r, g, b] = style.fg.map(|channel| f32::from(channel) / 255.0);
            style.fg = blend([r, g, b, 0.55], style.bg);
        };
        if control == Some(Control::File) {
            let names = match self.entered.files(node) {
                [] => {
                    soften();
                    "No file chosen".into()
                }
                [file] => shorten_middle(&file.name, area.cols.len()),
                several => format!("{} files", several.len()),
            };
            return vec![names];
        }
        let Some(Control::Text { multiline, masked }) = control else {
            let chosen = self.entered.chosen(self.doc, node);
            let labels: Vec<_> = forms::choices(self.doc, node)
                .into_iter()
                .filter(|choice| chosen.contains(&choice.id))
                .map(|choice| choice.label)
                .collect();
            let space = area.cols.len().saturating_sub(2);
            return vec![format!("{} ▾", fit(&labels.join(", "), space))];
        };
        let mut text = self.entered.text(node);
        if text.is_empty() {
            soften();
            text = attr(node, "placeholder")
                .or(expected_format(node))
                .unwrap_or_default()
                .to_owned();
        } else if masked {
            text = mask(&text);
        }
        if multiline {
            let lines = wrap(&text, area.cols.len());
            lines
                .into_iter()
                .map(|line| text[line].to_owned())
                .collect()
        } else {
            vec![text]
        }
    }

    /// The cells of an area that can be seen, unless there are none.
    fn visible_cells(&self, cols: Range<i64>, rows: Range<i64>, clip: Rect) -> Option<Area> {
        let within = |range: Range<i64>, low: i64, high: i64, end: usize| {
            let start = range.start.max(low).clamp(0, end as i64) as usize;
            let end = range.end.min(high).clamp(0, end as i64) as usize;
            (start < end).then_some(start..end)
        };
        Some(Area {
            cols: within(cols, cell_col(clip.x0), cell_col(clip.x1), self.grid.cols)?,
            rows: within(
                rows,
                cell_row(clip.y0),
                cell_row(clip.y1),
                self.grid.height(),
            )?,
        })
    }

    /// Draws what belongs to the drawing of an element on one of the levels.
    fn children(&mut self, node: &Node, level: Level, origin: Point, clip: Rect) {
        let lifts = &self.unfolded.lifts;
        each_child(self.doc, lifts, node, level, |child| {
            let (origin, clip) = place_of_child(self.doc, lifts, child, node, (origin, clip));
            self.child(child, node, origin, clip);
        });
    }

    /// Draws an element that belongs to the drawing of `painter`.
    fn child(&mut self, node: &Node, painter: &Node, origin: Point, clip: Rect) {
        let opacity = opacity_between(self.doc, node, painter);
        if opacity == 0.0 {
            let is_box = matches!(Control::of(node), Some(Control::Check | Control::Radio));
            let is_visible = |style: &ComputedValues| {
                style.get_inherited_box().visibility == Visibility::Visible
            };
            if is_box && node.primary_styles().is_some_and(|it| is_visible(&it)) {
                let entered = self.entered;
                self.toggles
                    .miss(node, entered, true, border_box(node, origin), clip);
            }
            return;
        }
        let around = (self.is_label, self.is_lifted, self.shell, self.turn);
        let outer = (self.pane, self.grid.outer_groups);
        let seen = self.part.as_ref().map(|part| part.seen.clone());
        let (lines, beside) = (self.lines.take(), self.beside.take());
        let filter = self.filter.clone();
        let groups = self.groups.len();
        self.is_label = self.is_label(node);
        self.is_lifted |= self.unfolded.lifts.of(node.id).is_some();
        if is_in_line(self.doc, node) {
            self.beside.clone_from(&lines);
        } else {
            self.filter = filter_between(self.doc, node, painter, &filter);
            self.start_group(opacity, None);
        }
        let layer = self.grid.layer;
        if node.position() != Position::Static {
            self.grid.layer = Some(self.panes.len() as u16);
        }
        let own = self.open_pin(node, origin, clip);
        let (origin, clip) = own.unwrap_or((origin, clip));
        let has_video = self.stage.enter(node.id);
        self.element(node, origin, clip);
        (self.lines, self.beside) = (lines, beside);
        self.end_groups(groups);
        if has_video {
            self.raise_video(node, origin, clip);
        }
        self.grid.layer = layer;
        (self.pane, self.grid.outer_groups) = outer;
        if let Some((part, seen)) = self.part.as_mut().zip(seen) {
            part.seen = seen;
        }
        self.filter = filter;
        (self.is_label, self.is_lifted, self.shell, self.turn) = around;
    }

    /// Starts to draw something of which only a part can be seen.
    fn start_group(&mut self, opacity: f32, mask: Option<Mask>) {
        if opacity < 1.0 || mask.is_some() {
            self.grid.start_group();
            self.opacity *= opacity;
            self.groups.push(Group {
                opacity,
                mask,
                shape: None,
                emblems: self.emblems.len(),
            });
        }
    }

    /// The round corners of a box, or of something inside of it.
    fn corners(&self, style: &ComputedValues, border_box: Rect, area: Rect) -> Option<Cut> {
        // Without colors, nobody could make out what they are.
        let has_colors = self.ground.has_backdrops;
        has_colors
            .then(|| Corners::within(style, border_box, area, cells))
            .flatten()
            .map(Cut::Corners)
    }

    /// Starts to draw something that loses its corners or more, if there is anything to lose.
    fn start_cut(&mut self, cut: Option<Cut>) {
        if let Some(cut) = cut {
            self.grid.start_cut(cut.clone());
            self.groups.push(Group {
                opacity: 1.0,
                mask: None,
                shape: match cut {
                    Cut::Shape(shape) => Some(shape),
                    Cut::Corners(_) => None,
                },
                emblems: self.emblems.len(),
            });
        }
    }

    /// Ends all groups except for the first ones.
    fn end_groups(&mut self, first: usize) {
        for group in self.groups.split_off(first).into_iter().rev() {
            let mask = group.mask.as_ref();
            let in_mask = |col, row| mask.map_or(1.0, |mask| mask.opacity(col, row));
            for emblem in &mut self.emblems[group.emblems..] {
                emblem.fade(&self.grid, |col, row| group.opacity * in_mask(col, row));
            }
            if let Some((cols, rows)) = mask.and_then(Mask::emblem) {
                let area = Area { cols, rows };
                self.emblems.push(Emblem::of_mask(&area, &self.grid));
            }
            self.grid.end_group(group.opacity, mask);
        }
        self.opacity = self.groups.iter().map(|group| group.opacity).product();
    }

    /// Whether an element is a short text that the page has placed freely, or part of one.
    fn is_label(&self, node: &Node) -> bool {
        let Some(style) = node.primary_styles() else {
            return false;
        };
        let is_placed = style.get_box().position.is_absolutely_positioned();
        let is_only_text = node.flags.is_inline_root()
            || node
                .layout_children
                .borrow()
                .as_ref()
                .is_some_and(|children| children.len() == 1);
        let size = node.unrounded_layout().size;
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let is_small = width <= LARGEST_LABEL.0 * CELL_W && height <= LARGEST_LABEL.1 * CELL_H;
        // What has a background can be told apart from the text beside it, and must not leave it.
        let is_bare = background_color(&style)[3] == 0.0;
        (is_placed || self.is_label) && is_only_text && is_small && is_bare
    }

    /// How far to move a label so that it does not cover other text. Letters are wider here than in
    /// the small print that pages expect, so the labels on maps and drawings often do not fit.
    fn shift_of_label(
        &self,
        layout: &Layout<TextBrush>,
        text: &str,
        origin: Point,
        clip: Rect,
    ) -> Vec2 {
        let mut letters = Vec::new();
        let everywhere = Rect::new(f64::MIN, f64::MIN, f64::MAX, f64::MAX);
        each_run(layout, text, origin, |stretch| {
            for row in stretch.rows() {
                for (col, c) in stretch.letters(row, everywhere) {
                    if !c.is_whitespace() && char_width(c) > 0 {
                        letters.push((col..col + char_width(c) as i64 * stretch.size, row));
                    }
                }
            }
        });
        let (left, right) = (cell_col(clip.x0), cell_col(clip.x1));
        let (top, bottom) = (cell_row(clip.y0), cell_row(clip.y1));
        let (right, bottom) = (
            right.min(self.grid.cols as i64),
            bottom.min(self.grid.height() as i64),
        );
        let (left, top) = (left.max(0), top.max(0));
        let is_inside = |(cols, rows): (i64, i64)| {
            letters.iter().all(|(letter, row)| {
                letter.start + cols >= left
                    && letter.end + cols <= right
                    && (top..bottom).contains(&(row + rows))
            })
        };
        // `gap` is how many cells have to be free beside each letter.
        let is_free = |(cols, rows): (i64, i64), gap: i64| {
            letters.iter().all(|(letter, row)| {
                let mut around = letter.start + cols - gap..letter.end + cols + gap;
                around.all(|col| !self.grid.has_text(col, row + rows))
            })
        };
        // What cannot be seen completely may be hidden on purpose.
        if !is_inside((0, 0)) || is_free((0, 0), 1) {
            return Vec2::ZERO;
        }
        let (across, down) = LABEL_REACH;
        let mut shifts: Vec<_> = (-down..=down)
            .flat_map(|rows| (-across..=across).map(move |cols| (cols, rows)))
            .collect();
        // A row is as high as two cells are wide. What a label belongs to is often on its left.
        shifts.sort_by_key(|(cols, rows)| (cols * cols + 4 * rows * rows, *rows != 0, *cols < 0));
        let nearest = |gap| {
            let mut shifts = shifts.iter();
            shifts.find(|shift| is_inside(**shift) && is_free(**shift, gap))
        };
        let (cols, rows) = nearest(1).or_else(|| nearest(0)).copied().unwrap_or((0, 0));
        Vec2::new(cols as f64 * CELL_W, rows as f64 * CELL_H)
    }

    fn text(
        &mut self,
        layout: &Layout<TextBrush>,
        text: &str,
        origin: Point,
        inline_root: NodeId,
        clip: Rect,
    ) -> Rc<Lines> {
        let rows = layout.lines().map(|line| {
            let depth = depth_of(size_of_line(&line), 1);
            cell_row(origin.y + f64::from(line.metrics().baseline) - depth)
        });
        let mut starts: Vec<_> = rows.zip(line_starts(layout, text)).collect();
        // If it has several lines, it is not a part of any sentence.
        let beside = match &starts[..] {
            [(row, _)] => self.beside.as_ref().and_then(|it| it.piece_on(*row)),
            _ => None,
        };
        if let Some(piece) = beside {
            self.piece = piece;
            starts[0].1 = piece.line;
        } else {
            self.start_piece(Some(inline_root));
        }
        let starts = Rc::new(Lines {
            piece: self.piece.id,
            starts,
        });
        let mut bits = Vec::new();
        each_item(layout, text, origin, |item| {
            let stretch = match item {
                LineItem::Text(stretch) => stretch,
                LineItem::Box(inside) => return self.expect_text_in(&inside, origin),
            };
            self.piece.line = starts.starts[stretch.line].1;
            let (stretch, clip) = self.set_apart(stretch, clip, true);
            self.stretch(&stretch, inline_root, clip);
            if stretch.node != inline_root {
                let (cols, rows) = cells(stretch.area());
                bits.push(Bit {
                    node: stretch.node,
                    line: stretch.line,
                    rows,
                    cols,
                });
            }
        });
        if !bits.is_empty() {
            self.pieces(&bits, layout, inline_root, clip);
        }
        starts
    }

    /// Pages often have only a few pixels between two words, such as an icon or a label and what it belongs to. That
    /// can round to nothing here, so the second word moves on by one column. What follows it in the same row moves as
    /// well, until there is a larger space.
    fn set_apart<'s, 't>(
        &mut self,
        stretch: &Stretch<'s, 't>,
        clip: Rect,
        is_drawn: bool,
    ) -> (Stretch<'s, 't>, Rect) {
        /// Words with less space between them belong together.
        const LEAST_SPACE: f64 = 2.0;
        /// How many columns a text can move. It would leave its box otherwise.
        const FARTHEST: i64 = 3;
        let Some((first, last)) = stretch.outermost() else {
            return (*stretch, clip);
        };
        // A text can also have no size at all.
        if stretch.size > 1 || stretch.width < 1.0 || self.turn.is_some() || self.is_label {
            return (*stretch, clip);
        }
        let row = stretch.rows().start;
        let start = cell_col(stretch.left);
        let needed = (0..=FARTHEST).rev().find_map(|moved| {
            let end = self.ends.get(&(row, start + moved))?;
            let space = stretch.left - end.x;
            let is_beside = (-0.5..2.0 * CELL_W).contains(&space)
                // Something can have covered it.
                && (!end.is_seen || self.grid.has_text(start + moved - 1, row));
            let are_words = end.is_word && first.is_alphanumeric();
            let is_apart = space >= LEAST_SPACE && are_words && moved < FARTHEST;
            is_beside.then_some((moved, i64::from(is_apart)))
        });
        let (moved, space) = needed.unwrap_or_default();
        let letters = stretch.letters(row, Rect::new(f64::MIN, f64::MIN, f64::MAX, f64::MAX));
        let end = letters.last().map(|(col, c)| col + room_for(c) as i64);
        let (end, room) = (end.unwrap_or(start), self.end_of_row(row, clip));
        // The last letter is worth more than the space.
        let is_full = end + moved <= room && end + moved + space > room;
        let moved = moved + if is_full { 0 } else { space };
        let space = moved as f64 * CELL_W;
        let right = stretch.left + stretch.width;
        let is_whole = right <= clip.x1 + 0.5;
        let clip = Rect {
            x1: clip.x1 + if is_whole { space } else { 0.0 },
            ..clip
        };
        let last_cell = end + moved - 1;
        let end_of_text = End {
            x: right,
            is_word: last.is_alphanumeric(),
            is_seen: is_drawn
                && !last.is_whitespace()
                && last_cell < self.grid.cols as i64
                && (clip.x0..clip.x1).contains(&((last_cell as f64 + 0.5) * CELL_W)),
        };
        self.ends.insert((row, end + moved), end_of_text);
        let stretch = Stretch {
            left: stretch.left + space,
            ..*stretch
        };
        (stretch, clip)
    }

    /// The column after the last one that a text with this `clip` can be in. Boxes with their original width go on beyond
    /// what is shown of them.
    fn end_of_row(&self, row: i64, clip: Rect) -> i64 {
        let mut wide = self.sliders.iter().rev().filter(|slider| slider.last > 0);
        let around = wide.find(|Slider { area, .. }| {
            let (cols, _) = cells(clip);
            usize::try_from(row).is_ok_and(|row| area.rows.contains(&row))
                && usize::try_from(cols.start).is_ok_and(|col| area.cols.contains(&col))
        });
        let room = around.map_or(self.grid.cols, |slider| {
            slider.area.cols.end + slider.last - slider.col
        });
        room as i64
    }

    /// Finds out where the text in a box ends that is in a line, if it is a single line itself. What comes after it is
    /// drawn first.
    fn expect_text_in(&mut self, inside: &PositionedInlineBox, origin: Point) {
        let id = NodeId::from_u64(inside.id);
        let Some(mut node) = self.doc.get_node(id) else {
            return;
        };
        let layout = node.unrounded_layout();
        let start = origin + Vec2::new(inside.x.into(), inside.y.into());
        let mut start = start + Vec2::new(layout.margin.left.into(), layout.margin.top.into());
        while !node.flags.is_inline_root() {
            let children = node.layout_children.borrow();
            let only = match children.as_deref() {
                Some([only]) => self.doc.get_node(*only),
                _ => None,
            };
            let Some(only) = only else {
                return;
            };
            drop(children);
            node = only;
            let place = node.unrounded_layout().location;
            start += Vec2::new(place.x.into(), place.y.into());
        }
        let layout = node.unrounded_layout();
        let inset = layout.border + layout.padding;
        start += Vec2::new(inset.left.into(), inset.top.into());
        let text = (node.element_data()).and_then(|element| element.inline_layout_data.as_deref());
        if let Some(text) = text.filter(|text| text.layout.len() == 1) {
            start.y += f64::from(text.block_offset);
            each_run(&text.layout, &text.text, start, |stretch| {
                self.set_apart(stretch, Rect::ZERO, false);
            });
        }
    }

    /// Ends the lines of an element with `…` that do not fit into it, if the page wants that.
    fn elide(
        &mut self,
        node: &Node,
        style: &ComputedValues,
        text: &Layout<TextBrush>,
        lines: &Lines,
        border_box: Rect,
        clip: Rect,
    ) {
        let wanted = &style.get_text().text_overflow.second;
        let is_cut = !matches!(style.get_box().overflow_x, Overflow::Visible);
        let is_wanted = !matches!(wanted, TextOverflowSide::Clip) && is_cut;
        if !is_wanted || self.turn.is_some() || text.is_rtl() {
            return;
        }
        let layout = node.unrounded_layout();
        let inset = layout.border + layout.padding;
        let start = border_box.x0 + f64::from(inset.left);
        let end = border_box.x1 - f64::from(inset.right);
        let left = node.scroll_offset().x;
        for ((row, _), line) in lines.starts.iter().zip(text.lines()) {
            let metrics = line.metrics();
            let width = f64::from(metrics.offset + metrics.advance - metrics.hanging_advance);
            let is_seen = *row >= cell_row(clip.y0) && *row < cell_row(clip.y1);
            if is_seen && start - left + width > end + CELL_W / 2.0 {
                let cols = cell_col(start.max(clip.x0))..cell_col(end.min(clip.x1));
                self.grid.elide(*row, cols, cell_col(clip.x1));
            }
        }
    }

    /// Draws the texts of an element again that it has placed in front of the boxes in it, where one of those
    /// has covered them. They have been drawn with the other texts.
    fn raise_text(
        &mut self,
        layout: &Layout<TextBrush>,
        text: &str,
        origin: Point,
        inline_root: &Node,
        lines: &Lines,
        (box_origin, clip): (Point, Rect),
    ) {
        let doc = self.doc;
        let mut boxes = Vec::new();
        let lifts = &self.unfolded.lifts;
        each_child(doc, lifts, inline_root, Level::InFront, |child| {
            if let Some(height) = height_in(doc, child, inline_root) {
                let place = (box_origin, Rect::ZERO);
                let (origin, _) = place_of_child(doc, lifts, child, inline_root, place);
                boxes.push((height, border_box(child, origin)));
            }
        });
        if boxes.is_empty() {
            return;
        }
        each_run(layout, text, origin, |stretch| {
            let node = doc.get_node(stretch.node);
            let Some(height) = node.and_then(|node| height_in(doc, node, inline_root)) else {
                return;
            };
            let area = stretch.area();
            let is_below = |(other, place): &(Height, Rect)| {
                *other > height && !place.intersect(area).is_zero_area()
            };
            let mut clusters = stretch.clusters.iter();
            let shows = clusters.any(|(text, _)| !text.trim().is_empty());
            if !shows || boxes.iter().any(is_below) {
                return;
            }
            let (stretch, clip) = self.set_apart(stretch, clip, true);
            if !self.is_over_text(&stretch, clip) {
                self.piece = Piece {
                    id: lines.piece,
                    line: lines.starts[stretch.line].1,
                    half: None,
                };
                self.stretch(&stretch, inline_root.id, clip);
            }
        });
    }

    /// Whether a part of a text is on top of another text.
    fn is_over_text(&self, stretch: &Stretch<'_, '_>, clip: Rect) -> bool {
        stretch.rows().any(|row| {
            let mut letters = stretch.letters(row, clip);
            letters.any(|(col, _)| self.grid.has_text(col, row))
        })
    }

    fn stretch(&mut self, stretch: &Stretch<'_, '_>, inline_root: NodeId, clip: Rect) {
        let node_id = stretch.node;
        let Some(node) = self.doc.get_node(node_id) else {
            return;
        };
        let Some(computed) = node.primary_styles() else {
            return;
        };
        if computed.get_inherited_box().visibility != Visibility::Visible
            || computed.get_font().font_size.used_size().px() == 0.0
        {
            return;
        }

        let line = self.doc.get_node(inline_root);
        let is_part = node_id != inline_root;
        let opacity = opacity_of(&computed);
        if is_part
            && (opacity == 0.0
                || line.is_some_and(|line| opacity_between(self.doc, node, line) == 0.0))
        {
            return;
        }

        let (area, rows) = (stretch.area(), stretch.rows());
        self.draw_markers(0, rows.end - 1);

        let groups = self.groups.len();
        let filter = self.filter.clone();
        if is_part {
            self.line_around(node, area, clip);
            self.filter = self.filter.within(&computed);
            self.start_group(opacity, None);
            self.backdrop(node, &computed, Edges::plain(area), clip, Cover::All);
        }

        self.anchor(node, rows.start);
        let actor = self.actor(node);
        let action = actor.and_then(|actor| self.own_action(actor));
        let mut style = self.text_style(&computed);
        let decoration = self.decoration(node_id, inline_root);
        style.underline = decoration.contains(TextDecorationLine::UNDERLINE);
        style.strike = decoration.contains(TextDecorationLine::LINE_THROUGH);

        let mut color = letter_color(&computed);
        // Nothing for an element that has no box of its own, such as one in a line.
        let mut own_ink = None;
        let source = self.source_of_ink(node, color).map(|source| source.id);
        if let Some(source) = source.filter(|id| !self.inks.contains_key(id))
            && let Some(source) = self.doc.get_node(source)
            && let Some(style) = source.primary_styles()
        {
            own_ink = self.ink(source, &style, Edges::plain(area));
        }
        let has_ink = own_ink.is_some() || source.is_some_and(|id| self.inks.contains_key(&id));
        if color[3] == 0.0 && !has_ink {
            // It can be see-through only in browsers that would show a background in it.
            color = srgb(&computed.clone_color());
        }
        // What the page has in mind, and what that looks like in the end.
        let (plain, color) = (color, self.filter.color(color));
        let is_description = is_described(node);
        // Such as a second copy of a label.
        let is_over_text = color[3] == 0.0 && self.is_over_text(stretch, clip);
        // The picture shows what a hidden text is about, even if only a part of the text is on it.
        let is_on_picture = color[3] == 0.0
            && !has_ink
            && rows.clone().any(|row| {
                let mut letters = stretch.letters(row, clip);
                letters.any(|(col, _)| self.grid.behind(col, row).0.is_picture())
            });
        if color[3] > 0.0 && !has_ink && !self.prints.is_empty() {
            self.veil(stretch, clip, color);
        }
        let (mut shows, mut below) = (false, None);
        let mut icons = Vec::new();
        let letters = rows.clone().flat_map(|row| {
            let letters = stretch.letters(row, clip);
            letters.map(move |(col, c)| (row, col, c))
        });
        for (row, col, mut c) in letters {
            self.piece.half = match row == rows.start {
                _ if stretch.size == 1 => None,
                true => Some(Half::Upper),
                false => Some(Half::Lower),
            };
            let (behind, under) = self.grid.behind(col, row);
            let ink = source
                .and_then(|id| self.inks.get(&id))
                .or(own_ink.as_ref());
            if let Some(ink) = ink {
                style.fg = self.filter.rgb(ink.at(col, row, under));
            } else if below.replace((behind, under)) != Some((behind, under)) {
                style.fg = blend(color, under);
                if !behind.is_picture()
                    && !is_readable(style.fg, under)
                    && (is_description || self.is_meant_to_be_seen(node, plain))
                {
                    style.fg = plain_on(under);
                }
            }
            if let Some(icon) = self.doc.icon(c) {
                if row == rows.start {
                    let color = match has_ink {
                        true => style.fg.map(|part| f32::from(part) / 255.0),
                        false => [plain[0], plain[1], plain[2]],
                    };
                    let alpha = if has_ink { 1.0 } else { plain[3] };
                    let size = (room_for(c) as i64 * stretch.size, stretch.size);
                    icons.push((icon, [color[0], color[1], color[2], alpha], (col, size)));
                }
                continue;
            }
            if color[3] == 0.0 && !has_ink {
                if is_on_picture && char_width(c) == 1 {
                    c = ' ';
                } else if style.fg == under && is_over_text {
                    continue;
                }
            }
            shows |= !c.is_whitespace() && char_width(c) > 0;
            self.write(col, row, c, style, action);
        }
        self.piece.half = None;
        for (icon, color, (col, (width, height))) in icons {
            let (cols, rows) = (col..col + width, rows.start..rows.start + height);
            if self.letter_icon(node, &icon, color, (&cols, &rows))
                && let Some(action) = action
            {
                self.grid.set_action(cols, rows, action);
            }
        }
        if let Some(actor) = actor.filter(|_| shows) {
            self.shown.insert(actor.id);
        }
        if is_description && let Some(image) = self.described_image(node) {
            let (cols, rows) = cells(area.intersect(clip));
            self.grid.set_image(cols, rows, image);
        }
        self.end_groups(groups);
        self.filter = filter;
    }

    /// Makes a text readable that is on a picture of the terminal.
    fn veil(&mut self, stretch: &Stretch<'_, '_>, clip: Rect, color: [f32; 4]) {
        let rows = stretch.rows();
        let letters = rows.clone().flat_map(|row| stretch.letters(row, clip));
        let letters = letters.filter(|(_, c)| !c.is_whitespace());
        let ends = letters.map(|(col, c)| (col, col + char_width(c) as i64 * stretch.size));
        let cols = ends.reduce(|all, new| (all.0.min(new.0), all.1.max(new.1)));
        if let Some((start, end)) = cols {
            self.grid.veil(start..end, rows, color);
        }
    }

    /// The picture that a description stands for. The user can still try to open it.
    fn described_image(&mut self, node: &Node) -> Option<Id> {
        if let Some((_, image)) = self.described.filter(|(id, _)| *id == node.id) {
            return Some(image);
        }
        let image = self.images.len() as Id;
        self.images.push(largest_source(self.doc, node)?);
        self.described = Some((node.id, image));
        Some(image)
    }

    /// Draws text that an element shows without having it as text, such as the description of a picture.
    fn label(&mut self, node: &Node, text: &str, (col, row): (i64, i64), clip: Rect, style: Style) {
        match self.beside.as_ref().and_then(|it| it.piece_on(row)) {
            Some(piece) => self.piece = piece,
            None => self.start_piece(Some(node.id)),
        }
        self.letters(text, col, row, clip, style);
    }

    /// Draws text that Blitz's layout has no cell positions for, such as list markers.
    fn letters(&mut self, text: &str, mut col: i64, row: i64, clip: Rect, style: Style) {
        for c in text.chars() {
            let (x, y) = ((col as f64 + 0.5) * CELL_W, (row as f64 + 0.5) * CELL_H);
            if contains(clip, x, y) {
                self.write(col, row, c, style, None);
            }
            col += char_width(c) as i64;
        }
    }

    /// Makes the text that is drawn next belong together. It comes from the given element, if from any.
    fn start_piece(&mut self, owner: Option<NodeId>) {
        self.owners.push(owner.filter(|_| !self.is_copy));
        self.piece = Piece {
            id: self.owners.len() as Id,
            ..Piece::default()
        };
    }

    fn image(&mut self, node: &Node, content: Rect, clip: Rect, computed: &ComputedValues) {
        let Some(element) = node.element_data() else {
            return;
        };
        let data = element.shown_image();
        if tag(node) == "img"
            && data.is_none()
            && let Some(actor) = self.actor(node)
        {
            // Wait for the image before deciding that there is nothing to see.
            self.shown.insert(actor.id);
        }
        if tag(node) == "img" || data.is_some() {
            // Only until it is drawn. Pages also load an empty picture first.
            self.miss_picture(content.intersect(clip));
        }
        if is_described(node) {
            return;
        }
        let natural = match data {
            Some(ImageData::Raster(image)) => Size::new(image.width.into(), image.height.into()),
            Some(ImageData::Svg(svg)) => natural_size(svg),
            // An image that is missing still shows where it belongs.
            _ if tag(node) == "img" => content.size(),
            _ => return,
        };
        if content.is_zero_area() || natural.is_zero_area() {
            return;
        }
        let size = natural / f64::from(self.doc.image_density(node.id));
        let view = fit_object(computed.clone_object_fit(), content, size);
        let svg = match data {
            Some(ImageData::Svg(svg)) => Some(self.vector(node, svg, view)),
            _ => None,
        };
        let (natural, whole) = match &svg {
            Some((svg, whole)) => (natural_size(svg), *whole),
            None => (natural, view),
        };
        let shown = whole.intersect(view).intersect(content);
        let described = element.shown_content().map(|it| it.description.as_deref());
        let alt = described.unwrap_or_else(|| attr(node, "alt"));
        let alt = alt.unwrap_or_default();
        let alt_style = self.text_style(computed);
        let scale = Vec2::new(
            natural.width / whole.width(),
            natural.height / whole.height(),
        );
        let labels = svg
            .as_ref()
            .map(|(svg, _)| vector::labels(&svg.tree, scale));
        let labels = labels.unwrap_or_default();
        let (cols, rows) = cells(shown);
        // Blocks this small would only be a smudge. Their description may say it better.
        let is_small = is_smudge(&cols, &rows) && labels.is_empty();
        let has_room = !rows.is_empty() && width(alt) as i64 <= cols.end - cols.start;
        let is_said = is_small && has_room && !alt.trim().is_empty();
        let icon = (labels.is_empty() && !is_said)
            .then(|| self.place_icon(natural, whole, shown, clip))
            .flatten();
        let (whole, shown, clip) = match icon {
            Some((whole, shown)) => (whole, shown, shown),
            None => (whole, shown, clip),
        };
        let (cols, rows) = cells(shown);
        let (visible_cols, visible_rows) = cells(shown.intersect(clip));
        if visible_cols.is_empty() || visible_rows.is_empty() {
            return;
        }
        if is_small && icon.is_none() {
            if has_room {
                self.label(node, alt, (cols.start, rows.start), clip, alt_style);
            }
        } else {
            let texts = drawing::place(&labels, natural, whole, &cols, &rows);
            let picture = match (data, &svg) {
                (Some(ImageData::Raster(image)), _) => {
                    let source = Source::Raster(image.clone());
                    Some((Picture::from_raster(image), source))
                }
                (_, Some((svg, _))) => {
                    let picture = Picture::from_svg(svg, whole.width(), whole.height());
                    picture.map(|picture| (picture, Source::Vector(svg.clone())))
                }
                _ => None,
            };
            if let Some((picture, source)) = picture {
                if icon.is_some()
                    && let Some(actor) = self.actor(node)
                {
                    self.shown.insert(actor.id);
                }
                self.image_with(&picture, source, &texts, (whole, shown, clip), false);
                self.texts(node, texts, shown.intersect(clip), computed);
            } else {
                self.fill(shown.intersect(clip), IMAGE_COLOR);
                let place = (cols.start, rows.start);
                self.label(node, alt, place, shown.intersect(clip), alt_style);
            }
            if let Some(source) = largest_source(self.doc, node).filter(|_| !is_small) {
                let id = self.images.len() as Id;
                self.images.push(source);
                self.grid
                    .set_image(visible_cols.clone(), visible_rows.clone(), id);
            }
        }
        if let Some(action) = self.action_of(node) {
            self.grid.set_action(visible_cols, visible_rows, action);
        }
    }

    /// Where a small picture goes if the terminal can draw it itself: all of it, and the cells that it is in. The
    /// difference between these and its real size would change its shape a lot, so some of their room stays empty.
    pub(crate) fn place_icon(
        &self,
        natural: Size,
        whole: Rect,
        shown: Rect,
        clip: Rect,
    ) -> Option<(Rect, Rect)> {
        /// Larger pictures are close enough to their shape, and they have no edge around them.
        const LARGEST: (i64, i64) = (6, 3);
        if !self.ground.has_prints {
            return None;
        }
        let (cols, rows) = cells_of_icon(shown)?;
        if cols.end - cols.start > LARGEST.0 && rows.end - rows.start > 1
            || rows.end - rows.start > LARGEST.1
        {
            return None;
        }
        let room = clip.inflate(1.0, 1.0);
        let is_free = |row| !cols.clone().any(|col| self.grid.has_text(col, row));
        if room.union(shown) != room || !rows.clone().all(is_free) {
            return None;
        }
        let area = Rect::new(
            cols.start as f64 * CELL_W,
            rows.start as f64 * CELL_H,
            cols.end as f64 * CELL_W,
            rows.end as f64 * CELL_H,
        );
        let (mut across, mut down) = (area.width() / shown.width(), area.height() / shown.height());
        // Round corners are those of the cells.
        if self.grid.cuts((cols.start, rows.start)).is_empty() {
            // The layout has rounded its height to whole rows.
            let height = whole.width() * natural.height / natural.width;
            let is_rounded = (height - whole.height()).abs() <= CELL_H / 2.0;
            let change = if is_rounded {
                height / whole.height()
            } else {
                1.0
            };
            across = across.min(down / change);
            down = across * change;
        }
        let away = whole.origin() - shown.center();
        let corner = area.center() + Vec2::new(away.x * across, away.y * down);
        let size = Size::new(whole.width() * across, whole.height() * down);
        Some((Rect::from_origin_size(corner, size), area))
    }

    /// The cells for the part of a row of small pictures that is shown, if the terminal can draw it itself.
    pub(crate) fn place_row(&self, shown: Rect, clip: Rect) -> Option<Rect> {
        let shown = shown.intersect(clip);
        let (cols, mut rows) = cells(shown);
        if rows.is_empty() {
            rows = cells_of_icon(shown)?.1;
        }
        let is_free = |row| !cols.clone().any(|col| self.grid.has_text(col, row));
        let is_placed = !cols.is_empty() && rows.clone().all(is_free);
        is_placed.then(|| {
            Rect::new(
                cols.start as f64 * CELL_W,
                rows.start as f64 * CELL_H,
                cols.end as f64 * CELL_W,
                rows.end as f64 * CELL_H,
            )
        })
    }

    /// Draws an icon that is a letter in a font of the page, and tells whether there is anything to see.
    fn letter_icon(
        &mut self,
        node: &Node,
        icon: &Icon,
        color: [f32; 4],
        (cols, rows): (&Range<i64>, &Range<i64>),
    ) -> bool {
        /// How much larger than its place it is drawn to find out what it looks like.
        const SHARPNESS: f64 = 3.0;
        let area = Rect::new(
            cols.start as f64 * CELL_W,
            rows.start as f64 * CELL_H,
            cols.end as f64 * CELL_W,
            rows.end as f64 * CELL_H,
        );
        let is_free = |row| !cols.clone().any(|col| self.grid.has_text(col, row));
        if !self.ground.has_prints || !rows.clone().all(is_free) {
            return false;
        }
        let [_, _, width, height] = icon.area.map(f64::from);
        let scale = (area.width() / width).min(area.height() / height);
        let whole = Rect::from_center_size(area.center(), (width * scale, height * scale));
        let size = whole.size() * SHARPNESS;
        let draw = |color| {
            let svg = glyphs::picture(icon, color)?;
            Some((Picture::from_svg(&svg, size.width, size.height)?, svg))
        };
        let Some((picture, svg)) = draw(color) else {
            return false;
        };
        self.grid.even_out(cols.clone(), rows.clone());
        let (_, under) = self.grid.behind(cols.start, rows.start);
        let count = self.prints.len();
        if !self.icon(node, &picture, Source::Vector(svg), (whole, area), true) {
            return false;
        }
        // If the page gets dark, it has the same color as the text beside it.
        let [r, g, b, alpha] = self.filter.color(color);
        let (light, _) = darkened_text(blend([r, g, b, 1.0], WHITE), under);
        let [r, g, b] = light.map(|part| f32::from(part) / 255.0);
        if let Some(print) = self.prints.get_mut(count)
            && let Some((picture, svg)) = draw([r, g, b, alpha])
        {
            let original = Original::new(Source::Vector(svg), &picture, 0.0);
            let part = part_of(original.size(), whole, area);
            let cuts = self.grid.cuts(print.corner);
            let filter = Filter::default();
            let (key, negative) = Negative::new(&original, part, print.size, &filter, cuts);
            self.negatives.keep(key, negative);
            print.light = Some(key);
        }
        true
    }

    /// Shows where a video or sound is, and lets the user play it.
    fn media(&mut self, node: &Node, content: Rect, clip: Rect, computed: &ComputedValues) {
        let seen = content.intersect(clip);
        let (cols, rows) = cells(seen);
        if cols.is_empty() || rows.is_empty() {
            return;
        }
        let is_sound = tag(node) == "audio";
        self.stage.see(node.id, content, clip);
        if !is_sound {
            self.fill(seen, MEDIA_COLOR);
            self.miss_picture(seen);
            self.image(node, content, clip, computed);
        }

        let own = media::source(self.doc, node).map(Action::Play);
        let around = self.action_of(node);
        // A player without controls of its own does what the page wants it to.
        let action = match (own, around) {
            (Some(own), around) if attr(node, "controls").is_some() || around.is_none() => {
                self.actions.push(own);
                Some(self.actions.len() as Id - 1)
            }
            (_, around) => around,
        };
        if let Some(action) = action {
            self.grid.set_action(cols.clone(), rows.clone(), action);
        }

        let width = cols.end - cols.start;
        let name = match is_sound {
            _ if width < 9 => "▶",
            true => " ▶ Audio ",
            false => " ▶ Video ",
        };
        let length = name.chars().count() as i64;
        let start = match is_sound {
            // There is nothing else to see of it, and many are as wide as the page.
            true => cols.start,
            false => cols.start + (width - length) / 2,
        };
        let cols_of_name = start..start + length;
        let row = rows.start + (rows.end - rows.start - 1) / 2;
        let before = self.grid.mark(cols_of_name.clone(), row);
        self.media_names.push((name, cols_of_name, row, before));

        let area = area_on_page(&cols, &rows);
        self.media.areas.entry(node.id).or_default().push(area);
    }

    /// The same for all in something that cannot be seen, if that is a part of their players. Others are in a dialog
    /// that is not open, or the like.
    fn miss_videos(&mut self, node: &Node, border_box: Rect, clip: Rect) {
        let videos = crate::dom::inside(self.doc, node.id).filter(|node| tag(node) == "video");
        for video in videos {
            let player = stage::player_of(self.doc, video.id).map(|player| player.id);
            let mut around = std::iter::once(node).chain(crate::dom::around(self.doc, node.id));
            if around.any(|node| Some(node.id) == player) {
                self.miss_video(video, border_box, clip);
            }
        }
    }

    /// Notes where a video is that the page does not show.
    fn miss_video(&mut self, node: &Node, border_box: Rect, clip: Rect) {
        let (cols, rows) = cells(border_box.intersect(clip));
        if !cols.is_empty() && !rows.is_empty() {
            let area = area_on_page(&cols, &rows);
            self.media.hidden.insert(node.id, area);
        }
    }

    /// Writes on videos what they are. Some only make a background for what the page has to say.
    fn name_media(&mut self) {
        let style = Style {
            fg: WHITE,
            bg: [0; 3],
            bold: true,
            italic: false,
            underline: false,
            strike: false,
        };
        for (name, cols, row, before) in std::mem::take(&mut self.media_names) {
            if !self.grid.unmark(cols.clone(), row, before) {
                continue;
            }
            self.grid.color(cols.clone(), row..row + 1, LABEL_COLOR);
            self.start_piece(None);
            for (col, letter) in cols.zip(name.chars()) {
                let action = self.grid.action_at(row as usize, col as usize);
                self.write(col, row, letter, style, action);
            }
        }
    }

    /// The vector picture to draw in an area, and where all of it goes. That can be more than what is
    /// shown there, or less.
    fn vector(&self, node: &Node, svg: &SvgImageData, view: Rect) -> (SvgImageData, Rect) {
        let (width, height) = (view.width() as f32, view.height() as f32);
        // One that does not say how large it is depends on the place that it gets.
        let fitted = (tag(node) == "svg" && !svg.has_own_size())
            .then(|| self.doc.svg_in(node.id, width, height))
            .flatten();
        let svg = fitted.unwrap_or_else(|| svg.clone());
        let area = area_of(&svg, view);
        (svg, area)
    }

    /// Writes texts over the picture that they belong to.
    fn texts(
        &mut self,
        node: &Node,
        texts: Vec<Placed<'_>>,
        visible: Rect,
        computed: &ComputedValues,
    ) {
        let (cols, rows) = cells(visible);
        let plain = self.text_style(computed);
        for text in texts {
            self.start_piece(Some(node.id));
            for Spot { col, row, c } in text.cells {
                if cols.contains(&col) && rows.contains(&row) {
                    let style = Style {
                        fg: readable(
                            self.filter.color(text.label.color),
                            self.grid.background(col, row),
                        ),
                        bold: text.label.is_bold,
                        italic: text.label.is_italic,
                        ..plain
                    };
                    self.write(col, row, c, style, None);
                }
            }
        }
    }

    /// Draws a picture with room for the texts that belong to it. It fills the area `whole`, but only a part
    /// of that is shown. `is_sheet` tells whether it can become dark with the page.
    fn image_with(
        &mut self,
        picture: &Picture<'_>,
        source: Source,
        texts: &[Placed<'_>],
        (whole, shown, clip): (Rect, Rect, Rect),
        is_sheet: bool,
    ) {
        let spots = texts.iter().flat_map(|text| &text.cells);
        let behind: FxHashSet<_> = spots.flat_map(Spot::cells).collect();
        let (cols, rows) = cells(shown.intersect(clip));
        let part = picture.placement(whole, shown, cells).source;
        let all = Rect::new(0.0, 0.0, picture.width as f64, picture.height as f64);
        let mut original = self.original(source, picture, part.intersect(all));
        if let Some(original) = &mut original {
            original.is_sheet = is_sheet;
        }
        let print = original.and_then(|original| self.print(&original, whole, shown));
        self.picture(picture, whole, shown, print, |(col, row)| {
            if !cols.contains(&col) || !rows.contains(&row) {
                Look::Hidden
            } else if behind.contains(&(col, row)) {
                Look::Behind
            } else if is_sheet {
                Look::Sheet
            } else {
                Look::Full
            }
        });
    }

    /// What the terminal needs to draw a picture itself, if it can do that. `part` is what the page shows of it.
    fn original(&self, source: Source, picture: &Picture<'_>, part: Rect) -> Option<Original> {
        let darkness = || picture.darkness(part, &self.filter);
        (self.ground.has_prints).then(|| Original::new(source, picture, darkness()))
    }

    /// Notes that the terminal can draw a picture itself, and gives its place in the list of those.
    fn print(&mut self, original: &Original, whole: Rect, shown: Rect) -> Option<Id> {
        let (cols, rows) = cells(shown);
        let count = |range: &Range<i64>| u32::try_from(range.end - range.start).ok();
        let size = (count(&cols)?, count(&rows)?);
        let part = part_of(original.size(), whole, shown);
        let corner = (cols.start, rows.start);
        let cuts = self.grid.cuts(corner);
        // The terminal cannot cut off anything while a picture moves.
        let film = original.film(size).filter(|_| cuts.is_empty());
        let can_turn = original.is_silhouette || original.is_sheet;
        let light = can_turn.then(|| {
            let turned = self.filter.turned();
            let (key, negative) = Negative::new(original, part, size, &turned, cuts.clone());
            self.negatives.keep(key, negative);
            key
        });
        let (key, negative) = Negative::new(original, part, size, &self.filter, cuts);
        self.negatives.keep(key, negative);
        self.prints.push(Print {
            key,
            corner,
            size,
            is_lively: self.scripted.is_some() && original.is_drawn(),
            is_dark: original.is_dark,
            light,
            before: None,
            is_sheet: original.is_sheet,
            film,
            is_screen: false,
        });
        Some(self.prints.len() as Id - 1)
    }

    /// Has a picture bring along those that it lies on, if the terminal draws all of them, and gives their places on the
    /// list. Play signs and hearts often lie on photos.
    fn lay_on_pictures(&mut self, id: Id) -> Vec<Id> {
        const DEEPEST: usize = 4;
        const MOST: usize = 4;
        let own = &self.prints[id as usize];
        if own.film.is_some() || own.size.0 > TILE.0 || own.size.1 > TILE.1 {
            return Vec::new();
        }
        let (key, corner, size) = (own.key, own.corner, own.size);
        let cells = |more: i64| {
            let rows = corner.1 - more..corner.1 + i64::from(size.1) + more;
            let cols = corner.0 - more..corner.0 + i64::from(size.0) + more;
            rows.flat_map(move |row| cols.clone().map(move |col| (col, row)))
        };
        let (mut ids, mut others) = (Vec::new(), Vec::new());
        for (col, row) in cells(0) {
            let Some(other) = self.grid.sharp(col, row).map(|sharp| sharp.print) else {
                continue;
            };
            if ids.contains(&other) {
                continue;
            }
            let print = &self.prints[other as usize];
            // What moves would stand still there, and what becomes dark with the page would stay light.
            let stays = print.film.is_none() && !print.is_screen;
            let stays = stays && !print.is_sheet && print.light.is_none();
            let negative = self.negatives.get(print.key).filter(|_| stays);
            let Some(negative) = negative.filter(|negative| negative.depth() < DEEPEST) else {
                continue;
            };
            let washes = cells(1).map(|(col, row)| {
                let sharp = self.grid.sharp(col, row);
                Some(sharp.filter(|sharp| sharp.print == other)?.wash)
            });
            let below = Below {
                negative: negative.clone(),
                place: (corner.0 - print.corner.0, corner.1 - print.corner.1),
                washes: washes.collect(),
            };
            others.push((print.key, below));
            ids.push(other);
            if ids.len() == MOST {
                break;
            }
        }
        let Some(negative) = self.negatives.get(key).filter(|_| !ids.is_empty()) else {
            return Vec::new();
        };
        let (key, negative) = negative.clone().on(key, others);
        self.negatives.keep(key, negative);
        let others = || ids.iter().map(|id| &self.prints[*id as usize]);
        let is_dark = others().any(|print| print.is_dark);
        let is_lively = others().any(|print| print.is_lively);
        let own = &mut self.prints[id as usize];
        own.key = key;
        own.is_dark = is_dark;
        own.is_lively |= is_lively;
        own.light = None;
        ids
    }

    /// Draws the part of a picture that is shown. `look` tells what each cell is for, and `print` is what
    /// [`Self::print`] says.
    fn picture(
        &mut self,
        picture: &Picture<'_>,
        whole: Rect,
        shown: Rect,
        print: Option<Id>,
        look: impl Fn((i64, i64)) -> Look,
    ) {
        let place = picture.placement(whole, shown, cells);
        let print = print.map(|id| OnTerminal {
            id,
            moves: self.prints[id as usize].film.is_some(),
            below: match picture.is_opaque() {
                true => Vec::new(),
                false => self.lay_on_pictures(id),
            },
        });
        picture.draw(&mut self.grid, &place, &self.filter, print, |col, row| {
            look((col, row))
        });
    }

    /// Shows what scripts have drawn on a canvas.
    fn drawing(&mut self, node: &Node, content: Rect, clip: Rect, computed: &ComputedValues) {
        self.miss_picture(content.intersect(clip));
        let drawings = self.scripted.map(|scripted| scripted.drawings);
        let Some(drawing) = drawings.and_then(|drawings| drawings.get(&node.id)) else {
            return;
        };
        let drawing = drawing.borrow();
        let natural = Size::new(drawing.width.into(), drawing.height.into());
        if content.is_zero_area() || natural.is_zero_area() {
            return;
        }
        let whole = fit_object(computed.clone_object_fit(), content, natural);
        drawing.scale.set(scale_in(&drawing, whole.size()));
        let shown = whole.intersect(content);
        let (cols, rows) = cells(shown);
        let (visible_cols, visible_rows) = cells(shown.intersect(clip));
        if visible_cols.is_empty() || visible_rows.is_empty() || drawing.is_empty() {
            return;
        }
        drawing
            .rows
            .set(Some((visible_rows.start, visible_rows.end)));
        let texts = drawing::place(&drawing.labels, drawing.size(), whole, &cols, &rows);
        if let Some([r, g, b]) = drawing.sheet() {
            let [r, g, b] = [r, g, b].map(|part| f32::from(part) / 255.0);
            let color = self.filter.color([r, g, b, 1.0]);
            self.grid
                .fill(visible_cols.clone(), visible_rows.clone(), color);
        } else if let Some(picture) = drawing.picture() {
            // If it is not the same everywhere, only a sheet with a color of its own is one.
            let mut places = visible_rows
                .clone()
                .flat_map(|row| visible_cols.clone().map(move |col| (col, row)));
            let ground = self.grid.background(visible_cols.start, visible_rows.start);
            let is_even = places.all(|(col, row)| self.grid.background(col, row) == ground);
            let ground = if is_even { ground } else { [0; 3] };
            let is_sheet = self.filter.is_empty() && drawing.is_sheet(ground);
            let picture = Picture::from_drawing(picture);
            let source = Source::Canvas(node.id, natural);
            let places = (whole, shown, clip);
            self.image_with(&picture, source, &texts, places, is_sheet);
        }
        self.texts(node, texts, shown.intersect(clip), computed);
        if let Some(action) = self.action_of(node) {
            self.grid.set_action(visible_cols, visible_rows, action);
        }
    }

    /// Leaves room for another page.
    fn frame(&mut self, node: &Node, content: Rect, clip: Rect) {
        // How tall it is now depends on what is in it, but not whether the page wants to show it.
        let before = self.unfolded.frame_height(node.id);
        let height = before.unwrap_or(content.height());
        let is_seen = content.width() >= SMALLEST_FRAME.0 && height >= SMALLEST_FRAME.1;
        if !is_seen {
            return;
        }
        let (cols, rows) = cells(content);
        let corner = (cols.start, rows.start);
        let size = |cells: i64| usize::try_from(cells).unwrap_or(0).clamp(1, LARGEST_FRAME);
        let size = (
            size(cols.end - cols.start),
            size((height / CELL_H).round() as i64),
        );
        let area = match self.visible_cells(cols, rows, clip) {
            Some(area) => area,
            // It has nothing to show, or it would have some cells.
            None if before.is_some() => Area {
                cols: 0..0,
                rows: 0..0,
            },
            None => return,
        };
        if self.openings.len() == MOST_OPENINGS {
            return;
        }
        let text = |name| attr(node, name).unwrap_or_default().trim().to_owned();
        let title = text("title");
        let inside = self.frame_content(node);
        // What is behind an empty frame can be seen, until there is something in it.
        let is_clear = inside == Content::Nothing && before.is_none();
        let id = self.openings.len() as Id;
        self.openings.push(Opening {
            node: node.id,
            corner,
            size,
            background: self
                .grid
                .background(area.cols.start as i64, area.rows.start as i64),
            is_dark: is_dark(self.doc, node),
            content: inside,
            name: text("name"),
            title: if title.is_empty() {
                text("aria-label")
            } else {
                title
            },
            sandbox: attr(node, "sandbox").map(str::to_owned),
            area: area.clone(),
            is_unseen: false,
        });
        if !is_clear {
            self.grid.set_frame(area.cols, area.rows, id);
        }
    }

    /// Notes the frames that are only there for scripts.
    fn unseen_frames(&mut self) {
        /// The page in there should not find out that it has no room at all.
        const SIZE: (usize, usize) = (80, 24);
        let awaited = self.scripted.map_or(&[][..], |it| it.awaited);
        for id in awaited {
            let is_known = self.openings.iter().any(|opening| opening.node == *id);
            let is_there = |node: &&Node| node.flags.is_in_document();
            let node = self.doc.get_node(*id).filter(is_there);
            if let Some(node) = node.filter(|_| !is_known && self.openings.len() < MOST_OPENINGS) {
                self.openings.push(Opening {
                    node: node.id,
                    corner: (0, 0),
                    area: Area {
                        cols: 0..0,
                        rows: 0..0,
                    },
                    size: SIZE,
                    background: self.grid.background(0, 0),
                    is_dark: is_dark(self.doc, node),
                    content: self.frame_content(node),
                    name: attr(node, "name").unwrap_or_default().trim().to_owned(),
                    title: String::new(),
                    sandbox: attr(node, "sandbox").map(str::to_owned),
                    is_unseen: true,
                });
            }
        }
    }

    /// What is in a frame.
    fn frame_content(&self, node: &Node) -> Content {
        let made = self.scripted.and_then(|it| it.frames.get(&node.id));
        let markup = made.map(String::as_str).or(attr(node, "srcdoc"));
        if let Some(markup) = markup.filter(|_| made.is_some() || tag(node) == "iframe") {
            return Content::Markup(markup.to_owned());
        }
        let address = attr(node, "src").unwrap_or_default().trim();
        let (scheme, _) = address.split_once(':').unwrap_or_default();
        let has_page = !["about", "javascript", "blob"]
            .iter()
            .any(|other| scheme.eq_ignore_ascii_case(other));
        if has_page && !address.is_empty() {
            Content::Address(address.to_owned())
        } else {
            Content::Nothing
        }
    }

    /// Records where an element starts, so that `#fragment` links can scroll to it.
    fn anchor(&mut self, node: &Node, row: i64) {
        // Table rows and inline elements are not drawn on their own. They start where the first
        // thing inside them does, so record them together with it.
        let mut current = Some(node);
        let row = usize::try_from(row).unwrap_or(0).min(self.grid.height());
        while let Some(node) = current.filter(|node| self.anchored.insert(node.id)) {
            self.rows.push(Start {
                node: node.id,
                row,
                is_lifted: self.is_lifted,
            });
            // Who goes to a box that is on screen stays there, wherever it starts.
            let lift = self.unfolded.lifts.of(node.id);
            let row = lift.map_or(row, |lift| cell_row(lift) as usize);
            for name in [attr(node, "id"), attr(node, "name")].into_iter().flatten() {
                self.anchors.entry(name.to_owned()).or_insert(row);
            }
            current = node.parent.and_then(|id| self.doc.get_node(id));
        }
    }

    /// What happens when the user picks this element.
    fn action_of(&mut self, node: &Node) -> Option<Id> {
        let actor = self.actor(node)?;
        self.own_action(actor)
    }

    /// The link or control that responds when the user picks this element, which can be an element
    /// around it.
    fn actor(&self, node: &Node) -> Option<&'a Node> {
        let mut current = self.doc.get_node(node.id);
        while let Some(node) = current {
            let is_link = tag(node) == "a" && attr(node, "href").is_some();
            let is_clickable = || {
                self.scripted
                    .is_some_and(|scripted| (scripted.is_clickable)(node))
            };
            if is_link || forms::target(self.doc, node).is_some() || is_clickable() {
                return Some(node);
            }
            let parent = self.doc.shown_parent(node);
            current = parent.and_then(|id| self.doc.get_node(id));
        }
        None
    }

    fn own_action(&mut self, node: &Node) -> Option<Id> {
        let href = attr(node, "href").filter(|_| tag(node) == "a");
        let control = forms::target(self.doc, node);
        let (id, action) = match (href, control) {
            _ if let Some(scripted) = self.scripted => {
                let kind = control.and_then(|control| Control::of(self.doc.get_node(control)?));
                let is_field = matches!(kind, Some(Control::Text { .. } | Control::Select));
                if href.is_none() && control.is_none() && !(scripted.is_clickable)(node) {
                    return None;
                }
                let action = if is_field {
                    Action::Use(node.id)
                } else {
                    Action::Click {
                        node: node.id,
                        address: href.map(str::to_owned),
                    }
                };
                (node.id, action)
            }
            (Some(href), _) => {
                let action = Action::Open {
                    address: href.to_owned(),
                    window: forms::window(self.doc, node.id),
                };
                (node.id, action)
            }
            (None, Some(control)) => (control, Action::Use(control)),
            (None, None) => return None,
        };
        Some(*self.action_nodes.entry(id).or_insert_with(|| {
            self.actions.push(action);
            self.actions.len() as Id - 1
        }))
    }

    fn write(&mut self, col: i64, row: i64, c: char, style: Style, action: Option<Id>) {
        self.grid.put(col, row, c, style, action, self.piece);
    }

    fn fill(&mut self, area: Rect, color: [f32; 4]) {
        if let Some((cols, rows)) = filled_cells(area, color) {
            self.grid.fill(cols, rows, self.filter.color(color));
        }
    }

    /// Notes that there would be a picture in another browser.
    fn miss_picture(&mut self, area: Rect) {
        let (cols, rows) = cells(area);
        self.grid.miss_picture(cols, rows);
    }

    fn color(&mut self, area: Rect, color: [f32; 4]) {
        if let Some((cols, rows)) = filled_cells(area, color) {
            self.grid.color(cols, rows, self.filter.color(color));
        }
    }

    fn text_style(&self, computed: &ComputedValues) -> Style {
        let font = computed.get_font();
        let color = match letter_color(computed) {
            [.., 0.0] => srgb(&computed.clone_color()),
            color => color,
        };
        Style {
            fg: blend(self.filter.color(color), WHITE),
            bg: WHITE,
            bold: font.font_weight.value() >= 600.0,
            italic: font.font_style != FontStyle::NORMAL,
            underline: false,
            strike: false,
        }
    }

    /// Draws the backgrounds of the inline elements around another one, where that is in their line. What is
    /// drawn after that belongs to the groups of those that are see-through.
    fn line_around(&mut self, node: &Node, area: Rect, clip: Rect) {
        let mut around = Vec::new();
        for node in shown_around(self.doc, node.id) {
            match node.primary_styles() {
                Some(style) if style.clone_display().is_inline_flow() => around.push((node, style)),
                _ => break,
            }
        }
        for (node, style) in around.into_iter().rev() {
            self.filter = self.filter.within(&style);
            self.start_group(opacity_of(&style), None);
            self.backdrop(node, &style, Edges::plain(area), clip, Cover::Nothing);
        }
    }

    /// Whether a text would be readable in front of the background that its page has for it. It can end
    /// up beside that, for example if it is in an area that would have to be scrolled.
    fn is_meant_to_be_seen(&self, node: &Node, color: [f32; 4]) -> bool {
        let mut around = std::iter::once(node).chain(shown_around(self.doc, node.id));
        let is_seen = around.find_map(|node| {
            let style = node.primary_styles()?;
            // A see-through text can stand for a picture, but not for the one behind the whole page.
            let is_missing = self.misses_picture(node, &style) && !is_page(self.doc, node);
            if is_missing || (color[3] > 0.0 && has_picture(&style)) {
                return Some(true);
            }
            let [r, g, b, alpha] = color_behind(&style);
            let background = blend([r, g, b, 1.0], WHITE);
            (alpha > 0.5).then(|| is_readable(blend(color, background), background))
        });
        // A filter does not change the window behind the page together with the text.
        is_seen.unwrap_or_else(|| {
            self.filter.color(color) != color && is_readable(blend(color, WHITE), WHITE)
        })
    }

    /// Decorations are not inherited, but an element's decoration also covers the text inside its
    /// children.
    fn decoration(&self, from: NodeId, inline_root: NodeId) -> TextDecorationLine {
        let mut lines = TextDecorationLine::empty();
        let mut current = Some(from);
        while let Some(node) = current.and_then(|id| self.doc.get_node(id)) {
            if let Some(style) = node.primary_styles() {
                lines |= style.get_text().text_decoration_line;
                if node.id != inline_root && is_underlined(&style) {
                    lines |= TextDecorationLine::UNDERLINE;
                }
            }
            let parent = self.doc.shown_parent(node);
            current = parent.filter(|_| node.id != inline_root);
        }
        lines
    }
}

/// What a page calls one of its areas. Gives nothing if it does not say.
fn name_of(area: &Node) -> String {
    /// Nobody needs to read more to know which one it is.
    const LONGEST: usize = 60;
    let label = attr(area, "aria-label").map(str::trim);
    let label = label.filter(|label| !label.is_empty());
    let own = label.unwrap_or(match (attr(area, "role"), tag(area)) {
        (Some("navigation"), _) | (_, "nav") => "Menu",
        (Some("complementary"), _) | (_, "aside") => "Beside the text",
        (Some("main"), _) | (_, "main") => "Main part",
        _ => "",
    });
    own.chars().take(LONGEST).collect()
}

/// Moves the top and bottom of a control to the edges of cells, keeping its text in the middle. Its
/// height would otherwise depend on where on the page it is.
fn whole_rows(control: Rect) -> Rect {
    let rows = (control.height() / CELL_H).round().max(1.0);
    let top = (control.center().y - rows * CELL_H / 2.0) / CELL_H;
    let top = top.round() * CELL_H;
    Rect::new(control.x0, top, control.x1, top + rows * CELL_H)
}

/// How a field expects its value to be written, for the kinds where that is not obvious.
fn expected_format(field: &Node) -> Option<&'static str> {
    Some(match attr(field, "type")? {
        "date" => "yyyy-mm-dd",
        "month" => "yyyy-mm",
        "time" => "hh:mm",
        "datetime-local" => "yyyy-mm-ddThh:mm",
        "color" => "#rrggbb",
        _ => return None,
    })
}

/// Where a whole image goes, given the box it should fit. Parts outside the box are cut off.
fn fit_object(fit: ObjectFit, content: Rect, natural: Size) -> Rect {
    let across = content.width() / natural.width;
    let down = content.height() / natural.height;
    let scale = match fit {
        ObjectFit::Fill => return content,
        ObjectFit::Contain => across.min(down),
        ObjectFit::Cover => across.max(down),
        ObjectFit::None => 1.0,
        ObjectFit::ScaleDown => across.min(down).min(1.0),
    };
    Rect::from_center_size(content.center(), natural * scale)
}

fn natural_size(svg: &SvgImageData) -> Size {
    let size = svg.tree.size();
    Size::new(size.width().into(), size.height().into())
}

/// The address of the largest version of an image that the page offers.
fn largest_source(doc: &BaseDocument, node: &Node) -> Option<String> {
    if let Some(content) = node.element_data()?.shown_content() {
        return Some(content.source.url.to_string());
    }
    if let Some(chosen) = doc.chosen_image(node.id) {
        return Some(chosen.largest.clone());
    }
    let name = if tag(node) == "video" {
        "poster"
    } else {
        "src"
    };
    attr(node, name).map(str::to_owned)
}

/// The text and width of a character as the user sees it, which can consist of several.
type Cluster<'t> = (&'t str, f64);

/// What each line of a text is to the one before it.
fn line_starts(layout: &Layout<TextBrush>, text: &str) -> impl Iterator<Item = LineStart> {
    let is_box = |item: Option<PositionedLayoutItem<_>>| {
        matches!(item, Some(PositionedLayoutItem::InlineBox(_)))
    };
    let mut next = LineStart::New;
    let mut is_after_box = false;
    layout.lines().map(move |line| {
        let shown = text.get(line.text_range()).unwrap_or_default();
        let after = match line.break_reason() {
            BreakReason::Explicit => LineStart::New,
            _ if shown.ends_with(char::is_whitespace) => LineStart::Wrapped,
            _ => LineStart::InWord,
        };
        let mut start = std::mem::replace(&mut next, after);
        // Buttons and the like are not parts of a word.
        if start == LineStart::InWord && (is_after_box || is_box(line.items().next())) {
            start = LineStart::Wrapped;
        }
        is_after_box = is_box(line.items().last());
        start
    })
}

/// New numbers for the pieces of text, in the order in which people read the page. They are drawn from back to
/// front, and what the page has moved is in front of everything else.
fn in_reading_order(doc: &BaseDocument, owners: &[Option<NodeId>]) -> Vec<Id> {
    // Boxes that the layout has added are where the first thing in them is.
    let real = |id: NodeId| {
        let mut node = doc.get_node(id);
        while let Some(added) = node.filter(|node| is_added(doc, node)) {
            node = added.children.first().and_then(|id| doc.get_node(*id));
        }
        node.map(|node| node.id)
    };
    let owners: Vec<_> = owners.iter().map(|owner| owner.and_then(real)).collect();
    let mut places: FxHashMap<_, _> = owners
        .iter()
        .flatten()
        .map(|id| (*id, usize::MAX))
        .collect();
    let mut rest: Vec<_> = doc
        .try_root_element()
        .map(|root| root.id)
        .into_iter()
        .collect();
    let mut count = 0;
    while let Some(id) = rest.pop() {
        let Some(node) = doc.get_node(id) else {
            continue;
        };
        if let Some(place) = places.get_mut(&id) {
            *place = count;
            count += 1;
        }
        rest.extend(node.after());
        rest.extend(doc.shown_children(node).iter().rev());
        rest.extend(node.before());
    }
    let place = |owner: &Option<NodeId>| owner.map_or(usize::MAX, |id| places[&id]);
    let mut order: Vec<_> = (0..owners.len()).collect();
    order.sort_by_key(|index| place(&owners[*index]));
    let mut numbers = vec![0; owners.len()];
    for (number, index) in (1..).zip(order) {
        numbers[index] = number;
    }
    numbers
}

/// Where a part of a text ends, and whether that is in a word.
#[derive(Clone, Copy)]
struct End {
    x: f64,
    is_word: bool,
    /// Whether there is a letter now. Boxes in a line are drawn after all of the text around them.
    is_seen: bool,
}

/// A part of a text that is in one line and has the same style everywhere.
#[derive(Clone, Copy)]
struct Stretch<'a, 't> {
    /// The index of its line.
    line: usize,
    /// The element that the text is in.
    node: NodeId,
    clusters: &'a [Cluster<'t>],
    left: f64,
    top: f64,
    width: f64,
    /// How many rows high the letters are. They are so many times as wide as others too.
    size: i64,
}

impl Stretch<'_, '_> {
    fn area(&self) -> Rect {
        let bottom = self.top + self.size as f64 * CELL_H;
        Rect::new(self.left, self.top, self.left + self.width, bottom)
    }

    fn rows(&self) -> Range<i64> {
        let first = cell_row(self.top);
        first..first + self.size
    }

    /// The first and the last character.
    fn outermost(&self) -> Option<(char, char)> {
        let first = self.clusters.first()?.0.chars().next()?;
        Some((first, self.clusters.last()?.0.chars().next_back()?))
    }

    /// The characters that can be seen in one of the rows, with their columns.
    fn letters(&self, row: i64, clip: Rect) -> impl Iterator<Item = (i64, char)> {
        let index = (row - cell_row(self.top)) as f64;
        let y = self.top + (index + 0.5) * CELL_H;
        let (mut end, size) = (self.left, self.size);
        let clusters = self.clusters.iter().filter_map(move |(text, advance)| {
            let x = end;
            end += advance;
            contains(clip, x + advance / 2.0, y).then(|| (cell_col(x), text))
        });
        clusters.flat_map(move |(mut end, text)| {
            text.chars().map(move |c| {
                let col = end;
                end += room_for(c) as i64 * size;
                (col, c)
            })
        })
    }
}

/// How many rows high the letters of a text are.
fn size_of(run: &GlyphRun<'_, TextBrush>) -> i64 {
    let rows = f64::from(run.run().font_size()) / CELL_H;
    if rows > 1.5 { 2 } else { 1 }
}

/// The same for the largest ones in a line.
fn size_of_line(line: &TextLine<'_, TextBrush>) -> i64 {
    let sizes = line.items().map(|item| match item {
        PositionedLayoutItem::GlyphRun(run) => size_of(&run),
        PositionedLayoutItem::InlineBox(_) => 1,
    });
    sizes.max().unwrap_or(1)
}

/// The same for the largest ones in a text.
pub fn size_of_text(layout: &Layout<TextBrush>) -> i64 {
    let sizes = layout.lines().map(|line| size_of_line(&line));
    sizes.max().unwrap_or(1)
}

/// How far the baseline of a line is below the top of the letters of a size, if this is the size of the largest
/// ones. Small letters are in the lower row of the large ones beside them, wherever the line is.
fn depth_of(largest: i64, size: i64) -> f64 {
    BASELINE * largest as f64 - (largest - size) as f64 * CELL_H
}

/// What a line consists of.
enum LineItem<'a, 'b, 't> {
    Text(&'a Stretch<'b, 't>),
    Box(PositionedInlineBox),
}

/// Visits the parts of a text, which starts at `origin`.
fn each_run<'t>(
    layout: &Layout<TextBrush>,
    text: &'t str,
    origin: Point,
    mut visit: impl FnMut(&Stretch<'_, 't>),
) {
    each_item(layout, text, origin, |item| {
        if let LineItem::Text(stretch) = item {
            visit(stretch);
        }
    });
}

/// The same with the boxes between them.
fn each_item<'t>(
    layout: &Layout<TextBrush>,
    text: &'t str,
    origin: Point,
    mut visit: impl FnMut(LineItem<'_, '_, 't>),
) {
    let (mut clusters, mut styles) = (Vec::new(), Vec::new());
    for (index, line) in layout.lines().enumerate() {
        // Text shaped together is split into one glyph run per style. Each of them only knows
        // the whole shaped run, so count how much of it the previous ones covered.
        let (mut shaped_run, mut covered) = (None, 0);
        let largest = size_of_line(&line);
        for item in line.items() {
            let run = match item {
                PositionedLayoutItem::GlyphRun(run) => run,
                PositionedLayoutItem::InlineBox(inside) => {
                    visit(LineItem::Box(inside));
                    continue;
                }
            };
            if shaped_run.replace(run.run().index()) != Some(run.run().index()) {
                covered = 0;
                clusters.clear();
                styles.clear();
                for cluster in run.run().visual_clusters() {
                    let shown = text.get(cluster.text_range()).unwrap_or_default();
                    clusters.push((shown, f64::from(cluster.advance())));
                    styles.push(cluster.style_index());
                }
            }
            let others = styles[covered..].iter();
            let count = others.take_while(|style| **style == run.style_index());
            let start = covered;
            covered += count.count();
            let size = size_of(&run);
            visit(LineItem::Text(&Stretch {
                line: index,
                node: run.style().brush.id,
                clusters: &clusters[start..covered],
                left: origin.x + f64::from(run.offset()),
                top: origin.y + f64::from(run.baseline()) - depth_of(largest, size),
                width: f64::from(run.advance()),
                size,
            }));
        }
    }
}

/// The columns and rows of an area.
fn cells(area: Rect) -> (Range<i64>, Range<i64>) {
    (
        cell_col(area.x0)..cell_col(area.x1),
        cell_row(area.y0)..cell_row(area.y1),
    )
}

fn cell_col(x: f64) -> i64 {
    ((x + NUDGE) / CELL_W).round() as i64
}

pub fn cell_row(y: f64) -> i64 {
    ((y + NUDGE) / CELL_H).round() as i64
}

/// Whether a picture of this size would show nothing that one can recognize.
fn is_smudge(cols: &Range<i64>, rows: &Range<i64>) -> bool {
    cols.end - cols.start < 3 || rows.end - rows.start < 2
}

/// The cells for a picture of this size that the terminal draws with all of its pixels, if there is anything to
/// recognize. They are in the same row as a text beside it.
fn cells_of_icon(place: Rect) -> Option<(Range<i64>, Range<i64>)> {
    const SMALLEST: f64 = 6.0;
    /// Larger ones need more than one column.
    const LARGEST_ARROW: f64 = 10.0;
    if place.width().min(place.height()) < SMALLEST {
        return None;
    }
    let (mut cols, mut rows) = cells(place);
    let center = place.center();
    let least = if place.width() < LARGEST_ARROW { 1 } else { 2 };
    if cols.end - cols.start < least {
        let start = cell_col(center.x - least as f64 * CELL_W / 2.0);
        cols = start..start + least;
    }
    if rows.is_empty() {
        let row = (center.y / CELL_H).floor() as i64;
        rows = row..row + 1;
    }
    Some((cols, rows))
}

/// The part of the page that is behind some cells.
fn place_of(area: &Area) -> Rect {
    Rect::new(
        area.cols.start as f64 * CELL_W,
        area.rows.start as f64 * CELL_H,
        area.cols.end as f64 * CELL_W,
        area.rows.end as f64 * CELL_H,
    )
}

/// The columns and rows that get a color, unless nothing of it can be seen.
fn filled_cells(area: Rect, color: [f32; 4]) -> Option<(Range<i64>, Range<i64>)> {
    let is_seen = color[3] > 0.0 && area.width() > 0.0 && area.height() > 0.0;
    is_seen.then(|| {
        let cols = cell_col(area.x0)..cell_col(area.x1);
        (cols, cell_row(area.y0)..cell_row(area.y1))
    })
}

fn contains(clip: Rect, x: f64, y: f64) -> bool {
    x >= clip.x0 && x < clip.x1 && y >= clip.y0 && y < clip.y1
}

pub fn srgb(color: &AbsoluteColor) -> [f32; 4] {
    *color.to_color_space(ColorSpace::Srgb).raw_components()
}

/// Whether an element has a background.
pub fn has_color(node: &Node) -> bool {
    node.primary_styles()
        .is_some_and(|style| background_color(&style)[3] > 0.0)
}

pub fn background_color(style: &ComputedValues) -> [f32; 4] {
    srgb(
        &style
            .get_background()
            .background_color
            .resolve_to_absolute(&style.clone_color()),
    )
}

/// Whether nothing in an element can be seen outside of its box.
fn cuts_overflow(style: &ComputedValues) -> bool {
    let style = style.get_box();
    ![style.overflow_x, style.overflow_y].contains(&Overflow::Visible)
}

fn clip_overflow(style: &ComputedValues, border_box: Rect, clip: Rect) -> Rect {
    let mut clip = clip;
    if !matches!(style.get_box().overflow_x, Overflow::Visible) {
        clip.x0 = clip.x0.max(border_box.x0);
        clip.x1 = clip.x1.min(border_box.x1);
    }
    if !matches!(style.get_box().overflow_y, Overflow::Visible) {
        clip.y0 = clip.y0.max(border_box.y0);
        clip.y1 = clip.y1.min(border_box.y1);
    }
    clip
}

/// Pages hide text meant only for screen readers by shrinking it to a pixel and clipping it, or by showing
/// an empty part of it.
pub fn is_clipped_away(style: &ComputedValues, size: Size) -> bool {
    let positioned = matches!(
        style.get_box().position,
        Position::Absolute | Position::Fixed
    );
    let is_shrunk = size.width <= 1.0
        && size.height <= 1.0
        && !matches!(style.get_box().overflow_x, Overflow::Visible);
    (positioned && (is_shrunk || shows_nothing(style, size))) || is_cut_away(style, size)
}

/// Whether `clip-path` leaves nothing of an element.
fn is_cut_away(style: &ComputedValues, size: Size) -> bool {
    // The boxes of what is a part of a line are not known here.
    let rest = Rest::of(style, size).filter(|_| !style.clone_display().is_inline_flow());
    rest.is_some_and(|rest| {
        let bounds = rest.bounds();
        bounds.width() <= 1.0 || bounds.height() <= 1.0
    })
}

/// Whether the part of a box that `clip` leaves is empty.
fn shows_nothing(style: &ComputedValues, size: Size) -> bool {
    let ClipRectOrAuto::Rect(part) = &style.get_effects().clip else {
        return false;
    };
    let place = |edge: &LengthOrAuto, auto: f64| match edge {
        LengthOrAuto::Auto => auto,
        LengthOrAuto::LengthPercentage(length) => length.px().into(),
    };
    let width = place(&part.right, size.width) - place(&part.left, 0.0);
    let height = place(&part.bottom, size.height) - place(&part.top, 0.0);
    width <= 1.0 || height <= 1.0
}
