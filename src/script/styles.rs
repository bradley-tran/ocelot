//! The stylesheets of a page as its scripts see them, down to single rules.
//!
//! A rule is known by where it is: its number in the stylesheet, or several numbers if it is in other rules.

use std::rc::Rc;

use blitz_dom::CssomError;
use rquickjs::{Ctx, Function, Object, Result};
use style::stylesheets::DocumentStyleSheet;

use super::document::{Id, Text, steps};
use super::engine::handles;
use super::stage::Stage;

handles! {
    StyleSheet(DocumentStyleSheet);
}

/// The name of what went wrong, if something did
fn problem<T>(result: std::result::Result<T, CssomError>) -> Option<&'static str> {
    result.err().map(CssomError::dom_exception_name)
}

pub fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, page: &Rc<Stage>) -> Result<()> {
    steps! { ctx, host, page;
        stylesheet_of = |it, owner: Id| it.doc.stylesheet_of(owner.0).cloned().map(StyleSheet);
        is_stylesheet_of = |it, owner: Id, sheet: StyleSheet| {
            it.doc.stylesheet_of(owner.0) == Some(&sheet.0)
        };
        make_stylesheet = |it| StyleSheet(it.doc.make_shared_stylesheet(""));
        replace_stylesheet = |it, sheet: StyleSheet, css: Text| {
            it.touch_at(None, "a stylesheet");
            it.doc.replace_stylesheet(&sheet.0, &css.0);
        };
        // Gives the page or a shadow tree stylesheets without an element.
        adopt = |it, tree: Id, sheets: Vec<StyleSheet>| {
            let sheets = sheets.into_iter().map(|sheet| sheet.0).collect();
            it.doc.set_adopted_stylesheets(tree.0, sheets);
            it.touch_at(None, "a stylesheet");
        };
        is_stylesheet_off = |_it, sheet: StyleSheet| sheet.0.0.disabled();
        turn_stylesheet = |it, sheet: StyleSheet, is_off: bool| {
            it.touch_at(None, "a stylesheet");
            it.doc.set_stylesheet_disabled(&sheet.0, is_off);
        };
        stylesheet_media = |it, sheet: StyleSheet| it.doc.stylesheet_media(&sheet.0);
        set_stylesheet_media = |it, sheet: StyleSheet, media: Text| {
            it.touch_at(None, "a stylesheet");
            it.doc.change_stylesheet_media(&sheet.0, &media.0);
        };

        rule_count = |it, sheet: StyleSheet, path: Vec<usize>| {
            it.doc.stylesheet_rule_count(&sheet.0, &path)
        };
        rule_kind = |it, sheet: StyleSheet, path: Vec<usize>| {
            it.doc.stylesheet_rule_info(&sheet.0, &path).map(|rule| rule.interface)
        };
        rule_fact = |it, sheet: StyleSheet, path: Vec<usize>, name: Text| {
            let rule = it.doc.stylesheet_rule_info(&sheet.0, &path)?;
            let mut facts = rule.attributes.into_iter();
            facts.find(|(known, _)| *known == name.0).map(|(_, value)| value)
        };
        rule_text = |it, sheet: StyleSheet, path: Vec<usize>| {
            it.doc.stylesheet_rule_css_text(&sheet.0, &path)
        };
        insert_rule = |it, sheet: StyleSheet, path: Vec<usize>, rule: Text, index: usize| {
            it.touch_at(None, "a stylesheet");
            problem(it.doc.stylesheet_insert_rule(&sheet.0, &path, &rule.0, index))
        };
        delete_rule = |it, sheet: StyleSheet, path: Vec<usize>, index: usize| {
            it.touch_at(None, "a stylesheet");
            problem(it.doc.stylesheet_delete_rule(&sheet.0, &path, index))
        };
        set_rule_selector = |it, sheet: StyleSheet, path: Vec<usize>, selector: Text| {
            it.touch_at(None, "a stylesheet");
            problem(it.doc.stylesheet_rule_set_selector_text(&sheet.0, &path, &selector.0))
        };
        set_rule_media = |it, sheet: StyleSheet, path: Vec<usize>, media: Text| {
            it.touch_at(None, "a stylesheet");
            problem(it.doc.stylesheet_rule_set_media(&sheet.0, &path, &media.0))
        };

        rule_styles = |it, sheet: StyleSheet, path: Vec<usize>| {
            it.doc.stylesheet_rule_style_css_text(&sheet.0, &path)
        };
        set_rule_styles = |it, sheet: StyleSheet, path: Vec<usize>, css: Text| {
            it.touch_at(None, "a stylesheet");
            problem(it.doc.stylesheet_rule_style_set_css_text(&sheet.0, &path, &css.0))
        };
        rule_style_names = |it, sheet: StyleSheet, path: Vec<usize>| {
            it.doc.stylesheet_rule_style_property_names(&sheet.0, &path)
        };
        rule_style = |it, sheet: StyleSheet, path: Vec<usize>, name: Text| {
            let style = it.doc.stylesheet_rule_style_get_property(&sheet.0, &path, &name.0);
            style.map(|(value, _)| value)
        };
        is_rule_style_important = |it, sheet: StyleSheet, path: Vec<usize>, name: Text| {
            let style = it.doc.stylesheet_rule_style_get_property(&sheet.0, &path, &name.0);
            style.is_some_and(|(_, is_important)| is_important)
        };
        set_rule_style = |it, sheet: StyleSheet, path: Vec<usize>, name: Text, value: Text, is_important: bool| {
            it.touch_at(None, "a stylesheet");
            let (sheet, doc) = (&sheet.0, &mut it.doc);
            problem(doc.stylesheet_rule_style_set_property(sheet, &path, &name.0, &value.0, is_important))
        };
    }
    Ok(())
}
