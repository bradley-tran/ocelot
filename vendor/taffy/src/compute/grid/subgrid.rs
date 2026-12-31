//! Grids that use the tracks of the grid around them
//! <https://www.w3.org/TR/css-grid-2/#subgrids>
//!
//! The tracks of such a grid are measured as if they were its own. The grid around it then sizes its tracks for
//! one item in each of them that is as large as that, and passes on what comes of it. An item that spans several
//! tracks of a subgrid shares out its size among these first, which is where this differs from the specification.
use super::types::{GridItem, GridTrack, NamedLineResolver, TrackCounts};
use super::{MAX_GRID_TRACKS, TrackSizes, compute_sized_grid_layout};
use crate::geometry::{AbstractAxis, Line, Point, Rect, Size};
use crate::style::{AlignItems, AlignSelf, AvailableSpace, Dimension, LengthPercentageAuto, Overflow};
use crate::style_helpers::{TaffyAuto, TaffyZero};
use crate::tree::{LayoutInput, LayoutPartialTreeExt, NodeId, OofCandidates, RequestedAxis, RunMode, SizingMode};
use crate::util::ResolveOrZero;
use crate::util::sys::{Vec, f32_max};
use crate::{CheapCloneStr, GridContainerStyle, LayoutGridContainer};
use core::mem;

/// How deep subgrids can be in each other. Every one of them is measured several times.
const DEEPEST: u8 = 4;

/// What a grid takes from the grid around it, in one axis.
#[derive(Debug, Clone, PartialEq)]
pub struct SubgridTracks<S: CheapCloneStr> {
    /// The number of tracks
    pub count: u16,
    /// How large the tracks are. While it is not known yet, they are as large as their content needs
    pub sizes: Option<Vec<f32>>,
    /// The space between the tracks
    pub gap: f32,
    /// The names of the lines, which count from 1
    pub line_names: Vec<(u32, S)>,
    /// How many grids around it are subgrids too
    pub depth: u8,
}

/// Whether the tracks of a grid are those of the grid around it, in one axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubgridAxis {
    /// Whether it uses the tracks around it at all
    pub is_subgrid: bool,
    /// Whether it also uses the space between them, because it has none of its own
    pub inherits_gap: bool,
}

/// What is known of a subgrid, in both axes
pub type Subgrid<S> = Size<Option<SubgridTracks<S>>>;

/// The part of a size that belongs to an axis
fn part<T>(size: &Size<T>, axis: AbstractAxis) -> &T {
    match axis {
        AbstractAxis::Inline => &size.width,
        AbstractAxis::Block => &size.height,
    }
}

/// The part of a size that belongs to an axis, for changing it
fn part_mut<T>(size: &mut Size<T>, axis: AbstractAxis) -> &mut T {
    match axis {
        AbstractAxis::Inline => &mut size.width,
        AbstractAxis::Block => &mut size.height,
    }
}

const BOTH: [AbstractAxis; 2] = [AbstractAxis::Inline, AbstractAxis::Block];

impl<S: CheapCloneStr> SubgridTracks<S> {
    /// Puts these tracks in place of those that the grid has made for itself
    pub(super) fn replace(&self, tracks: &mut [GridTrack], counts: TrackCounts) {
        let first = counts.negative_implicit as usize;
        for index in 0..self.count as usize {
            let place = (first + index) * 2 + 1;
            let size = self.sizes.as_ref().and_then(|sizes| sizes.get(index));
            tracks[place] = GridTrack::with_size(size.copied());
            if index + 1 < self.count as usize {
                tracks[place + 1] = GridTrack::gutter(crate::style_helpers::length(self.gap));
            }
        }
    }
}

/// The items of a grid that are subgrids
pub(super) struct Subgrids<S: CheapCloneStr> {
    /// Which item it is, and what it gets
    items: Vec<(usize, Subgrid<S>)>,
    /// The space between the tracks around them
    gaps: Size<f32>,
}

impl<S: CheapCloneStr> Subgrids<S> {
    /// Finds them once all items have their places
    pub fn find<Tree: LayoutGridContainer<CustomIdent = S>>(
        tree: &mut Tree,
        items: &mut [GridItem],
        names: &NamedLineResolver<S>,
        given: Option<&Subgrid<S>>,
        gaps: Size<f32>,
    ) -> Self {
        let depths =
            given.map(|given| BOTH.map(|axis| part(given, axis).as_ref().map_or(0, |tracks| tracks.depth + 1)));
        let depth = depths.map_or(0, |[inline, block]| inline.max(block));
        let mut found = Vec::new();
        for (index, item) in items.iter_mut().enumerate() {
            let axes = tree.subgrid_axes(item.node);
            let is_any = (axes.width.is_subgrid || axes.height.is_subgrid) && depth < DEEPEST;
            let before = tree.get_subgrid(item.node).cloned();
            if !is_any {
                if before.is_some() {
                    tree.set_subgrid(item.node, None);
                }
                continue;
            }
            let own_gaps = {
                let gap = tree.get_grid_container_style(item.node).gap();
                Size {
                    width: gap.width.resolve_or_zero(None, |val, basis| tree.calc(val, basis)),
                    height: gap.height.resolve_or_zero(None, |val, basis| tree.calc(val, basis)),
                }
            };
            let mut subgrid = Size { width: None, height: None };
            for axis in BOTH {
                let wanted = part(&axes, axis);
                if !wanted.is_subgrid {
                    continue;
                }
                let place = item.placement(axis);
                let count = item.span(axis).min(MAX_GRID_TRACKS);
                let mut line_names = names.names_between(axis, place);
                line_names.extend(tree.subgrid_line_names(item.node, axis, count));
                let gap = if wanted.inherits_gap { gaps } else { own_gaps };
                *part_mut(&mut subgrid, axis) =
                    Some(SubgridTracks { count, sizes: None, gap: gap.get(axis), line_names, depth });
            }
            item.is_subgrid = Size { width: subgrid.width.is_some(), height: subgrid.height.is_some() };
            // The sizes from before stay until the new ones are there. They only matter for the other axis, in
            // which it is measured like any other box.
            let mut kept = subgrid.clone();
            for axis in BOTH {
                let old = before.as_ref().and_then(|before| part(before, axis).as_ref());
                let new = part_mut(&mut kept, axis).as_mut();
                if let (Some(old), Some(new)) = (old, new)
                    && old.count == new.count
                {
                    new.sizes.clone_from(&old.sizes);
                }
            }
            if before.as_ref() != Some(&kept) {
                tree.set_subgrid(item.node, Some(kept));
            }
            found.push((index, subgrid));
        }
        Self { items: found, gaps }
    }

    /// Whether there is one that takes its tracks from here in an axis
    pub fn has_any(&self, axis: AbstractAxis) -> bool {
        self.items.iter().any(|(_, subgrid)| part(subgrid, axis).is_some())
    }

    /// The space that a subgrid takes up around its tracks, before the first and after the last one
    fn insets(tree: &impl LayoutGridContainer, item: &GridItem, axis: AbstractAxis, width: Option<f32>) -> Line<f32> {
        let padding = item.padding.resolve_or_zero(width, |val, basis| tree.calc(val, basis));
        let border = item.border.resolve_or_zero(width, |val, basis| tree.calc(val, basis));
        let margin = item.margin.resolve_or_zero(width, |val, basis| tree.calc(val, basis));
        let all = padding + border + margin;
        match axis {
            AbstractAxis::Inline => Line { start: all.left, end: all.right },
            AbstractAxis::Block => Line { start: all.top, end: all.bottom },
        }
    }

    /// How much smaller each track is in the subgrid than around it
    fn losses(
        &self,
        tracks: &SubgridTracks<S>,
        axis: AbstractAxis,
        spanned: &[GridTrack],
        insets: Line<f32>,
    ) -> Vec<f32> {
        let gaps = spanned.iter().skip(1).step_by(2);
        // The gutters are not sized before the tracks are.
        let around = self.gaps.get(axis);
        let gaps = gaps.map(|gap| if gap.is_collapsed { 0.0 } else { around });
        let halves: Vec<f32> = gaps.map(|gap| (tracks.gap - gap) / 2.0).collect();
        let count = tracks.count as usize;
        let loss = |index: usize| {
            let before = if index == 0 { insets.start } else { halves[index - 1] };
            before + if index + 1 == count { insets.end } else { halves[index] }
        };
        (0..count).map(loss).collect()
    }

    /// The sizes that the tracks of a subgrid have in the grid around it
    fn sizes<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &Tree,
        item: &GridItem,
        tracks: &SubgridTracks<S>,
        axis: AbstractAxis,
        all: Size<&[GridTrack]>,
    ) -> Vec<f32> {
        let spanned = &part(&all, axis)[item.track_range_excluding_lines(axis)];
        let columns = &all.width[item.track_range_excluding_lines(AbstractAxis::Inline)];
        let width = columns.iter().map(|track| track.base_size).sum();
        let insets = Self::insets(tree, item, axis, Some(width));
        let losses = self.losses(tracks, axis, spanned, insets);
        let sizes = spanned.iter().step_by(2).zip(losses);
        sizes.map(|(track, loss)| f32_max(track.base_size - loss, 0.0)).collect()
    }

    /// Sizes the tracks of the grid around in one axis
    #[allow(clippy::too_many_arguments)]
    pub fn size_tracks<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &mut Tree,
        axis: AbstractAxis,
        tracks: &mut [GridTrack],
        other_tracks: &mut [GridTrack],
        items: &mut Vec<GridItem>,
        inner_node_size: Size<Option<f32>>,
        sizing: impl FnOnce(&mut Tree, &mut [GridTrack], &mut [GridTrack], &mut [GridItem]),
    ) {
        let count = items.len();
        let mut originals = Vec::new();
        for (index, subgrid) in &self.items {
            let Some(own) = part(subgrid, axis) else {
                continue;
            };
            let item = &mut items[*index];
            if !item.crosses_intrinsic_track(axis) && !item.crosses_flexible_track(axis) {
                continue;
            }
            let needs = self.measure(tree, item, subgrid, own, axis, tracks, other_tracks, inner_node_size);
            let mut stand_ins: Vec<GridItem> = Vec::with_capacity(needs.len());
            for (place, (smallest, largest)) in needs.into_iter().enumerate() {
                stand_ins.push(item.stand_in(axis, place as u16, tracks, smallest, largest));
            }
            let mut stand_ins = stand_ins.into_iter();
            if let Some(first) = stand_ins.next() {
                originals.push((*index, mem::replace(item, first)));
                items.extend(stand_ins);
            }
        }
        sizing(tree, tracks, other_tracks, items);
        items.truncate(count);
        for (index, original) in originals {
            items[index] = original;
        }
    }

    /// How large each track around a subgrid has to be at least for what is in it, and how large it would
    /// like to be
    #[allow(clippy::too_many_arguments)]
    fn measure<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &mut Tree,
        item: &GridItem,
        subgrid: &Subgrid<S>,
        own: &SubgridTracks<S>,
        axis: AbstractAxis,
        tracks: &[GridTrack],
        other_tracks: &[GridTrack],
        inner_node_size: Size<Option<f32>>,
    ) -> Vec<(f32, f32)> {
        let mut subgrid = subgrid.clone();
        let mut known_dimensions = Size::NONE;
        let mut area = Size::NONE;
        if axis == AbstractAxis::Block {
            area = item.grid_area_size(
                axis,
                tracks,
                other_tracks,
                inner_node_size,
                |track, _| Some(track.base_size),
                &|val, basis| tree.calc(val, basis),
            );
            known_dimensions.width = item.known_dimensions(tree, area).width;
            if let Some(columns) = &mut subgrid.width {
                let all = Size { width: other_tracks, height: tracks };
                columns.sizes = Some(self.sizes(tree, item, columns, AbstractAxis::Inline, all));
            }
        }
        let insets = Self::insets(tree, item, axis, area.width);
        let losses = self.losses(own, axis, &tracks[item.track_range_excluding_lines(axis)], insets);
        let mut measure = |space: AvailableSpace| {
            let available_space = match axis {
                AbstractAxis::Inline => Size { width: space, height: AvailableSpace::MaxContent },
                AbstractAxis::Block => Size {
                    width: known_dimensions.width.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
                    height: space,
                },
            };
            let inputs = LayoutInput {
                run_mode: RunMode::ComputeSize,
                sizing_mode: SizingMode::InherentSize,
                axis: match axis {
                    AbstractAxis::Inline => RequestedAxis::Horizontal,
                    AbstractAxis::Block => RequestedAxis::Both,
                },
                known_dimensions,
                known_dimensions_are_definite: Size { width: true, height: true },
                parent_size: area,
                available_space,
                vertical_margins_are_collapsible: Line::FALSE,
            };
            let mut sizes = TrackSizes { width: Vec::new(), height: Vec::new() };
            compute_sized_grid_layout(tree, item.node, inputs, Some(&subgrid), Some(&mut sizes));
            let sizes = mem::take(part_mut(&mut sizes, axis));
            sizes.into_iter().zip(&losses).map(|(size, loss)| f32_max(size + loss, 0.0)).collect::<Vec<f32>>()
        };
        let largest = measure(AvailableSpace::MaxContent);
        let smallest = match axis {
            AbstractAxis::Inline => measure(AvailableSpace::MinContent),
            AbstractAxis::Block => largest.clone(),
        };
        smallest.into_iter().zip(largest).map(|(low, high)| (low, f32_max(low, high))).collect()
    }

    /// Gives all subgrids the sizes of their tracks in one axis. The columns have to be there before the rows
    /// around them are sized, because they decide about the height of what is in them.
    pub fn pass_on<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &mut Tree,
        axis: AbstractAxis,
        items: &[GridItem],
        columns: &[GridTrack],
        rows: &[GridTrack],
    ) {
        for (index, subgrid) in &self.items {
            let Some(own) = part(subgrid, axis) else {
                continue;
            };
            let item = &items[*index];
            let all = Size { width: columns, height: rows };
            let own = SubgridTracks { sizes: Some(self.sizes(tree, item, own, axis, all)), ..own.clone() };
            let mut known = tree.get_subgrid(item.node).cloned().unwrap_or_else(|| subgrid.clone());
            if part(&known, axis).as_ref() != Some(&own) {
                *part_mut(&mut known, axis) = Some(own);
                tree.set_subgrid(item.node, Some(known));
            }
        }
    }
}

impl GridItem {
    /// An item with a fixed size in one of the tracks that this one spans
    fn stand_in(&self, axis: AbstractAxis, place: u16, tracks: &[GridTrack], smallest: f32, largest: f32) -> GridItem {
        let node: NodeId = self.node;
        let mut item = GridItem {
            node,
            source_order: self.source_order,
            row: self.row,
            column: self.column,
            is_compressible_replaced: false,
            is_replaced: false,
            overflow: Point { x: Overflow::Visible, y: Overflow::Visible },
            box_sizing: self.box_sizing,
            size: Size { width: Dimension::AUTO, height: Dimension::AUTO },
            min_size: Size { width: LengthPercentageAuto::AUTO, height: LengthPercentageAuto::AUTO },
            max_size: Size { width: LengthPercentageAuto::AUTO, height: LengthPercentageAuto::AUTO },
            aspect_ratio: None,
            padding: Rect::zero(),
            border: Rect::zero(),
            margin: Rect::zero(),
            align_self: AlignSelf::START,
            justify_self: AlignItems::START,
            baseline: None,
            baseline_shim: 0.0,
            row_indexes: self.row_indexes,
            column_indexes: self.column_indexes,
            crosses_flexible_row: self.crosses_flexible_row,
            crosses_flexible_column: self.crosses_flexible_column,
            crosses_intrinsic_row: self.crosses_intrinsic_row,
            crosses_intrinsic_column: self.crosses_intrinsic_column,
            is_subgrid: Size { width: false, height: false },
            grid_area_size_cache: None,
            known_dimensions_cache: None,
            min_content_contribution_cache: Size::NONE,
            minimum_contribution_cache: Size::NONE,
            max_content_contribution_cache: Size::NONE,
            y_position: 0.0,
            height: 0.0,
            oof_candidates: OofCandidates::NONE,
        };
        let (line, indexes, is_flexible, is_intrinsic) = match axis {
            AbstractAxis::Inline => (
                &mut item.column,
                &mut item.column_indexes,
                &mut item.crosses_flexible_column,
                &mut item.crosses_intrinsic_column,
            ),
            AbstractAxis::Block => {
                (&mut item.row, &mut item.row_indexes, &mut item.crosses_flexible_row, &mut item.crosses_intrinsic_row)
            }
        };
        line.start = line.start + place;
        line.end = line.start + 1;
        indexes.start += place * 2;
        indexes.end = indexes.start + 2;
        let track = &tracks[indexes.start as usize + 1];
        (*is_flexible, *is_intrinsic) = (track.is_flexible(), track.has_intrinsic_sizing_function());
        *part_mut(&mut item.min_content_contribution_cache, axis) = Some(smallest);
        *part_mut(&mut item.minimum_contribution_cache, axis) = Some(smallest);
        *part_mut(&mut item.max_content_contribution_cache, axis) = Some(largest);
        item
    }
}
