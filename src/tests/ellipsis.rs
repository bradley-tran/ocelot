//! Lines that end with `…` because they do not fit.

use super::*;

/// The lines of a page without the spaces at the end.
fn lines(html: &str, cols: usize) -> Vec<String> {
    let html = format!(
        "<style>* {{ margin: 0 }} .cut {{ overflow: hidden; white-space: nowrap; text-overflow: ellipsis }}</style>{html}"
    );
    let text = render(&html, cols).to_text();
    text.trim_end().lines().map(String::from).collect()
}

#[test]
fn lines_that_do_not_fit_end_with_dots() {
    let text = "<p class=cut>one two three four<p class=cut>one two<p class=cut>0123456789<p class=cut>01234567890";
    let page = lines(text, 10);
    assert_eq!(page, ["one two t…", "one two", "0123456789", "012345678…"]);
    // Spaces are not worth any dots, and parts of the line can be links or other boxes.
    let parts = "<p class=cut>one <a href=/>two</a> <b>three</b> four<p class=cut>one two  three";
    assert_eq!(lines(parts, 8), ["one two…", "one two…"]);
    let page = render(
        "<p style='width: 64px; margin: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis'>one <a href=/a>link that is long</a>",
        20,
    );
    assert_eq!(page.to_text().trim_end(), "one lin…");
    // The page can also want nothing of that.
    for style in ["overflow: visible", "text-overflow: clip"] {
        let text =
            format!("<div style='overflow: hidden'><p class=cut style='{style}'>one two three");
        assert_eq!(lines(&text, 9), ["one two t"], "{style}");
    }
    // GitLab only cuts off what is too wide, and not what is too high.
    let text = "<p class=cut style='overflow: clip visible'>one two three";
    assert_eq!(lines(text, 9), ["one two …"]);
}

#[test]
fn dots_stay_out_of_the_margin() {
    let text = "<div style='display: flex'><p class=cut style='width: 64px; padding-right: 24px; box-sizing: border-box'>one two three</p>end</div>";
    assert_eq!(lines(text, 20), ["one …   end"]);
}

#[test]
fn dots_have_room_beside_wide_letters() {
    let text = "<p class=cut>一二三四五六";
    assert_eq!(lines(text, 7), ["一二三…"]);
    assert_eq!(lines(text, 8), ["一二三…"]);
}

#[test]
fn large_titles_have_no_dots() {
    let page = Page::with_titles(
        Url::parse("https://a.test/").unwrap(),
        "<h1 style='overflow: hidden; white-space: nowrap; text-overflow: ellipsis'>A title that is too long for this window".into(),
        (20, 10),
        true,
    );
    assert!(!page.unwrap().painting.grid.to_text().contains('…'));
}
