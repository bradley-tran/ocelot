//! Picks the version of a picture that an `<img>` uses, out of those that its `srcset` and the
//! `<source>` elements of a `<picture>` offer.
//! <https://html.spec.whatwg.org/multipage/images.html#selecting-an-image-source>

use blitz_traits::node_id::NodeId;
use cssparser::Parser;
use markup5ever::{LocalName, local_name};
use style::stylesheets::CssRuleType;
use style::values::specified::source_size_list::SourceSizeList;

use crate::node::ElementData;
use crate::{Attribute, BaseDocument};

/// A version of a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageSource {
    /// The address as the page has it.
    pub url: String,
    /// How many of its pixels there are for one of the page.
    pub density: f32,
}

/// What an `<img>` uses if it can choose between versions.
#[derive(Clone, Debug, PartialEq)]
pub struct ChosenImage {
    pub source: ImageSource,
    /// The address of the version with the most pixels.
    pub largest: String,
    /// The `width` and `height` of the `<source>` that has this version.
    pub(crate) size: Option<Box<[Attribute]>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    Width(f32),
    Density(f32),
}

/// The attributes that say which versions there are.
struct Offer {
    media: Option<String>,
    src: Option<String>,
    srcset: Option<String>,
    sizes: Option<String>,
    /// How large the picture should be on the page
    size: Option<Box<[Attribute]>>,
}

impl Offer {
    fn of_image(element: &ElementData) -> Self {
        let attr = |name: LocalName| element.attr(name).map(str::to_owned);
        Self {
            media: None,
            src: attr(local_name!("src")),
            srcset: attr(local_name!("srcset")),
            sizes: attr(local_name!("sizes")),
            size: None,
        }
    }

    fn of_source(element: &ElementData) -> Self {
        let is_size = |attr: &&Attribute| {
            matches!(attr.name.local, local_name!("width") | local_name!("height"))
        };
        let size: Box<[_]> = element.attrs.iter().filter(is_size).cloned().collect();
        Self {
            media: element.attr(local_name!("media")).map(str::to_owned),
            // Only the `<img>` can have one.
            src: None,
            size: (!size.is_empty()).then_some(size),
            ..Self::of_image(element)
        }
    }
}

impl BaseDocument {
    /// The version of the picture that an `<img>` uses, if it has more than a `src` to choose from.
    pub fn chosen_image(&self, id: NodeId) -> Option<&ChosenImage> {
        self.chosen_images.get(&id)
    }

    /// How many pixels of its picture an element has for one of the page.
    pub fn image_density(&self, id: NodeId) -> f32 {
        let element = self.get_node(id).and_then(|node| node.element_data());
        if let Some(picture) = element.and_then(|element| element.shown_content()) {
            return picture.density;
        }
        self.chosen_image(id)
            .map_or(1.0, |image| image.source.density)
    }

    /// The address of the picture that an element shows, as the page has it.
    pub(crate) fn image_source(&self, id: NodeId) -> Option<&str> {
        let element = self.get_node(id)?.element_data()?;
        match self.chosen_image(id) {
            Some(image) if element.is_html_img() => Some(&image.source.url),
            _ => element.image_source_attr(),
        }
    }

    /// Picks the version that an `<img>` should use now. Gives nothing if it only has a `src`.
    pub fn choose_image(&mut self, id: NodeId) -> Option<ChosenImage> {
        let node = self.get_node(id)?;
        let element = node
            .element_data()
            .filter(|element| element.is_html_img())?;
        let own = Offer::of_image(element);
        let mut offers = Vec::new();
        let picture = node.parent.and_then(|parent| self.get_node(parent));
        if let Some(picture) = picture.filter(|node| is(node, &local_name!("picture"))) {
            for source in picture.children.iter().take_while(|child| **child != id) {
                let source = self.get_node(*source);
                let source = source.filter(|node| is(node, &local_name!("source")));
                if let Some(element) = source.and_then(|node| node.element_data())
                    && element.has_attr(local_name!("srcset"))
                    && element.attr(local_name!("type")).is_none_or(can_show)
                {
                    offers.push(Offer::of_source(element));
                }
            }
        }
        if offers.is_empty() && own.srcset.is_none() {
            return None;
        }
        offers.push(own);
        offers.into_iter().find_map(|offer| {
            let media = offer.media.as_deref();
            let is_right = media.is_none_or(|media| self.media_matches(media));
            is_right.then(|| self.choose(offer)).flatten()
        })
    }

    fn choose(&mut self, offer: Offer) -> Option<ChosenImage> {
        let mut sizes = parse_srcset(offer.srcset.as_deref().unwrap_or_default());
        let has_widths = sizes.iter().any(|(_, size)| matches!(size, Size::Width(_)));
        if let Some(src) = offer.src.as_deref().map(str::trim)
            && !src.is_empty()
            && !has_widths
        {
            sizes.push((src, Size::Density(1.0)));
        }
        let width = if has_widths {
            self.source_size(offer.sizes.as_deref().unwrap_or_default())
        } else {
            0.0
        };
        let density = |size: Size| match size {
            Size::Density(density) => density,
            Size::Width(pixels) => pixels / width.max(1.0),
        };
        let sources = sizes.iter().map(|(url, size)| (*url, density(*size)));
        let largest = sources
            .clone()
            .reduce(|a, b| if b.1 > a.1 { b } else { a })?;
        let wanted = self.image_density.unwrap_or(self.viewport.scale());
        let enough = sources.filter(|(_, density)| *density >= wanted);
        let best = enough.reduce(|a, b| if b.1 < a.1 { b } else { a });
        let (url, density) = best.unwrap_or(largest);
        Some(ChosenImage {
            source: ImageSource {
                url: url.to_owned(),
                density: if density > 0.0 { density } else { 1.0 },
            },
            largest: largest.0.to_owned(),
            size: offer.size,
        })
    }

    /// How wide the page says that a picture will be.
    fn source_size(&mut self, sizes: &str) -> f32 {
        let sizes = {
            let context = self.stylo_parser_context(CssRuleType::Style);
            SourceSizeList::parse(&context, &mut Parser::new(sizes))
        };
        let quirks_mode = self.stylist.quirks_mode();
        sizes
            .evaluate(self.stylist_device(), quirks_mode)
            .to_f32_px()
    }
}

fn is(node: &crate::Node, name: &LocalName) -> bool {
    node.data.is_element_with_tag_name(name)
}

/// Whether pictures of a kind can be shown.
fn can_show(kind: &str) -> bool {
    let kind = kind.split(';').next().unwrap_or_default().trim();
    let known = [
        "image/apng",
        "image/gif",
        "image/jpeg",
        "image/jpg",
        "image/png",
        "image/webp",
    ];
    kind.is_empty()
        || known.iter().any(|known| kind.eq_ignore_ascii_case(known))
        || (cfg!(feature = "svg") && kind.eq_ignore_ascii_case("image/svg+xml"))
}

/// <https://html.spec.whatwg.org/multipage/images.html#parse-a-srcset-attribute>
fn parse_srcset(srcset: &str) -> Vec<(&str, Size)> {
    let mut sources = Vec::new();
    let mut rest = srcset;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return sources;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace());
        let (url, after) = rest.split_at(end.unwrap_or(rest.len()));
        let bare = url.trim_end_matches(',');
        let mut size = Some(Size::Density(1.0));
        if bare.len() < url.len() {
            rest = after;
        } else {
            let mut depth = 0;
            let end = after.find(|c: char| {
                match c {
                    '(' => depth += 1,
                    ')' if depth > 0 => depth -= 1,
                    _ => {}
                }
                c == ',' && depth == 0
            });
            let (words, after) = after.split_at(end.unwrap_or(after.len()));
            rest = after;
            for word in words.split_ascii_whitespace() {
                size = size.and_then(|size| parse_size(word, size));
            }
        }
        sources.extend(size.map(|size| (bare, size)));
    }
}

/// Reads one part of how large a version is, given the parts before it.
fn parse_size(word: &str, size: Size) -> Option<Size> {
    let number = |unit| word.strip_suffix(unit)?.parse::<f32>().ok();
    if let Some(width) = number('w') {
        (width > 0.0 && width.is_finite()).then_some(Size::Width(width))
    } else if let Some(density) = number('x') {
        (density >= 0.0 && density.is_finite()).then_some(Size::Density(density))
    } else {
        // Heights are for the future, and always come with a width.
        number('h').map(|_| size)
    }
}
