//! Ocelot: the pictures that pages put into elements with `content: url()`. The original leaves them out.
//!
//! In `::before` and `::after`, they are boxes between the texts. In other elements, a single picture takes
//! the place of all that is in them, but only once it has arrived.

use blitz_traits::node_id::NodeId;
use style::data::ElementData as StyloElementData;
use style::properties::{ComputedValues, StyleBuilder};
use style::servo_arc::Arc as ServoArc;
use style::stylist::Stylist;
use style::url::ComputedUrl;
use style::values::computed::{Content, ContentItem, Image};
use style::values::specified::box_::DisplayInside;
use url::Url;

use super::damage::ALL_DAMAGE;
use crate::node::{ContentPicture, ImageResourceData, Status};
use crate::util::ImageType;
use crate::{BaseDocument, ElementData, Node, NodeData, qual_name};

/// A picture that styles ask for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wanted {
    url: ServoArc<Url>,
    density: f32,
    description: Option<Box<str>>,
}

impl Wanted {
    fn of(picture: &ContentPicture) -> Self {
        Self {
            url: picture.source.url.clone(),
            density: picture.density,
            description: picture.description.clone(),
        }
    }
}

/// A part of what `::before` or `::after` shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Part {
    Text(String),
    Picture(Wanted),
}

/// The address of a picture, and how many of its pixels are one of the page.
fn source_of(image: &Image) -> Option<(ServoArc<Url>, f32)> {
    match image {
        Image::Url(ComputedUrl::Valid(url)) => Some((url.clone(), 1.0)),
        Image::ImageSet(set) => {
            let item = set.items.get(set.selected_index)?;
            let (url, density) = source_of(&item.image)?;
            Some((url, density * item.resolution.dppx()))
        }
        _ => None,
    }
}

/// What an element shows because of its `content`, with a text for each counter and quotation mark in it.
pub(crate) fn parts(style: &ComputedValues, counted: &[String]) -> Vec<Part> {
    let Content::Items(content) = &style.get_counters().content else {
        return Vec::new();
    };
    let (items, others) = content.items.split_at(content.alt_start);
    let words = others.iter().filter_map(|item| match item {
        ContentItem::String(text) => Some(&**text),
        _ => None,
    });
    let description = words.collect::<String>();
    let mut description = Some(description.into_boxed_str()).filter(|text| !text.is_empty());
    let mut parts = Vec::new();
    let mut counted = counted.iter();
    for item in items {
        match item {
            ContentItem::String(text) => parts.push(Part::Text(text.to_string())),
            ContentItem::Image(image) => {
                parts.extend(source_of(image).map(|(url, density)| {
                    // It is about all of them.
                    let description = description.take();
                    Part::Picture(Wanted {
                        url,
                        density,
                        description,
                    })
                }));
            }
            ContentItem::Counter(..)
            | ContentItem::Counters(..)
            | ContentItem::OpenQuote
            | ContentItem::CloseQuote
            | ContentItem::NoOpenQuote
            | ContentItem::NoCloseQuote => {
                let text = counted.next().filter(|text| !text.is_empty());
                parts.extend(text.map(|text| Part::Text(text.clone())));
            }
        }
    }
    parts
}

/// The picture that takes the place of what is in an element.
fn replacement(node: &Node, style: &ComputedValues) -> Option<Wanted> {
    // Most elements have none.
    let Content::Items(content) = &style.get_counters().content else {
        return None;
    };
    let is_one = content.alt_start == 1 && matches!(content.items[0], ContentItem::Image(_));
    let NodeData::Element(element) = &node.data else {
        return None;
    };
    // These show something of their own that can be used.
    let has_use = matches!(
        &*element.name.local,
        "html"
            | "body"
            | "br"
            | "input"
            | "textarea"
            | "select"
            | "video"
            | "audio"
            | "iframe"
            | "frame"
            | "canvas"
            | "svg"
            | "object"
            | "embed"
    );
    // Tables are made with the cells in these, which no picture can take the place of.
    let is_part_of_table = matches!(
        style.get_box().display.inside(),
        DisplayInside::TableRow
            | DisplayInside::TableRowGroup
            | DisplayInside::TableHeaderGroup
            | DisplayInside::TableFooterGroup
            | DisplayInside::TableColumn
            | DisplayInside::TableColumnGroup
    );
    if !is_one || has_use || is_part_of_table || style.get_box().display.is_none() {
        return None;
    }
    parts(style, &[]).into_iter().find_map(|part| match part {
        Part::Picture(wanted) => Some(wanted),
        Part::Text(_) => None,
    })
}

/// Whether an element has another picture than its style asks for.
pub(crate) fn is_outdated(node: &Node, style: &ComputedValues) -> bool {
    let element = node.data.downcast_element();
    let current = element.and_then(|element| element.content_picture.as_deref());
    replacement(node, style) != current.map(Wanted::of)
}

/// The style of a picture in `::before` or `::after`, which only has what it inherits.
pub(crate) fn picture_style(stylist: &Stylist, parent: &ComputedValues) -> ServoArc<ComputedValues> {
    StyleBuilder::for_inheritance(stylist.device(), Some(stylist), Some(parent), None).build()
}

impl BaseDocument {
    /// Follows the styles of elements that have changed. This has to be done before their boxes are made.
    pub(crate) fn flush_content_pictures(&mut self) {
        for index in 0..self.pending_style_image_nodes.len() {
            let id = self.pending_style_image_nodes[index];
            let Some(node) = self.nodes.get(id) else {
                continue;
            };
            let Some(style) = node.primary_styles() else {
                continue;
            };
            if is_outdated(node, &style) {
                let wanted = replacement(node, &style);
                drop(style);
                self.set_content_picture(id, wanted);
            }
        }
    }

    fn set_content_picture(&mut self, id: NodeId, wanted: Option<Wanted>) {
        let picture = wanted.map(|wanted| {
            let mut source = ImageResourceData::new(wanted.url);
            match self.image_cache.get(source.url.as_str()) {
                Some(image) => {
                    source.status = Status::Ok;
                    source.image = image.clone();
                }
                None => self.fetch_image((*source.url).clone(), id, ImageType::Content),
            }
            Box::new(ContentPicture {
                source,
                density: wanted.density,
                description: wanted.description,
            })
        });
        let node = &mut self.nodes[id];
        if let Some(element) = node.element_data_mut() {
            element.content_picture = picture;
            node.insert_damage(ALL_DAMAGE);
        }
    }

    /// Shows a picture that has arrived.
    pub(crate) fn content_picture_arrived(
        &mut self,
        id: NodeId,
        address: &str,
        image: &crate::node::ImageData,
    ) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let picture = node
            .element_data_mut()
            .and_then(|element| element.content_picture.as_mut())
            .filter(|picture| picture.source.url.as_str() == address);
        if let Some(picture) = picture {
            picture.source.status = Status::Ok;
            picture.source.image = image.clone();
            node.insert_damage(ALL_DAMAGE);
        }
    }

    /// What a `::before` or `::after` has now.
    fn current_parts(&self, id: NodeId) -> Vec<Part> {
        let children = self.nodes[id].children.iter();
        let part = |id: &NodeId| {
            let node = &self.nodes[*id];
            if let Some(text) = node.text_data() {
                return Some(Part::Text(text.content.clone()));
            }
            let picture = node.data.downcast_element()?.content_picture.as_deref()?;
            Some(Part::Picture(Wanted::of(picture)))
        };
        children.filter_map(part).collect()
    }

    /// Makes what a `::before` or `::after` of an element shows, unless it is there already. Says whether
    /// something changed.
    pub(crate) fn update_pseudo_content(
        &mut self,
        id: NodeId,
        style: &ComputedValues,
        (element, pseudo): (NodeId, usize),
    ) -> bool {
        let wanted = parts(style, self.counted.texts(element, pseudo));
        if self.current_parts(id) == wanted {
            return false;
        }
        for child in std::mem::take(&mut self.nodes[id].children) {
            self.remove_node_from_tree(child);
        }
        for part in wanted {
            let child = match part {
                Part::Text(text) => self.create_text_node(&text),
                Part::Picture(wanted) => self.create_content_picture(id, style, wanted),
            };
            self.nodes[child].parent = Some(id);
            self.nodes[id].children.push(child);
        }
        true
    }

    fn create_content_picture(
        &mut self,
        parent: NodeId,
        style: &ComputedValues,
        wanted: Wanted,
    ) -> NodeId {
        let element = ElementData::new(qual_name!("img", html), Vec::new());
        let id = self.create_node(NodeData::AnonymousBlock(Box::new(element)));
        let mut data = StyloElementData::default();
        data.styles.primary = Some(picture_style(&self.stylist, style));
        data.set_restyled();
        data.damage = ALL_DAMAGE;
        let node = &mut self.nodes[id];
        *node.stylo_element_data_mut().ensure_init_mut() = data;
        node.parent = Some(parent);
        node.layout_parent.set(Some(parent));
        self.set_content_picture(id, Some(wanted));
        id
    }
}

impl Node {
    /// Whether a picture from `content` takes the place of all that is in this element.
    pub(crate) fn is_picture_from_style(&self) -> bool {
        let element = self.data.downcast_element();
        element.is_some_and(|element| element.shown_content().is_some())
    }
}

impl ElementData {
    /// The picture that `content` gives this element, once it is there.
    pub fn shown_content(&self) -> Option<&ContentPicture> {
        let picture = self.content_picture.as_deref()?;
        (picture.source.status == Status::Ok).then_some(picture)
    }

    /// The picture that people see in this element. For scripts, an `<img>` still has the one in its `src`.
    pub fn shown_image(&self) -> Option<&crate::node::ImageData> {
        let content = self.shown_content().map(|picture| &picture.source.image);
        // One that is still on its way takes no place.
        content.or_else(|| self.image_data())
    }
}
