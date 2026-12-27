//! Keeps how large containers are, for the styles that depend on it (`@container`, and units like `cqw`).
//!
//! The layout needs all styles, and these styles need the layout. So a page is styled with the sizes from
//! before. When a container turns out to have another one, what is in it gets its styles once more.

use app_units::Au;
use blitz_traits::node_id::NodeId;
use euclid::default::Size2D;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use style::invalidation::element::restyle_hints::RestyleHint;
use style::properties::ComputedValues;
use style::values::computed::ContainerType;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use crate::{BaseDocument, Node};

/// How often a page is laid out at most until everything in its containers fits their sizes. Containers in
/// each other can need as many steps as there are. Pages that never come to rest keep the last one.
pub(crate) const MOST_LAYOUTS: usize = 10;

/// The width, and the height if styles can ask for it. Both are unknown for what has no box of its own.
type ContainerSize = Size2D<Option<Au>>;

#[derive(Default)]
pub(crate) struct Containers {
    /// How large the content box of each container was at the last layout.
    sizes: HashMap<NodeId, ContainerSize>,
    /// The elements that others can now find as a container, or not anymore.
    changed: Vec<NodeId>,
}

impl Containers {
    pub(crate) fn note(&mut self, containers: Vec<NodeId>, changed: Vec<NodeId>) {
        for container in containers {
            self.sizes.entry(container).or_default();
        }
        self.changed.extend(changed);
    }
}

/// Whether styles can ask for the size of an element with this style.
pub(crate) fn is_container(style: &ComputedValues) -> bool {
    style.get_box().container_type.is_size_container_type()
}

/// Whether another container can be the right one for what is in an element once its style changes. Stylo takes
/// care of elements that are no longer containers.
pub(crate) fn is_other_container(old: &ComputedValues, new: &ComputedValues) -> bool {
    let (old, new) = (old.get_box(), new.get_box());
    old.container_type != new.container_type || old.container_name != new.container_name
}

/// Whether the box of a container is one that has a size without what is in it.
fn has_own_box(style: &ComputedValues) -> bool {
    let display = style.get_box().display;
    !matches!(
        (display.outside(), display.inside()),
        (
            _,
            DisplayInside::None | DisplayInside::Contents | DisplayInside::Table
        ) | (DisplayOutside::Inline, DisplayInside::Flow)
            | (DisplayOutside::InternalTable, _)
    )
}

impl Node {
    pub(crate) fn is_container_with_box(&self) -> bool {
        let style = self.primary_styles();
        style.is_some_and(|style| is_container(&style) && has_own_box(&style))
    }

    /// How large this container was at the last layout. Whoever asks is styled again when that changes.
    pub(crate) fn container_size(&self) -> ContainerSize {
        self.is_asked_for_size.store(true, Ordering::Relaxed);
        let sizes = &self.tree().containers.sizes;
        sizes.get(&self.id).copied().unwrap_or_default()
    }

    /// Returns nothing if this is not a container anymore.
    fn measure_container(&self) -> Option<ContainerSize> {
        let style = self.primary_styles()?;
        if !is_container(&style) {
            return None;
        }
        if !has_own_box(&style) {
            return Some(ContainerSize::default());
        }
        let layout = self.unrounded_layout();
        let length = |length: f32| Some(Au::from_f32_px(length));
        let has_height = style
            .get_box()
            .container_type
            .intersects(ContainerType::SIZE);
        Some(Size2D::new(
            length(layout.content_box_width()),
            has_height
                .then(|| length(layout.content_box_height()))
                .flatten(),
        ))
    }
}

impl BaseDocument {
    /// Measures all containers after a layout. Returns the ones in which styles have to be worked out again.
    pub(crate) fn measure_containers(&mut self) -> Vec<NodeId> {
        let mut containers = std::mem::take(&mut self.nodes.containers);
        let mut outdated = std::mem::take(&mut containers.changed);
        containers.sizes.retain(|id, size| {
            let node = self.nodes.get(*id);
            let Some((node, new_size)) =
                node.and_then(|node| Some((node, node.measure_container()?)))
            else {
                return false;
            };
            let old_size = std::mem::replace(size, new_size);
            if old_size != new_size && node.is_asked_for_size.load(Ordering::Relaxed) {
                outdated.push(*id);
            }
            true
        });
        self.nodes.containers = containers;
        outdated
    }

    pub(crate) fn restyle_containers(&mut self, containers: Vec<NodeId>) {
        for id in containers {
            self.nodes[id].set_restyle_hint(RestyleHint::restyle_subtree());
        }
    }
}
