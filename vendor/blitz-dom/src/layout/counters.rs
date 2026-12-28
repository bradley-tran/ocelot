//! Ocelot: the counters and quotation marks that styles put into `::before` and `::after`, and the numbers of
//! list items, see <https://drafts.csswg.org/css-lists-3/#auto-numbering>. The original left the first ones
//! out, and counted each list on its own.
//!
//! All of them depend on what is further up the page, so they are counted at once, before boxes are made.

use std::collections::HashMap;

use blitz_traits::node_id::NodeId;
use markup5ever::local_name;
use style::Atom;
use style::counter_style::CounterStyle;
use style::properties::ComputedValues;
use style::selector_parser::PseudoElement;
use style::servo_arc::Arc as ServoArc;
use style::shared_lock::{SharedRwLockReadGuard, StylesheetGuards};
use style::stylist::RuleInclusion;
use style::values::computed::{Content, ContentItem, Quotes};
use style::values::generics::counters::CounterPair;

use super::content::{Part, parts};
use super::damage::{ALL_DAMAGE, CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC};
use super::numbers::AllNumbers;
use super::quotes::marks_of;
use crate::node::Marker;
use crate::stylo::BlitzNode;
use crate::{BaseDocument, ElementData, Node, matches_tag};

/// `::after` and `::before`, in the order that Stylo has them
pub(crate) const AFTER: usize = 0;
pub(crate) const BEFORE: usize = 1;

/// What came out of counting
#[derive(Default)]
pub(crate) struct Counted {
    /// One text for each counter and quotation mark in the `content` of a pseudo-element. It is named by its
    /// element, as it may have no node yet.
    texts: HashMap<(NodeId, usize), Vec<String>>,
    markers: HashMap<NodeId, Marker>,
}

impl Counted {
    pub(crate) fn texts(&self, element: NodeId, pseudo: usize) -> &[String] {
        self.texts
            .get(&(element, pseudo))
            .map_or(&[], |texts| texts)
    }

    pub(crate) fn marker(&self, item: NodeId) -> Option<&Marker> {
        self.markers.get(&item)
    }
}

/// A counter that somebody has created. It counts for what is in that element, and for what comes after it in
/// the same parent.
struct Counter {
    /// How deep the element is in the page
    level: usize,
    value: i32,
    is_reversed: bool,
}

struct Count<'a> {
    doc: &'a BaseDocument,
    guard: &'a SharedRwLockReadGuard<'a>,
    numbers: AllNumbers<'a>,
    /// The ones with the same name, from the outermost on
    counters: HashMap<Atom, Vec<Counter>>,
    /// All of them in the order in which they were created, with their depths
    created: Vec<(usize, Atom)>,
    list_item: Atom,
    /// How many quotations are open
    quotes: usize,
    counted: Counted,
}

/// The style of a pseudo-element. Stylo only has the ones that are shown.
fn pseudo_style(node: &Node, pseudo: usize) -> Option<ServoArc<ComputedValues>> {
    let data = node.try_stylo_element_data()?.get()?;
    data.styles.pseudos.as_array()[pseudo].clone()
}

fn is_list(node: &Node) -> bool {
    node.data
        .downcast_element()
        .is_some_and(|element| matches_tag!(&element.name.local, "ol" | "ul" | "menu" | "dir"))
}

/// What an `<ol>` says about its numbers: the one before its first item, and whether they go down. It is
/// `i32::MIN` for a list that should end at one.
pub(crate) fn first_number(list: &ElementData) -> Option<(i32, bool)> {
    let start = list.attr(local_name!("start"));
    let start = start.and_then(|start| style::servo::attr::parse_integer(start.chars()).ok());
    match (start, list.has_attr(local_name!("reversed"))) {
        (Some(start), false) => Some((start.saturating_sub(1), false)),
        (Some(start), true) => Some((start.saturating_add(1), true)),
        (None, true) => Some((i32::MIN, true)),
        (None, false) => None,
    }
}

/// Whether something else is shown than what is inside of an element: a drawing or a picture from its style.
fn hides_inside(node: &Node) -> bool {
    node.data.is_element_with_tag_name(&local_name!("svg")) || node.is_picture_from_style()
}

impl Count<'_> {
    fn innermost(&mut self, name: &Atom) -> Option<&mut Counter> {
        self.counters.get_mut(name)?.last_mut()
    }

    /// Creates a counter that ends with everything of some depth.
    fn create(&mut self, name: &Atom, counter: Counter, depth: usize) {
        let all = self.counters.entry(name.clone()).or_default();
        // A new one takes the place of the last one beside it.
        if let Some(last) = all.last_mut().filter(|last| last.level == counter.level) {
            *last = counter;
            return;
        }
        all.push(counter);
        // The one of a list ends before the others of the same element.
        let before = self.created.iter().rposition(|(other, _)| *other <= depth);
        self.created
            .insert(before.map_or(0, |index| index + 1), (depth, name.clone()));
    }

    /// The one to change, which is created if there is none.
    fn obtain(&mut self, name: &Atom, depth: usize) -> Option<&mut Counter> {
        if self.innermost(name).is_none() {
            let counter = Counter {
                level: depth,
                value: 0,
                is_reversed: false,
            };
            self.create(name, counter, depth);
        }
        self.innermost(name)
    }

    fn reset(
        &mut self,
        name: &Atom,
        (value, is_reversed): (i32, bool),
        element: Option<&Node>,
        level: usize,
        end: usize,
    ) {
        // Without a value to start with, the last number is one.
        let is_open = is_reversed && value == i32::MIN;
        let value = match element {
            _ if !is_open => value,
            Some(element) => self.count_down(element, name),
            None => 0,
        };
        let counter = Counter {
            level,
            value,
            is_reversed,
        };
        self.create(name, counter, end);
    }

    /// Follows what an element or pseudo-element says about counters.
    fn change(&mut self, style: &ComputedValues, element: Option<&Node>, depth: usize) {
        let own = style.get_counters();
        let list = element.filter(|element| is_list(element));
        let mut has_new_list = false;
        for pair in own.counter_reset.iter() {
            let is_for_list = list.is_some() && pair.name.0 == self.list_item;
            has_new_list |= is_for_list;
            // The items after a list belong to the list around it, even if one was put right into the other.
            let end = depth + usize::from(is_for_list);
            self.reset(
                &pair.name.0,
                (pair.value, pair.is_reversed),
                element,
                depth,
                end,
            );
        }
        // Pages can take that away by accident. In browsers, lists still have their own numbers.
        if let Some(list) = list.filter(|_| !has_new_list) {
            let first = list
                .data
                .downcast_element()
                .filter(|list| list.name.local == local_name!("ol"));
            let first = first.and_then(first_number).unwrap_or((0, false));
            self.reset(&self.list_item.clone(), first, element, depth, depth + 1);
        }
        let is_item = style.get_box().display.is_list_item();
        if is_item
            && !own
                .counter_increment
                .iter()
                .any(|pair| pair.name.0 == self.list_item)
        {
            let name = self.list_item.clone();
            if let Some(counter) = self.obtain(&name, depth) {
                let by = if counter.is_reversed { -1 } else { 1 };
                counter.value = counter.value.saturating_add(by);
            }
        }
        for pair in own.counter_increment.iter() {
            if let Some(counter) = self.obtain(&pair.name.0, depth) {
                counter.value = counter.value.saturating_add(pair.value);
            }
        }
        for pair in own.counter_set.iter() {
            if let Some(counter) = self.obtain(&pair.name.0, depth) {
                counter.value = pair.value;
            }
        }
    }

    /// The value for a counter that should end at one, from all that changes it in an element.
    fn count_down(&self, element: &Node, name: &Atom) -> i32 {
        struct Total<'a> {
            name: &'a Atom,
            is_list_item: bool,
            total: i32,
            last: i32,
            is_done: bool,
        }

        impl Total<'_> {
            /// Whether an element or pseudo-element has a counter of its own instead
            fn add(&mut self, style: &ComputedValues, element: Option<&Node>) -> bool {
                let own = style.get_counters();
                let is_own =
                    |list: &[CounterPair<i32>]| list.iter().any(|pair| pair.name.0 == *self.name);
                if is_own(&own.counter_reset) || self.is_list_item && element.is_some_and(is_list) {
                    return true;
                }
                let is_item = self.is_list_item && style.get_box().display.is_list_item();
                let mut by = -i32::from(is_item && !is_own(&own.counter_increment));
                for pair in own
                    .counter_increment
                    .iter()
                    .filter(|pair| pair.name.0 == *self.name)
                {
                    by = by.saturating_add(pair.value);
                }
                if by != 0 {
                    self.last = by.saturating_neg();
                }
                let mut set = own
                    .counter_set
                    .iter()
                    .filter(|pair| pair.name.0 == *self.name);
                if let Some(pair) = set.next_back() {
                    self.total = self.total.saturating_add(pair.value);
                    self.is_done = true;
                } else {
                    self.total = self.total.saturating_sub(by);
                }
                false
            }

            fn add_inside(&mut self, doc: &BaseDocument, node: &Node) {
                if let Some(style) = pseudo_style(node, BEFORE) {
                    self.add(&style, None);
                }
                for child in node.children.iter().filter_map(|id| doc.nodes.get(*id)) {
                    if self.is_done {
                        return;
                    }
                    let style = child.primary_styles();
                    if let Some(style) = style.filter(|style| !style.get_box().display.is_none())
                        && !self.add(&style, Some(child))
                        && !self.is_done
                        && !hides_inside(child)
                    {
                        self.add_inside(doc, child);
                    }
                }
                if !self.is_done
                    && let Some(style) = pseudo_style(node, AFTER)
                {
                    self.add(&style, None);
                }
            }
        }

        let mut total = Total {
            name,
            is_list_item: *name == self.list_item,
            total: 0,
            last: 0,
            is_done: false,
        };
        total.add_inside(self.doc, element);
        total.total.saturating_add(total.last)
    }

    /// Forgets the counters of all that is deeper in the page.
    fn leave(&mut self, depth: usize) {
        while let Some((_, name)) = self.created.pop_if(|(created, _)| *created > depth) {
            if let Some(all) = self.counters.get_mut(&name) {
                all.pop();
            }
        }
    }

    fn quote(
        &mut self,
        item: &ContentItem,
        style: &ComputedValues,
        element: &Node,
    ) -> Option<String> {
        let is_open = matches!(item, ContentItem::OpenQuote | ContentItem::NoOpenQuote);
        let level = if is_open {
            self.quotes
        } else {
            // There is nothing to close.
            self.quotes.checked_sub(1)?
        };
        self.quotes = if is_open { level + 1 } else { level };
        if matches!(item, ContentItem::NoOpenQuote | ContentItem::NoCloseQuote) {
            return None;
        }
        match &style.get_list().quotes {
            Quotes::QuoteList(list) => {
                // The last pair is also for all that is deeper.
                let pair = list.0.get(level).or(list.0.last())?;
                let mark = if is_open {
                    &pair.opening
                } else {
                    &pair.closing
                };
                Some(mark.to_string())
            }
            Quotes::Auto | Quotes::MatchParent => {
                // The marks are a part of the text around the quotation.
                let around = element.parent_node().unwrap_or(element);
                let marks = marks_of(around.language());
                Some(marks[2 * level.min(1) + usize::from(!is_open)].to_string())
            }
        }
    }

    fn write_counter(&mut self, name: &Atom, style: &CounterStyle) -> String {
        let value = self.innermost(name).map_or(0, |counter| counter.value);
        self.numbers.write(style, value)
    }

    fn write_counters(&mut self, name: &Atom, between: &str, style: &CounterStyle) -> String {
        let all = self.counters.get(name).filter(|all| !all.is_empty());
        let values = all.map_or(vec![0], |all| {
            all.iter().map(|counter| counter.value).collect()
        });
        let texts = values
            .into_iter()
            .map(|value| self.numbers.write(style, value));
        texts.collect::<Vec<_>>().join(between)
    }

    fn visit_pseudo(&mut self, element: &Node, pseudo: usize, depth: usize) {
        let Some(style) = pseudo_style(element, pseudo) else {
            return;
        };
        self.change(&style, None, depth);
        let texts = self.write_content(&style, element);
        if !texts.is_empty() {
            self.counted.texts.insert((element.id, pseudo), texts);
        }
    }

    /// The texts for the counters and quotation marks in the `content` of a pseudo-element
    fn write_content(&mut self, style: &ComputedValues, element: &Node) -> Vec<String> {
        let mut texts = Vec::new();
        let Content::Items(content) = &style.get_counters().content else {
            return texts;
        };
        for item in &content.items[..content.alt_start] {
            texts.push(match item {
                ContentItem::Counter(name, style) => self.write_counter(&name.0, style),
                ContentItem::Counters(name, between, style) => {
                    self.write_counters(&name.0, between, style)
                }
                ContentItem::OpenQuote
                | ContentItem::CloseQuote
                | ContentItem::NoOpenQuote
                | ContentItem::NoCloseQuote => self.quote(item, style, element).unwrap_or_default(),
                _ => continue,
            });
        }
        texts
    }

    /// What stands in front of a list item
    fn marker(&mut self, item: &Node, style: &ComputedValues) -> Option<Marker> {
        let guards = StylesheetGuards::same(self.guard);
        let own = self.doc.stylist.lazily_compute_pseudo_element_style(
            &guards,
            BlitzNode(item),
            &PseudoElement::Marker,
            RuleInclusion::All,
            style,
            true,
            None,
        );
        if let Some(own) = own {
            match own.get_counters().content {
                Content::None => return None,
                Content::Normal => {}
                Content::Items(_) => {
                    let texts = self.write_content(&own, item);
                    let parts = parts(&own, &texts).into_iter().map(|part| match part {
                        Part::Text(text) => text,
                        Part::Picture(_) => String::new(),
                    });
                    let text = Some(parts.collect::<String>()).filter(|text| !text.is_empty());
                    return text.map(Marker::String);
                }
            }
        }
        let list_item = self.list_item.clone();
        let value = self
            .innermost(&list_item)
            .map_or(0, |counter| counter.value);
        self.numbers
            .marker(&style.get_list().list_style_type.0, value)
    }

    fn visit(&mut self, node: &Node, depth: usize) {
        let Some(style) = node
            .primary_styles()
            .filter(|style| !style.get_box().display.is_none())
        else {
            return;
        };
        self.change(&style, Some(node), depth);
        if style.get_box().display.is_list_item() {
            let marker = self.marker(node, &style);
            self.counted
                .markers
                .extend(marker.map(|marker| (node.id, marker)));
        }
        if !hides_inside(node) {
            self.visit_pseudo(node, BEFORE, depth + 1);
            for child in node
                .children
                .iter()
                .filter_map(|id| self.doc.nodes.get(*id))
            {
                self.visit(child, depth + 1);
            }
            self.visit_pseudo(node, AFTER, depth + 1);
        }
        self.leave(depth);
    }
}

impl BaseDocument {
    /// Counts again if boxes have changed. Everything that shows another number is then made again.
    pub(crate) fn count(&mut self, root: NodeId) {
        let damage = self.propagate_damage_flags(root);
        if !damage.intersects(CONSTRUCT_BOX | CONSTRUCT_FC | CONSTRUCT_DESCENDENT) {
            return;
        }
        let counted = {
            let guard = self.guard.read();
            let mut count = Count {
                doc: self,
                guard: &guard,
                numbers: AllNumbers::new(&self.stylist, &guard),
                counters: HashMap::new(),
                created: Vec::new(),
                list_item: Atom::from("list-item"),
                quotes: 0,
                counted: Counted::default(),
            };
            count.visit(&self.nodes[root], 0);
            count.counted
        };
        let old = std::mem::replace(&mut self.counted, counted);
        let mut changed = Vec::new();
        for (place, texts) in &self.counted.texts {
            if old.texts.get(place) != Some(texts) {
                let (element, pseudo) = *place;
                let node = self.nodes.get(element);
                let pseudo = node.and_then(|node| match pseudo {
                    BEFORE => node.before(),
                    _ => node.after(),
                });
                changed.push(pseudo.unwrap_or(element));
            }
        }
        for (item, marker) in &self.counted.markers {
            if old.markers.get(item) != Some(marker) {
                changed.push(*item);
            }
        }
        if changed.is_empty() {
            return;
        }
        for id in changed {
            self.damage_as_shown(id);
        }
        self.propagate_damage_flags(root);
    }

    /// Has the box of an element made again while slots are filled.
    fn damage_as_shown(&mut self, id: NodeId) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        node.insert_damage(ALL_DAMAGE);
        let mut next = Some(id);
        while let Some(id) = next {
            next = self.nodes.get(id).and_then(|node| self.shown_parent(node));
            if let Some(slot) = next
                .and_then(|id| self.nodes.get(id))
                .filter(|node| node.is_slot())
            {
                slot.mark_damaged();
            }
        }
    }
}
