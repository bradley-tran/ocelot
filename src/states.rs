//! What state elements are in, such as empty, wrong or in use, for the rules of a page that only count then.
//! The style engine remembers these, but it does not know what someone has entered.

use std::collections::{HashMap, HashSet};

use blitz_dom::{BaseDocument, Node, NodeId};
use style::invalidation::element::restyle_hints::RestyleHint;
use stylo_dom::ElementState;

use crate::address::percent_decode;
use crate::dom::{around, attr, inside, near, shown_around, tag, tree_of};
use crate::faults::{Group, has_hint, has_range, is_checked_over, is_typed_in, kind};
use crate::forms::{self, Entered};
use crate::slots::SHADOW;

const USABLE: ElementState = ElementState::DISABLED.union(ElementState::ENABLED);
const WRITABLE: ElementState = ElementState::READWRITE.union(ElementState::READONLY);
const RIGHT: ElementState = ElementState::VALID.union(ElementState::INVALID);
const SHOWN_RIGHT: ElementState = ElementState::USER_VALID.union(ElementState::USER_INVALID);
const WITHIN_RANGE: ElementState = ElementState::INRANGE.union(ElementState::OUTOFRANGE);
const FOCUSED: ElementState = ElementState::FOCUS
    .union(ElementState::FOCUS_WITHIN)
    .union(ElementState::FOCUSRING);

/// Whether a selector may ask for a state that [`settle`] works out.
pub fn asks_for_states(selector: &str) -> bool {
    const PARTS: [&str; 9] = [
        "-range",
        "-shown",
        "checked",
        "default",
        "disabled",
        "enabled",
        "indeterminate",
        "read-",
        "valid",
    ];
    selector.contains(':') && PARTS.iter().any(|part| selector.contains(part))
}

/// Whether states can depend on an element.
pub fn matters(node: &Node) -> bool {
    let is_part = matches!(
        tag(node),
        "button"
            | "fieldset"
            | "form"
            | "input"
            | "optgroup"
            | "option"
            | "progress"
            | "select"
            | "textarea"
    );
    is_part || forms::is_component(node) || attr(node, "contenteditable").is_some()
}

/// Whether states can depend on what is in an element, whatever that is.
pub fn matters_inside(node: &Node) -> bool {
    let is_writable = |state: ElementState| state.contains(ElementState::READWRITE);
    let state = node.element_data().map(|element| element.element_state);
    matches!(tag(node), "option" | "textarea") || state.is_some_and(is_writable)
}

/// Whether states can depend on an attribute.
pub fn matters_as_attr(node: &Node, name: &str) -> bool {
    #[rustfmt::skip]
    const NAMES: [&str; 19] = [
        "checked", "contenteditable", "disabled", "form", "max", "maxlength", "min", "minlength", "multiple",
        "name", "pattern", "placeholder", "readonly", "required", "selected", "size", "step", "type", "value",
    ];
    NAMES.contains(&name) && matters(node) || (name == "id" && tag(node) == "form")
}

/// Makes the states of the elements in a tree match what is on the page and what someone has entered. Gives
/// the ones that have changed somewhere.
pub fn settle(doc: &mut BaseDocument, entered: &Entered, root: NodeId) -> ElementState {
    let mut changed = ElementState::empty();
    for found in Survey::new(doc, entered, root).found {
        changed |= doc.set_states(found.node, found.states, found.now);
    }
    changed
}

/// Makes the next layout look at the styles of the whole page. Blitz only does that for what has changed,
/// which misses what `:has()` makes of the elements around it.
pub fn restyle(doc: &mut BaseDocument) {
    if let Some(root) = doc.try_root_element().map(|root| root.id)
        && let Some(root) = doc.get_node_mut(root)
    {
        root.set_restyle_hint(RestyleHint::restyle_subtree());
    }
}

/// Which of some states an element is in.
struct Found {
    node: NodeId,
    states: ElementState,
    now: ElementState,
}

/// Looks through a tree of elements. This does not change them, because one can depend on many others.
struct Survey<'a> {
    doc: &'a BaseDocument,
    entered: &'a Entered,
    found: Vec<Found>,
    /// The menu of the last option, and what is chosen there
    menu: Option<(NodeId, Vec<NodeId>)>,
}

/// The radio buttons that belong together have the same form and the same name. Without a form, they have
/// to be in the same component.
type GroupName<'a> = (Option<NodeId>, &'a str);

impl<'a> Survey<'a> {
    fn new(doc: &'a BaseDocument, entered: &'a Entered, root: NodeId) -> Self {
        let mut survey = Self {
            doc,
            entered,
            found: Vec::new(),
            menu: None,
        };
        let mut controls = Vec::new();
        // Forms and the groups in them are as good as their controls.
        let mut holders = Vec::new();
        // Each with whether the user can write in the element around it
        let mut rest = vec![(root, false)];
        while let Some((id, mut is_open)) = rest.pop() {
            let Some(node) = doc.get_node(id) else {
                continue;
            };
            if node.element_data().is_some() {
                is_open = match attr(node, "contenteditable") {
                    Some(value) => !value.eq_ignore_ascii_case("false"),
                    None => is_open && tag(node) != SHADOW,
                };
                let is_field = matches!(tag(node), "input" | "textarea");
                let is_writable = is_open || (is_field && is_writable(doc, node));
                survey.note_one_of(node, WRITABLE, is_writable);
                match tag(node) {
                    "button" | "input" | "select" | "textarea" => controls.push(node),
                    "fieldset" | "form" => holders.push(node),
                    "optgroup" | "option" => survey.look_at_option(node),
                    "progress" => {
                        let is_unknown = attr(node, "value").is_none();
                        survey.note(node, ElementState::INDETERMINATE, is_unknown);
                    }
                    _ if forms::is_component(node) => controls.push(node),
                    _ => {}
                }
            }
            rest.extend(node.children.iter().rev().map(|child| (*child, is_open)));
        }
        let wrong = survey.look_at_controls(&controls);
        for holder in holders {
            survey.note_one_of(holder, RIGHT, !wrong.contains(&holder.id));
            if tag(holder) == "fieldset" {
                survey.note_one_of(holder, USABLE, forms::is_disabled(doc, holder));
            }
        }
        survey
    }

    fn note(&mut self, node: &Node, states: ElementState, is_on: bool) {
        self.found.push(Found {
            node: node.id,
            states,
            now: if is_on { states } else { ElementState::empty() },
        });
    }

    /// Notes one of two states that exclude each other.
    fn note_one_of(&mut self, node: &Node, states: ElementState, is_first: bool) {
        let first = match states {
            USABLE => ElementState::DISABLED,
            WRITABLE => ElementState::READWRITE,
            RIGHT => ElementState::VALID,
            SHOWN_RIGHT => ElementState::USER_VALID,
            _ => ElementState::INRANGE,
        };
        self.found.push(Found {
            node: node.id,
            states,
            now: if is_first { first } else { states - first },
        });
    }

    fn look_at_option(&mut self, node: &Node) {
        self.note_one_of(node, USABLE, !forms::is_choosable(self.doc, node.id));
        if tag(node) == "option" {
            let is_default = attr(node, "selected").is_some();
            self.note(node, ElementState::DEFAULT, is_default);
            let is_chosen = self.is_chosen(node);
            self.note(node, ElementState::CHECKED, is_chosen);
        }
    }

    fn is_chosen(&mut self, option: &Node) -> bool {
        let menu = around(self.doc, option.id).find(|node| tag(node) == "select");
        let Some(menu) = menu else { return false };
        if self.menu.as_ref().is_none_or(|(id, _)| *id != menu.id) {
            self.menu = Some((menu.id, self.entered.chosen(self.doc, menu)));
        }
        let mut chosen = self.menu.iter().flat_map(|(_, chosen)| chosen);
        chosen.any(|id| *id == option.id)
    }

    /// Gives the forms and groups that something is wrong in.
    fn look_at_controls(&mut self, controls: &[&'a Node]) -> HashSet<NodeId> {
        let (doc, entered) = (self.doc, self.entered);
        let owners: Vec<_> = controls
            .iter()
            .map(|node| forms::owner(doc, node))
            .collect();
        let mut groups: HashMap<GroupName, Group> = HashMap::new();
        for (node, owner) in controls.iter().zip(&owners) {
            if let Some(name) = group_name(doc, node, *owner) {
                groups.entry(name).or_default().add(node);
            }
        }
        let (mut wrong, mut have_button) = (HashSet::new(), HashSet::new());
        for (node, owner) in controls.iter().zip(owners) {
            let kind = kind(node);
            self.note_one_of(node, USABLE, forms::is_disabled(doc, node));
            let group = group_name(doc, node, owner).and_then(|name| groups.get(&name));
            let group = group.copied().unwrap_or_else(|| {
                let mut group = Group::default();
                group.add(node);
                group
            });
            match kind {
                "checkbox" | "radio" => {
                    let is_default = attr(node, "checked").is_some();
                    self.note(node, ElementState::DEFAULT, is_default);
                    if kind == "radio" {
                        self.note(node, ElementState::INDETERMINATE, !group.is_picked);
                    }
                }
                "submit" | "image" => {
                    let is_first = owner.is_some_and(|owner| have_button.insert(owner));
                    self.note(node, ElementState::DEFAULT, is_first);
                }
                "select" => {}
                _ => {
                    let shows_hint = has_hint(kind)
                        && attr(node, "placeholder").is_some_and(|hint| !hint.is_empty())
                        && entered.text(node).is_empty();
                    self.note(node, ElementState::PLACEHOLDER_SHOWN, shows_hint);
                }
            }

            if !is_checked_over(doc, node) {
                self.note(node, RIGHT | SHOWN_RIGHT | WITHIN_RANGE, false);
                continue;
            }
            let faults = entered.faults(doc, node, group);
            self.note_one_of(node, RIGHT, faults.is_empty());
            // Whether a component shows that something is wrong is up to itself.
            if entered.has_left(node.id) && !forms::is_component(node) {
                self.note_one_of(node, SHOWN_RIGHT, faults.is_empty());
            } else {
                self.note(node, SHOWN_RIGHT, false);
            }
            if has_range(node) {
                let is_within = !faults.iter().any(|fault| fault.is_about_range());
                self.note_one_of(node, WITHIN_RANGE, is_within);
            } else {
                self.note(node, WITHIN_RANGE, false);
            }
            if !faults.is_empty() {
                wrong.extend(owner);
                let groups = near(doc, node.id).filter(|node| tag(node) == "fieldset");
                wrong.extend(groups.map(|group| group.id));
            }
        }
        wrong
    }
}

fn is_writable(doc: &BaseDocument, field: &Node) -> bool {
    is_typed_in(kind(field)) && attr(field, "readonly").is_none() && !forms::is_disabled(doc, field)
}

/// Nothing for what is not a radio button or stands alone.
fn group_name<'a>(
    doc: &BaseDocument,
    node: &'a Node,
    owner: Option<NodeId>,
) -> Option<GroupName<'a>> {
    let name = attr(node, "name").filter(|name| !name.is_empty() && kind(node) == "radio");
    name.map(|name| (owner.or_else(|| tree_of(doc, node.id)), name))
}

/// The element that the user works in, and the one that the address names.
#[derive(Default)]
pub struct Places {
    /// The first one, and whether the page should show that they are there
    focus: Option<(NodeId, bool)>,
    /// That one and those around it
    path: Vec<NodeId>,
    target: Option<NodeId>,
}

impl Places {
    pub fn set_focus(&mut self, focus: Option<(NodeId, bool)>) {
        self.focus = focus;
    }

    /// Makes the states match, also if elements have moved. Gives the ones that have changed.
    pub fn settle(&mut self, doc: &mut BaseDocument) -> ElementState {
        let is_there = |id: NodeId| {
            doc.get_node(id)
                .is_some_and(|node| node.flags.is_in_document())
        };
        self.focus = self.focus.filter(|(id, _)| is_there(*id));
        let mut path = Vec::new();
        let mut states = Vec::new();
        if let Some((focus, is_visible)) = self.focus {
            let mut own = ElementState::FOCUS | ElementState::FOCUS_WITHIN;
            own.set(ElementState::FOCUSRING, is_visible);
            path.push(focus);
            path.extend(shown_around(doc, focus).map(|node| node.id));
            states.resize(path.len(), ElementState::FOCUS_WITHIN);
            states[0] = own;
        }
        let mut changed = ElementState::empty();
        let old = std::mem::take(&mut self.path).into_iter();
        for node in old.filter(|node| !path.contains(node)) {
            changed |= doc.set_states(node, FOCUSED, ElementState::empty());
        }
        for (node, now) in path.iter().zip(states) {
            changed |= doc.set_states(*node, FOCUSED, now);
        }
        self.path = path;
        changed
    }

    /// Goes by a new address. Takes the part after the `#`.
    pub fn aim(&mut self, doc: &mut BaseDocument, fragment: Option<&str>) -> ElementState {
        let target = fragment.and_then(|fragment| find_part(doc, fragment));
        self.set_target(doc, target)
    }

    pub fn set_target(&mut self, doc: &mut BaseDocument, target: Option<NodeId>) -> ElementState {
        const TARGET: ElementState = ElementState::URLTARGET;
        let mut changed = ElementState::empty();
        if let Some(old) =
            std::mem::replace(&mut self.target, target).filter(|old| Some(*old) != target)
        {
            changed |= doc.set_states(old, TARGET, ElementState::empty());
        }
        if let Some(new) = target {
            changed |= doc.set_states(new, TARGET, TARGET);
        }
        changed
    }
}

/// The element that the end of an address names.
fn find_part(doc: &BaseDocument, fragment: &str) -> Option<NodeId> {
    let find = |name: &str| {
        let named = || {
            let mut links = inside(doc, doc.root_node().id).filter(|node| tag(node) == "a");
            links.find(|node| attr(node, "name") == Some(name))
        };
        doc.get_element_by_id(name)
            .or_else(|| named().map(|node| node.id))
    };
    if fragment.is_empty() {
        return None;
    }
    let decoded = String::from_utf8_lossy(&percent_decode(fragment)).into_owned();
    find(fragment).or_else(|| find(&decoded))
}
