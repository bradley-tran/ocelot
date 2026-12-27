//! Ocelot: The direction that the text of an element goes in, for `:dir()`

use markup5ever::{LocalName, local_name};

use crate::Node;

impl Node {
    /// Whether the text in this element goes from right to left, see
    /// <https://html.spec.whatwg.org/multipage/dom.html#the-directionality>
    pub(crate) fn is_right_to_left(&self) -> bool {
        let from_content = |node: &Node| node.content_direction().unwrap_or(false);
        std::iter::successors(Some(self), |node| node.parent_node())
            .find_map(|node| match node.own_direction()? {
                Direction::LeftToRight => Some(false),
                Direction::RightToLeft => Some(true),
                Direction::Auto => Some(from_content(node)),
            })
            .unwrap_or(false)
    }

    /// What the element itself says about it
    fn own_direction(&self) -> Option<Direction> {
        let known = [
            ("ltr", Direction::LeftToRight),
            ("rtl", Direction::RightToLeft),
            ("auto", Direction::Auto),
        ];
        let value = self.attr(local_name!("dir")).unwrap_or_default();
        let named = known.iter().find(|(name, _)| value.eq_ignore_ascii_case(name));
        if let Some((_, direction)) = named {
            return Some(*direction);
        }
        let is_phone_number = || {
            let kind = self.attr(local_name!("type")).unwrap_or_default();
            self.is_tag(&local_name!("input")) && kind.eq_ignore_ascii_case("tel")
        };
        if self.is_tag(&local_name!("bdi")) {
            Some(Direction::Auto)
        } else if is_phone_number() {
            Some(Direction::LeftToRight)
        } else {
            None
        }
    }

    /// Goes by the first letter in the element, from right to left if it is `true`.
    fn content_direction(&self) -> Option<bool> {
        if self.is_tag(&local_name!("input")) {
            // Ocelot keeps what someone enters, so this is what the page has entered.
            return first_direction(self.attr(local_name!("value"))?);
        }
        if let Some(text) = self.text_data() {
            return first_direction(&text.content);
        }
        let decides = |child: &&Node| {
            let others = [
                local_name!("input"),
                local_name!("script"),
                local_name!("style"),
                local_name!("textarea"),
            ];
            child.own_direction().is_none() && !others.iter().any(|name| child.is_tag(name))
        };
        let mut children = self.children.iter().map(|id| self.with(*id)).filter(decides);
        children.find_map(Node::content_direction)
    }

    fn is_tag(&self, name: &LocalName) -> bool {
        self.data.is_element_with_tag_name(name)
    }
}

#[derive(Clone, Copy)]
enum Direction {
    LeftToRight,
    RightToLeft,
    Auto,
}

fn first_direction(text: &str) -> Option<bool> {
    let letter = text.chars().find(|letter| letter.is_alphabetic())?;
    // Hebrew, Arabic and the scripts next to them
    Some(matches!(
        letter,
        '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefc}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}'
    ))
}
