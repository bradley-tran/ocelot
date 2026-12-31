//! Names for links and buttons that are only an icon.

use blitz_dom::{BaseDocument, Node, NodeData, text};
use style::values::specified::ui::CursorKind;

use crate::cell_font::char_width;
use crate::dom::{attr, is_described, shown_inside, tag};
use crate::screen::{fit, width};

/// Characters that can stand for icons, each with the names of such icons in the fonts of Google.
const SYMBOLS: &str = "
    ▾ arrow_drop_down expand_more keyboard_arrow_down stat_minus_1
    ▴ arrow_drop_up expand_less keyboard_arrow_up stat_1
    › chevron_right navigate_next keyboard_arrow_right arrow_forward_ios arrow_right
    ‹ chevron_left navigate_before keyboard_arrow_left arrow_back_ios arrow_left
    » keyboard_double_arrow_right last_page
    « keyboard_double_arrow_left first_page
    → arrow_forward arrow_right_alt trending_flat east
    ← arrow_back west keyboard_backspace
    ↑ arrow_upward north
    ↓ arrow_downward south
    ↗ open_in_new launch call_made arrow_outward north_east
    ↕ unfold_more swap_vert
    ↔ swap_horiz
    ↻ refresh sync autorenew replay
    ↶ undo
    ↷ redo
    × close clear cancel highlight_off
    ✓ check done check_circle check_circle_outline task_alt
    ☑ check_box
    ☐ check_box_outline_blank
    ◉ radio_button_checked
    ○ radio_button_unchecked circle_outline
    ● circle fiber_manual_record
    ★ star grade star_rate
    ☆ star_border star_outline
    ♥ favorite
    ♡ favorite_border
    ≡ menu drag_handle
    ⋮ more_vert
    ⋯ more_horiz
    + add
    − remove
    ▶ play_arrow
    ■ stop
    ⚠ warning warning_amber report_problem
    ⚑ flag
    ♪ music_note
    • brightness_1
";
/// Stands for an icon that no character looks like. It takes no space.
const OTHER: &str = "\u{E000}";

/// What to show for a text in a font, if the font draws an icon for it. The text of such an icon is its
/// name, which nobody is supposed to see.
pub fn symbol(font: &str, text: &str) -> Option<&'static str> {
    if is_wide_letter(text) && has_icons(font) {
        return Some(OTHER);
    }
    let font = font.strip_prefix("Google ").unwrap_or(font);
    let font = font.strip_prefix("Material ").unwrap_or(font);
    if !font.starts_with("Icons") && !font.starts_with("Symbols") {
        return None;
    }
    let name = text.trim();
    let is_name = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
    if name.is_empty() || !name.chars().all(is_name) {
        return None;
    }
    let known = SYMBOLS.lines().find_map(|line| {
        let (symbol, names) = line.trim().split_once(' ')?;
        names
            .split(' ')
            .any(|known| known == name)
            .then_some(symbol)
    });
    Some(known.unwrap_or(OTHER))
}

/// Whether a font is for icons, going by its name.
fn has_icons(font: &str) -> bool {
    let name = font.to_ascii_lowercase();
    name.contains("icon") || name.contains("docons")
}

/// Whether a text is just one of the letters that are as wide as Chinese ones. Some fonts have icons instead.
fn is_wide_letter(text: &str) -> bool {
    let mut letters = text.trim().chars();
    matches!(letters.next(), Some('\u{ff01}'..='\u{ff5e}')) && letters.next().is_none()
}

/// Whether something is there to be dragged until what is beside it has the right size.
fn is_edge(node: &Node) -> bool {
    use CursorKind as Kind;
    let cursor = (node.primary_styles()).map(|style| style.get_inherited_ui().cursor.keyword);
    matches!(
        cursor,
        Some(Kind::ColResize | Kind::RowResize | Kind::EwResize | Kind::NsResize)
    )
}

/// What a page calls a link or button for people who cannot see its icon. Gives nothing if the page
/// has no name for it, or if it only repeats something beside it.
pub fn name(doc: &BaseDocument, icon: &Node) -> Option<String> {
    let is_extra = match tag(icon) {
        // Pages put links like these beside their headings and pictures. One to nowhere is a button.
        "a" => {
            attr(icon, "aria-hidden") == Some("true")
                || attr(icon, "href").is_some_and(|href| href.starts_with('#') && href != "#")
        }
        // These sit beside the text that they open and close.
        "summary" => true,
        _ => false,
    };
    if is_extra || is_edge(icon) {
        return None;
    }
    let mut words = String::new();
    for part in shown_inside(doc, icon.id) {
        let parent = part.parent.and_then(|id| doc.get_node(id));
        if let NodeData::Text(content) = &part.data
            // The description of a missing picture only counts if there is no better name.
            && !parent
                .is_some_and(|node| matches!(tag(node), "style" | "script") || is_described(node))
            && !parent
                .and_then(Node::primary_styles)
                .is_some_and(|style| text::symbol(&style, &content.content).is_some())
        {
            words.push_str(&content.content);
        }
    }
    let labels = shown_inside(doc, icon.id).flat_map(|node| {
        ["aria-label", "title", "alt"]
            .into_iter()
            .filter_map(|name| attr(node, name).map(str::to_owned))
    });
    let name = std::iter::once(words).chain(labels).find_map(|name| {
        // Icon fonts use characters that have no meaning elsewhere.
        let is_visible = |c: &char| c.is_whitespace() || char_width(*c) > 0;
        let name: String = name.chars().filter(is_visible).collect();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        (!name.is_empty()).then_some(name)
    })?;
    Some(match name.to_lowercase().as_str() {
        // These come once per line, where a word would be in the way.
        "upvote" | "up vote" | "vote up" => "▲".into(),
        "downvote" | "down vote" | "vote down" => "▼".into(),
        _ => name,
    })
}

/// Shortens a name to the number of cells there is room for.
pub fn shorten(name: &str, cols: usize) -> String {
    /// With less than this, too little of the name is left to recognize it.
    const SHORTEST: usize = 4;
    if width(name) <= cols {
        name.to_owned()
    } else if cols >= SHORTEST {
        format!("{}…", fit(name, cols - 1).trim_end())
    } else {
        "◆".into()
    }
}
