//! Ocelot: The language of the text in an element, for `:lang()`

use markup5ever::{ExpandedName, expanded_name, local_name, ns};

use crate::Node;

impl Node {
    /// The language of this element, or nothing if the page does not say, see
    /// <https://html.spec.whatwg.org/multipage/dom.html#language>
    pub(crate) fn language(&self) -> Option<&str> {
        std::iter::successors(Some(self), |node| node.parent_node())
            .find_map(|node| node.own_language())
    }

    /// What the element itself says about it
    pub(crate) fn own_language(&self) -> Option<&str> {
        let named = |name: ExpandedName<'_>| {
            let mut attrs = self.attrs()?.iter();
            let attr = attrs.find(|attr| attr.name.expanded() == name)?;
            Some(&*attr.value)
        };
        named(expanded_name!(xml "lang")).or_else(|| named(expanded_name!("", "lang")))
    }
}
