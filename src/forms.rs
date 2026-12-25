//! Form controls: what they do, what the user has entered in them, and what a form sends.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, Node, NodeId};
use blitz_traits::net::{Body, Method, Request};
use stylo_dom::ElementState;
use url::{Url, form_urlencoded};

use crate::dom::{around, attr, inside, plain_text, tag};
use crate::page::resolve;

#[derive(Clone, Copy, PartialEq, Debug)]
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
}

/// The control that picking this element operates, if any. For a label, that is the box it belongs
/// to, because pages often hide the box itself and only show the label.
pub fn target(doc: &BaseDocument, node: &Node) -> Option<NodeId> {
    if tag(node) == "label" {
        let control = match attr(node, "for") {
            Some(id) => doc.get_node(doc.get_element_by_id(id)?)?,
            None => inside(doc, node.id).find(|node| Control::of(node).is_some())?,
        };
        let is_box = matches!(Control::of(control), Some(Control::Check | Control::Radio));
        return (is_box && !is_disabled(doc, control)).then_some(control.id);
    }
    let usable = match Control::of(node)? {
        Control::Submit | Control::Reset => owner(doc, node).is_some(),
        Control::Summary => details(doc, node).is_some(),
        Control::Text { .. } => attr(node, "readonly").is_none(),
        _ => true,
    };
    (usable && !is_disabled(doc, node)).then_some(node.id)
}

/// The form that a control belongs to.
pub fn owner(doc: &BaseDocument, control: &Node) -> Option<NodeId> {
    let named = attr(control, "form")
        .and_then(|id| doc.get_node(doc.get_element_by_id(id)?))
        .filter(|node| tag(node) == "form");
    named
        .or_else(|| around(doc, control.id).find(|node| tag(node) == "form"))
        .map(|form| form.id)
}

/// The part of the page that this heading opens and closes.
fn details(doc: &BaseDocument, summary: &Node) -> Option<NodeId> {
    let parent = doc.get_node(summary.parent?)?;
    (tag(parent) == "details").then_some(parent.id)
}

fn is_disabled(doc: &BaseDocument, control: &Node) -> bool {
    if attr(control, "disabled").is_some() {
        return true;
    }
    // A disabled group disables everything in it except what is in its heading.
    let mut in_legend = false;
    for node in around(doc, control.id) {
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
            if let Some(name) = attr(node, "name") {
                let form = owner(doc, node);
                let others = inside(doc, doc.root_node().id).filter(|other| {
                    other.id != id
                        && Control::of(other) == Some(Control::Radio)
                        && attr(other, "name") == Some(name)
                        && owner(doc, other) == form
                });
                changes.extend(others.map(|other| (other.id, false)));
            }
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
#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    pub id: NodeId,
    pub label: String,
}

/// Everything a menu offers, including what cannot be chosen.
pub fn choices(doc: &BaseDocument, select: &Node) -> Vec<Choice> {
    inside(doc, select.id)
        .filter(|node| tag(node) == "option")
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

pub fn takes_several(select: &Node) -> bool {
    attr(select, "multiple").is_some()
}

/// What the user has entered, for each control that no longer has its original value. Blitz keeps
/// track of checkboxes itself, because styles can depend on them.
#[derive(Default)]
pub struct Entered {
    texts: HashMap<NodeId, String>,
    chosen: HashMap<NodeId, Vec<NodeId>>,
}

/// One name and value that a form sends.
#[derive(PartialEq, Debug)]
struct Pair {
    name: String,
    value: String,
    is_file: bool,
}

impl Entered {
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
    }

    /// The options that are chosen in a menu.
    pub fn chosen(&self, doc: &BaseDocument, select: &Node) -> Vec<NodeId> {
        if let Some(chosen) = self.chosen.get(&select.id) {
            return chosen.clone();
        }
        let options = choices(doc, select);
        let is_selected = |option: &&Choice| {
            doc.get_node(option.id)
                .is_some_and(|node| attr(node, "selected").is_some())
        };
        let selected = options.iter().filter(is_selected).map(|option| option.id);
        if takes_several(select) {
            return selected.collect();
        }
        let first = || {
            options
                .iter()
                .map(|option| option.id)
                .find(|id| is_choosable(doc, *id))
        };
        selected.last().or_else(first).into_iter().collect()
    }

    /// Chooses an option, or takes it back if the menu allows several and has it already.
    pub fn choose(&mut self, doc: &BaseDocument, select: &Node, option: NodeId) {
        let mut chosen = vec![option];
        if takes_several(select) {
            // Forms send the choices in page order, whatever order they were picked in.
            let before = self.chosen(doc, select);
            chosen = choices(doc, select).iter().map(|c| c.id).collect();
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
            if matches!(control, Control::Check | Control::Radio) {
                changes.push((node.id, attr(node, "checked").is_some()));
            }
        }
        check(doc, changes);
    }

    /// What to ask the server for when the user sends a form, either with one of its buttons or by
    /// pressing Enter in one of its fields.
    pub fn request(
        &self,
        doc: &BaseDocument,
        page: &Url,
        control: NodeId,
    ) -> Result<Request, String> {
        let form = doc
            .get_node(control)
            .and_then(|control| doc.get_node(owner(doc, control)?))
            .ok_or("This field is not part of a form, so it cannot be sent")?;
        let is_button = |node: &&Node| {
            Control::of(node) == Some(Control::Submit)
                && owner(doc, node) == Some(form.id)
                && !is_disabled(doc, node)
        };
        let button = doc.get_node(control).filter(is_button);
        let button = button.or_else(|| inside(doc, doc.root_node().id).find(is_button));
        // A button can override how its form is sent.
        let setting = |on_button: &str, on_form: &str| {
            button
                .and_then(|button| attr(button, on_button))
                .or(attr(form, on_form))
                .unwrap_or_default()
                .trim()
        };

        let pairs = self.pairs(doc, form.id, button.map(|button| button.id));
        let mut url = resolve(page, setting("formaction", "action"))?;
        let method = setting("formmethod", "method").to_ascii_lowercase();
        if method == "dialog" {
            return Err("This button only works with JavaScript".into());
        }
        if method != "post" || url.scheme() == "file" {
            url.set_query(Some(&url_encoded(&pairs)));
            return Ok(Request::get(url));
        }

        let is_multipart =
            setting("formenctype", "enctype").eq_ignore_ascii_case("multipart/form-data");
        let (content_type, body) = if is_multipart {
            multipart(&pairs)
        } else {
            (
                "application/x-www-form-urlencoded".into(),
                url_encoded(&pairs),
            )
        };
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
        Ok(request)
    }

    fn pairs(&self, doc: &BaseDocument, form: NodeId, button: Option<NodeId>) -> Vec<Pair> {
        let mut pairs = Vec::new();
        for node in inside(doc, doc.root_node().id) {
            let is_control = matches!(tag(node), "input" | "button" | "select" | "textarea");
            if !is_control || owner(doc, node) != Some(form) || is_disabled(doc, node) {
                continue;
            }
            if around(doc, node.id).any(|node| tag(node) == "datalist") {
                continue;
            }
            let name = attr(node, "name").unwrap_or_default();
            let value = attr(node, "value");
            let is_kind =
                |kind| attr(node, "type").is_some_and(|value| value.eq_ignore_ascii_case(kind));
            let mut add = |name: &str, value: &str| {
                pairs.push(Pair {
                    name: with_crlf(name),
                    value: with_crlf(value),
                    is_file: is_kind("file"),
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
                            let text = || plain_text(option);
                            add(
                                name,
                                &attr(option, "value").map_or_else(text, str::to_owned),
                            );
                        }
                    }
                }
                Some(Control::Submit) if button == Some(node.id) => {
                    add(name, value.unwrap_or_default());
                }
                Some(Control::File) => add(name, ""),
                None if is_kind("hidden") && name.eq_ignore_ascii_case("_charset_") => {
                    add(name, "UTF-8");
                }
                None if is_kind("hidden") => add(name, value.unwrap_or_default()),
                _ => {}
            }
        }
        pairs
    }
}

/// Forms end lines the way HTTP does.
fn with_crlf(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.replace('\n', "\r\n")
}

fn url_encoded(pairs: &[Pair]) -> String {
    form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs.iter().map(|pair| (&pair.name, &pair.value)))
        .finish()
}

/// The content type and body of a form in the format that forms with files use.
fn multipart(pairs: &[Pair]) -> (String, String) {
    let mut boundary = String::from("----OcelotForm");
    while pairs.iter().any(|pair| pair.value.contains(&boundary)) {
        boundary.push('x');
    }
    let mut body = String::new();
    for Pair {
        name,
        value,
        is_file,
    } in pairs
    {
        let name = name
            .replace('\r', "%0D")
            .replace('\n', "%0A")
            .replace('"', "%22");
        let file = if *is_file {
            "; filename=\"\"\r\nContent-Type: application/octet-stream"
        } else {
            ""
        };
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"{file}\r\n\r\n{value}\r\n"
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// The address that a page tells a server the user came from. Other sites only learn the page's
/// site, and connections that anyone can read learn nothing about an encrypted page.
fn referer(page: &Url, target: &Url) -> Option<String> {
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
