//! Form controls: what they do, what the user has entered in them, and what a form sends.

use std::collections::{HashMap, HashSet};

use blitz_dom::{BaseDocument, Node, NodeId};
use blitz_traits::net::{Body, Method, Request};
use encoding_rs::Encoding;
use serde::{Deserialize, Serialize};
use stylo_dom::ElementState;
use url::{Url, form_urlencoded};

use crate::charset::Charset;
use crate::dom::{around, attr, inside, named_near, near, plain_text, tag, tree_of};
use crate::faults::Patterns;
use crate::page::Place;
use crate::toggles::Said;
use crate::wire::{FileWish, Upload};

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Control {
    Text {
        multiline: bool,
        masked: bool,
    },
    Check,
    Radio,
    Select,
    File,
    Submit,
    Reset,
    /// The heading of a part of the page that can be opened and closed.
    Summary,
}

impl Control {
    /// Gives nothing for controls that only a script could respond to.
    pub fn of(node: &Node) -> Option<Self> {
        let kind = attr(node, "type").unwrap_or_default().to_ascii_lowercase();
        Some(match (tag(node), kind.as_str()) {
            ("textarea", _) => Self::Text {
                multiline: true,
                masked: false,
            },
            ("select", _) => Self::Select,
            ("summary", _) => Self::Summary,
            ("input" | "button", "reset") => Self::Reset,
            ("input" | "button", "button") | ("input", "hidden") => return None,
            ("button", _) | ("input", "submit" | "image") => Self::Submit,
            ("input", "checkbox") => Self::Check,
            ("input", "radio") => Self::Radio,
            ("input", "file") => Self::File,
            ("input", _) => Self::Text {
                multiline: false,
                masked: kind == "password",
            },
            _ => return None,
        })
    }

    /// Whether an `input` is a picture that works as a button.
    fn is_picture(input: &Node) -> bool {
        attr(input, "type").is_some_and(|kind| kind.eq_ignore_ascii_case("image"))
    }
}

/// Whether this is a component of the page that works as a field of a form.
pub fn is_component(node: &Node) -> bool {
    node.flags.is_field()
}

/// The control that picking this element operates, if any. For a label, that is the box it belongs
/// to, because pages often hide the box itself and only show the label.
pub fn target(doc: &BaseDocument, node: &Node) -> Option<NodeId> {
    if tag(node) == "label" {
        let control = labelled(doc, node)?;
        let is_box = matches!(
            Control::of(control),
            Some(Control::Check | Control::Radio | Control::File)
        );
        let is_usable = (is_box || is_component(control)) && !is_disabled(doc, control);
        return is_usable.then_some(control.id);
    }
    let usable = match Control::of(node)? {
        Control::Submit | Control::Reset => owner(doc, node).is_some(),
        Control::Summary => details(doc, node).is_some(),
        Control::Text { .. } => attr(node, "readonly").is_none(),
        _ => true,
    };
    (usable && !is_disabled(doc, node)).then_some(node.id)
}

/// The control that a label belongs to.
pub fn labelled<'a>(doc: &'a BaseDocument, label: &Node) -> Option<&'a Node> {
    if let Some(id) = attr(label, "for") {
        return named_near(doc, label, id);
    }
    let tree = tree_of(doc, label.id);
    let is_control = |node: &&Node| Control::of(node).is_some() || is_component(node);
    let mut controls = inside(doc, label.id).filter(is_control);
    controls.find(|control| tree_of(doc, control.id) == tree)
}

/// The form that a control belongs to.
pub fn owner(doc: &BaseDocument, control: &Node) -> Option<NodeId> {
    let named = attr(control, "form")
        .and_then(|id| named_near(doc, control, id))
        .filter(|node| tag(node) == "form");
    named
        .or_else(|| near(doc, control.id).find(|node| tag(node) == "form"))
        .map(|form| form.id)
}

/// The name of the window that shows what a link leads to, or the answer to the form of a control.
/// Empty if that is the one that they are in.
pub fn window(doc: &BaseDocument, id: NodeId) -> String {
    let Some(node) = doc.get_node(id) else {
        return String::new();
    };
    let own = match tag(node) {
        "a" | "area" | "form" => attr(node, "target"),
        _ => attr(node, "formtarget").or_else(|| {
            let form = doc.get_node(owner(doc, node)?)?;
            attr(form, "target")
        }),
    };
    let child = |node: &Node, name: &'static str| {
        let children = node.children.iter().filter_map(|id| doc.get_node(*id));
        children.filter(move |child| tag(child) == name).collect()
    };
    let for_all = || {
        let heads: Vec<&Node> = child(doc.try_root_element()?, "head");
        let bases: Vec<&Node> = child(heads.first()?, "base");
        bases.iter().find_map(|base| attr(base, "target"))
    };
    let window = own.or_else(for_all).unwrap_or_default();
    window.trim().to_owned()
}

/// Everything that belongs to a form, in page order. Scripts only see pictures that are buttons if they
/// ask for them.
pub fn controls(doc: &BaseDocument, form: NodeId, has_pictures: bool) -> Vec<NodeId> {
    let is_picture = |node: &Node| tag(node) == "input" && Control::is_picture(node);
    inside(doc, doc.root_node().id)
        .filter(|node| {
            let is_native = matches!(
                tag(node),
                "button" | "fieldset" | "input" | "object" | "output" | "select" | "textarea"
            );
            is_native || is_component(node)
        })
        .filter(|node| (has_pictures || !is_picture(node)) && owner(doc, node) == Some(form))
        .map(|node| node.id)
        .collect()
}

/// The part of the page that this heading opens and closes.
fn details(doc: &BaseDocument, summary: &Node) -> Option<NodeId> {
    let parent = doc.get_node(summary.parent?)?;
    (tag(parent) == "details").then_some(parent.id)
}

/// Whether the page does not let the user use a control. Other elements always work.
pub fn is_disabled(doc: &BaseDocument, control: &Node) -> bool {
    let is_native = matches!(
        tag(control),
        "button" | "fieldset" | "input" | "select" | "textarea"
    );
    if !is_native && !is_component(control) {
        return false;
    }
    if attr(control, "disabled").is_some() {
        return true;
    }
    // A disabled group disables everything in it except what is in its heading.
    let mut in_legend = false;
    for node in near(doc, control.id) {
        match tag(node) {
            "legend" => in_legend = true,
            "fieldset" if attr(node, "disabled").is_some() && !in_legend => return true,
            "fieldset" => in_legend = false,
            _ => {}
        }
    }
    false
}

pub fn is_checked(node: &Node) -> bool {
    node.element_data()
        .is_some_and(|element| element.element_state.contains(ElementState::CHECKED))
}

/// Changes a checkbox, picks a radio button, or opens or closes a part of the page. The page has to
/// be laid out again afterwards.
pub fn toggle(doc: &mut BaseDocument, id: NodeId) {
    let Some(node) = doc.get_node(id) else { return };
    let mut changes = Vec::new();
    match Control::of(node) {
        Some(Control::Check) => changes.push((id, !is_checked(node))),
        Some(Control::Radio) => {
            changes.push((id, true));
            changes.extend(rivals(doc, node).map(|other| (other.id, false)));
        }
        Some(Control::Summary) => {
            if let Some(details) = details(doc, node) {
                doc.toggle_details_open(details);
            }
        }
        _ => {}
    }
    check(doc, changes);
}

/// The other radio buttons of which only one can be picked. Other controls have none.
pub fn rivals<'a>(doc: &'a BaseDocument, button: &'a Node) -> impl Iterator<Item = &'a Node> {
    let is_radio = Control::of(button) == Some(Control::Radio);
    let name = attr(button, "name").filter(|name| is_radio && !name.is_empty());
    // The ones in other components have nothing to do with it.
    let (form, tree) = (owner(doc, button), tree_of(doc, button.id));
    let all = name.map(|name| (name, inside(doc, doc.root_node().id)));
    all.into_iter().flat_map(move |(name, all)| {
        all.filter(move |other| {
            other.id != button.id
                && Control::of(other) == Some(Control::Radio)
                && attr(other, "name") == Some(name)
                && owner(doc, other) == form
                && tree_of(doc, other.id) == tree
        })
    })
}

/// Checks or clears a box. Picking a radio button clears the others of its group.
pub fn set_checked(doc: &mut BaseDocument, id: NodeId, checked: bool) {
    let is_radio = doc
        .get_node(id)
        .is_some_and(|node| Control::of(node) == Some(Control::Radio));
    if is_radio && checked {
        toggle(doc, id);
    } else {
        check(doc, vec![(id, checked)]);
    }
}

fn check(doc: &mut BaseDocument, changes: Vec<(NodeId, bool)>) {
    for (id, checked) in changes {
        doc.snapshot_node_and(id, ElementState::CHECKED, |node| {
            if let Some(element) = node.element_data_mut() {
                element.set_checkbox_input_checked(checked);
            }
            node.mark_ancestors_dirty();
        });
    }
}

/// One line of a menu.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Choice {
    #[serde(with = "crate::dom::id")]
    pub id: NodeId,
    pub label: String,
}

pub fn options<'a>(doc: &'a BaseDocument, select: &Node) -> impl Iterator<Item = &'a Node> {
    inside(doc, select.id).filter(|node| tag(node) == "option")
}

/// What a form sends for an option.
pub fn value_of(option: &Node) -> String {
    attr(option, "value").map_or_else(|| plain_text(option), str::to_owned)
}

/// Everything a menu offers, including what cannot be chosen.
pub fn choices(doc: &BaseDocument, select: &Node) -> Vec<Choice> {
    options(doc, select)
        .map(|node| Choice {
            id: node.id,
            label: attr(node, "label")
                .filter(|label| !label.is_empty())
                .map_or_else(|| plain_text(node), str::to_owned),
        })
        .collect()
}

pub fn is_choosable(doc: &BaseDocument, option: NodeId) -> bool {
    let is_disabled = |node: &Node| attr(node, "disabled").is_some();
    !doc.get_node(option).is_some_and(is_disabled)
        && !around(doc, option)
            .take_while(|node| tag(node) == "optgroup")
            .any(is_disabled)
}

pub fn takes_several(control: &Node) -> bool {
    attr(control, "multiple").is_some()
}

impl FileWish {
    /// What a file field wants.
    pub fn of(field: &Node) -> Self {
        Self {
            field: field.id,
            several: takes_several(field),
            accept: attr(field, "accept").unwrap_or_default().to_owned(),
        }
    }
}

/// What the user has entered, for each control that no longer has its original value. Blitz keeps
/// track of checkboxes itself, because styles can depend on them.
#[derive(Default)]
pub struct Entered {
    texts: HashMap<NodeId, String>,
    chosen: HashMap<NodeId, Vec<NodeId>>,
    files: HashMap<NodeId, Vec<Upload>>,
    /// The fields whose text comes from the user and not from a script
    typed: HashSet<NodeId>,
    /// The controls that the user is done with, so that pages can show what is wrong there
    left: HashSet<NodeId>,
    /// The controls that a script has found something wrong with
    rejected: HashSet<NodeId>,
    /// What the scripts of components say about them
    said: HashMap<NodeId, Said>,
    pub patterns: Patterns,
}

/// One name and value that a form sends.
struct Pair<'a> {
    name: String,
    value: Value<'a>,
}

enum Value<'a> {
    Text(String),
    /// Nothing if the user has not chosen any.
    File(Option<&'a Upload>),
}

impl Entered {
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty() && self.chosen.is_empty() && self.files.is_empty()
    }

    pub fn text(&self, node: &Node) -> String {
        if let Some(text) = self.texts.get(&node.id) {
            return text.clone();
        }
        if tag(node) == "textarea" {
            return node.text_content().replace("\r\n", "\n");
        }
        attr(node, "value")
            .unwrap_or_default()
            .replace(['\r', '\n'], "")
    }

    pub fn set_text(&mut self, field: NodeId, text: String) {
        self.texts.insert(field, text);
        self.typed.remove(&field);
    }

    /// The same for a text that the user has typed.
    pub fn type_text(&mut self, field: NodeId, text: String) {
        self.set_text(field, text);
        self.typed.insert(field);
    }

    pub fn is_typed(&self, field: NodeId) -> bool {
        self.typed.contains(&field)
    }

    /// Notes that the user has gone on from these, or has tried to send them.
    pub fn leave(&mut self, controls: impl IntoIterator<Item = NodeId>) {
        self.left.extend(controls);
    }

    pub fn has_left(&self, control: NodeId) -> bool {
        self.left.contains(&control)
    }

    pub fn is_rejected(&self, control: NodeId) -> bool {
        self.rejected.contains(&control)
    }

    /// Notes whether a script has found something wrong.
    pub fn set_rejected(&mut self, control: NodeId, is_rejected: bool) {
        if is_rejected {
            self.rejected.insert(control);
        } else {
            self.rejected.remove(&control);
        }
    }

    /// What the script of a component says about it.
    pub fn said(&self, component: NodeId) -> Option<&Said> {
        self.said.get(&component)
    }

    pub fn set_said(&mut self, component: NodeId, said: Said) {
        self.said.insert(component, said);
    }

    /// A field's text, unless it is still the original one.
    pub fn changed_text(&self, field: &Node) -> Option<String> {
        self.texts.get(&field.id).cloned()
    }

    /// The options that are chosen in a menu.
    pub fn chosen(&self, doc: &BaseDocument, select: &Node) -> Vec<NodeId> {
        let options: Vec<&Node> = options(doc, select).collect();
        if let Some(chosen) = self.chosen.get(&select.id) {
            // Scripts can take away options.
            let is_there = |id: &&NodeId| options.iter().any(|option| option.id == **id);
            let chosen: Vec<_> = chosen.iter().filter(is_there).copied().collect();
            if !chosen.is_empty() || takes_several(select) {
                return chosen;
            }
        }
        let is_selected = |option: &&&Node| attr(option, "selected").is_some();
        let mut selected = options.iter().filter(is_selected).map(|option| option.id);
        if takes_several(select) {
            return selected.collect();
        }
        let first = || {
            let mut ids = options.iter().map(|option| option.id);
            ids.find(|id| is_choosable(doc, *id))
        };
        selected.next_back().or_else(first).into_iter().collect()
    }

    pub fn set_chosen(&mut self, select: NodeId, options: Vec<NodeId>) {
        self.chosen.insert(select, options);
    }

    /// The files that the user has chosen in a field.
    pub fn files(&self, field: &Node) -> &[Upload] {
        self.files.get(&field.id).map_or(&[], Vec::as_slice)
    }

    pub fn set_files(&mut self, field: NodeId, files: Vec<Upload>) {
        self.files.insert(field, files);
    }

    /// Forgets the controls that no longer exist.
    pub fn forget(&mut self, doc: &BaseDocument) {
        self.texts.retain(|id, _| doc.get_node(*id).is_some());
        self.chosen.retain(|id, _| doc.get_node(*id).is_some());
        self.files.retain(|id, _| doc.get_node(*id).is_some());
        self.said.retain(|id, _| doc.get_node(*id).is_some());
        for noted in [&mut self.typed, &mut self.left, &mut self.rejected] {
            noted.retain(|id| doc.get_node(*id).is_some());
        }
    }

    /// Chooses an option, or takes it back if the menu allows several and has it already.
    pub fn choose(&mut self, doc: &BaseDocument, select: &Node, option: NodeId) {
        let mut chosen = vec![option];
        if takes_several(select) {
            // Forms send the choices in page order, whatever order they were picked in.
            let before = self.chosen(doc, select);
            chosen = options(doc, select).map(|option| option.id).collect();
            chosen.retain(|id| before.contains(id) != (*id == option));
        }
        self.chosen.insert(select.id, chosen);
    }

    /// Gives every control in a form its original value again.
    pub fn reset(&mut self, doc: &mut BaseDocument, form: NodeId) {
        let mut changes = Vec::new();
        for node in inside(doc, doc.root_node().id) {
            let Some(control) = Control::of(node).filter(|_| owner(doc, node) == Some(form)) else {
                continue;
            };
            self.texts.remove(&node.id);
            self.chosen.remove(&node.id);
            self.files.remove(&node.id);
            self.typed.remove(&node.id);
            self.left.remove(&node.id);
            if matches!(control, Control::Check | Control::Radio) {
                changes.push((node.id, attr(node, "checked").is_some()));
            }
        }
        check(doc, changes);
    }

    /// What to ask the server for when the user sends a form, either with one of its buttons or by
    /// pressing Enter in one of its fields.
    pub fn send(
        &self,
        doc: &BaseDocument,
        page: (&Url, Charset),
        control: NodeId,
    ) -> Result<Request, String> {
        let form = doc
            .get_node(control)
            .and_then(|control| owner(doc, control))
            .ok_or("This field is not part of a form, so it cannot be sent")?;
        let is_button =
            |node: &&Node| Control::of(node) == Some(Control::Submit) && !is_disabled(doc, node);
        let button = doc.get_node(control).filter(is_button);
        let button = button.map(|button| button.id);
        let button = button.or_else(|| default_button(doc, form));
        let pairs = self.pairs(doc, form, button, charset(doc, form, page.1));
        request(doc, page, form, button, pairs)
    }

    /// What a form sends, in the order of the page.
    fn pairs(
        &self,
        doc: &BaseDocument,
        form: NodeId,
        button: Option<NodeId>,
        charset: Charset,
    ) -> Vec<Pair<'_>> {
        let mut pairs = Vec::new();
        for node in inside(doc, doc.root_node().id) {
            let is_control = matches!(tag(node), "input" | "button" | "select" | "textarea");
            if !is_control || owner(doc, node) != Some(form) || is_disabled(doc, node) {
                continue;
            }
            if near(doc, node.id).any(|node| tag(node) == "datalist") {
                continue;
            }
            let name = attr(node, "name").unwrap_or_default();
            let value = attr(node, "value");
            let is_kind =
                |kind| attr(node, "type").is_some_and(|value| value.eq_ignore_ascii_case(kind));
            let mut add = |name: &str, value: &str| {
                pairs.push(Pair {
                    name: with_crlf(name),
                    value: Value::Text(with_crlf(value)),
                });
            };
            // A picture used as a button sends where it was clicked, whether it has a name or not.
            if is_kind("image") && button == Some(node.id) {
                let prefix = if name.is_empty() {
                    String::new()
                } else {
                    format!("{name}.")
                };
                add(&format!("{prefix}x"), "0");
                add(&format!("{prefix}y"), "0");
                continue;
            }
            if name.is_empty() {
                continue;
            }
            match Control::of(node) {
                Some(Control::Text { .. }) => add(name, &self.text(node)),
                Some(Control::Check | Control::Radio) if is_checked(node) => {
                    add(name, value.unwrap_or("on"));
                }
                Some(Control::Select) => {
                    let chosen = self.chosen(doc, node);
                    for option in chosen.into_iter().filter(|id| is_choosable(doc, *id)) {
                        if let Some(option) = doc.get_node(option) {
                            add(name, &value_of(option));
                        }
                    }
                }
                Some(Control::Submit) if button == Some(node.id) => {
                    add(name, value.unwrap_or_default());
                }
                Some(Control::File) => {
                    let mut files: Vec<_> = self.files(node).iter().map(Some).collect();
                    if files.is_empty() {
                        files.push(None);
                    }
                    pairs.extend(files.into_iter().map(|file| Pair {
                        name: with_crlf(name),
                        value: Value::File(file),
                    }));
                }
                None if is_kind("hidden") && name.eq_ignore_ascii_case("_charset_") => {
                    add(name, charset.name());
                }
                None if is_kind("hidden") => add(name, value.unwrap_or_default()),
                _ => {}
            }
        }
        pairs
    }
}

/// What a script wants a form to send.
pub enum Entry {
    Text(String),
    File(Upload),
}

/// What to ask the server for to send this with a form.
pub fn send(
    doc: &BaseDocument,
    page: (&Url, Charset),
    form: NodeId,
    button: Option<NodeId>,
    entries: &[(String, Entry)],
) -> Result<Request, String> {
    let pairs = entries.iter().map(|(name, entry)| Pair {
        name: with_crlf(name),
        value: match entry {
            Entry::Text(text) => Value::Text(with_crlf(text)),
            Entry::File(file) => Value::File(Some(file)),
        },
    });
    request(doc, page, form, button, pairs.collect())
}

/// The character set that a form is sent in. Servers expect the letters in the same form as they are on the
/// page, or as it asks for.
pub fn charset(doc: &BaseDocument, form: NodeId, page: Charset) -> Charset {
    let form = doc.get_node(form);
    let wanted = form.and_then(|form| attr(form, "accept-charset"));
    let mut wanted = wanted
        .unwrap_or_default()
        .split([' ', '\t', '\n', '\r', ',']);
    let charset = wanted.find_map(|name| Encoding::for_label(name.as_bytes()));
    charset.unwrap_or(page).output_encoding()
}

/// What to ask the server for to send a form with the given button, or without one. Takes the address and
/// character set of the page.
fn request(
    doc: &BaseDocument,
    page: (&Url, Charset),
    form: NodeId,
    button: Option<NodeId>,
    pairs: Vec<Pair>,
) -> Result<Request, String> {
    let form = doc.get_node(form).ok_or("This form no longer exists")?;
    let button = button.and_then(|button| doc.get_node(button));
    // A button can override how its form is sent.
    let setting = |on_button: &str, on_form: &str| {
        button
            .and_then(|button| attr(button, on_button))
            .or(attr(form, on_form))
            .unwrap_or_default()
            .trim()
    };

    let charset = charset(doc, form.id, page.1);
    let mut url = match setting("formaction", "action") {
        "" => {
            let mut url = page.0.clone();
            url.set_fragment(None);
            url
        }
        action => Place {
            page: page.0,
            base: doc.base_url(),
            charset: page.1,
        }
        .resolve(action)?,
    };
    let method = setting("formmethod", "method").to_ascii_lowercase();
    if method == "dialog" {
        return Err("This button only works with JavaScript".into());
    }
    if method != "post" || url.scheme() == "file" {
        url.set_query(Some(&url_encoded(&pairs, charset)));
        return Ok(Request::get(url));
    }

    let is_multipart =
        setting("formenctype", "enctype").eq_ignore_ascii_case("multipart/form-data");
    let (content_type, body) = if is_multipart {
        multipart(&pairs, charset)?
    } else {
        (
            "application/x-www-form-urlencoded".into(),
            url_encoded(&pairs, charset).into_bytes(),
        )
    };
    Ok(post(page.0, url, content_type, body))
}

/// The button that Enter presses in the fields of a form.
pub fn default_button(doc: &BaseDocument, form: NodeId) -> Option<NodeId> {
    let is_button = |node: &&Node| {
        Control::of(node) == Some(Control::Submit)
            && owner(doc, node) == Some(form)
            && !is_disabled(doc, node)
    };
    inside(doc, doc.root_node().id)
        .find(is_button)
        .map(|button| button.id)
}

/// Forms end lines the way HTTP does.
fn with_crlf(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.replace('\n', "\r\n")
}

fn url_encoded(pairs: &[Pair], charset: Charset) -> String {
    // Letters that the character set lacks become their number, as in HTML.
    form_urlencoded::Serializer::new(String::new())
        .encoding_override(Some(&|text| charset.encode(text).0))
        .extend_pairs(pairs.iter().map(|pair| {
            let value = match &pair.value {
                Value::Text(text) => text,
                // This format has no place for what is in a file.
                Value::File(file) => file.map_or("", |file| &file.name),
            };
            (&pair.name, value)
        }))
        .finish()
}

/// The content type and body of a form in the format that forms with files use.
fn multipart(pairs: &[Pair], charset: Charset) -> Result<(String, Vec<u8>), String> {
    // Nothing in the form can be like this by chance.
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "there is no randomness")?;
    let boundary = format!("----OcelotForm{:032x}", u128::from_ne_bytes(random));
    let quoted = |text: &str| {
        let text = text.replace('\r', "%0D").replace('\n', "%0A");
        text.replace('"', "%22")
    };
    let mut body = Vec::new();
    for Pair { name, value } in pairs {
        let (mut about, content) = (
            String::new(),
            match value {
                Value::Text(text) => charset.encode(text).0,
                Value::File(file) => file.map_or(&[][..], |file| &file.content).into(),
            },
        );
        if let Value::File(file) = value {
            let (name, kind) = file.map_or(("", ""), |file| (&file.name, &file.kind));
            let kind = match kind {
                "" => "application/octet-stream",
                kind => kind,
            };
            about = format!("; filename=\"{}\"\r\nContent-Type: {kind}", quoted(name));
        }
        let head = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"{about}\r\n\r\n",
            quoted(name)
        );
        body.extend_from_slice(&charset.encode(&head).0);
        body.extend_from_slice(&content);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok((format!("multipart/form-data; boundary={boundary}"), body))
}

/// A request that sends a form.
pub fn post(page: &Url, url: Url, content_type: String, body: Vec<u8>) -> Request {
    let mut request = Request::get(url);
    request.method = Method::POST;
    request.content_type = Some(content_type);
    request.body = Body::Bytes(body.into());
    // Servers check where a form came from, to refuse the ones that other sites sent.
    let origin = page.origin();
    let headers = [
        ("origin", Some(origin.ascii_serialization())),
        ("referer", referer(page, &request.url)),
    ];
    for (name, value) in headers {
        if let Some(value) = value.and_then(|value| value.parse().ok()) {
            request.headers.insert(name, value);
        }
    }
    request
}

/// The request for a link on a page. Some sites only forward the user to a search result or a file
/// if they know that the link was on a page of their own. Others do not learn where it was.
pub fn follow(page: &Url, target: Url) -> Request {
    let is_same = page.origin() == target.origin();
    let referer = referer(page, &target).filter(|_| is_same);
    let mut request = Request::get(target);
    if let Some(referer) = referer.and_then(|referer| referer.parse().ok()) {
        request.headers.insert("referer", referer);
    }
    request
}

/// The address that a page tells a server the user came from. Other sites only learn the page's
/// site, and connections that anyone can read learn nothing about an encrypted page.
pub fn referer(page: &Url, target: &Url) -> Option<String> {
    if !matches!(page.scheme(), "http" | "https")
        || (page.scheme() == "https" && target.scheme() != "https")
    {
        return None;
    }
    if page.origin() != target.origin() {
        return Some(format!("{}/", page.origin().ascii_serialization()));
    }
    let mut page = page.clone();
    page.set_fragment(None);
    // These only fail for addresses that cannot have a user name.
    let _ = page.set_username("");
    let _ = page.set_password(None);
    Some(page.into())
}

#[cfg(test)]
mod tests;
