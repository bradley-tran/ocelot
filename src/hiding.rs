//! Finds out what to hide on a page, such as the space that is left where an ad was blocked.
//!
//! The lists of ads name these parts with CSS selectors, for all sites or for some.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use url::{Host, Url};

#[derive(Default, Serialize, Deserialize)]
pub struct Hiding {
    rules: Vec<Rule>,
    /// What not to hide after all, although another rule says so.
    exceptions: Vec<Rule>,
}

/// A line like `a.test,~b.a.test##.ad`.
#[derive(Serialize, Deserialize)]
struct Rule {
    /// Where it applies, or does not. A rule without any is for all sites.
    sites: Vec<Site>,
    selector: String,
}

#[derive(Serialize, Deserialize)]
struct Site {
    /// Such as `a.test`, or `a.*` for all endings.
    name: String,
    is_in: bool,
}

impl Hiding {
    pub fn add(&mut self, list: &str) {
        for line in list.lines() {
            let Some((sites, rest)) = line.split_once('#') else {
                continue;
            };
            // Rules about requests can also have this character, but not after a list of sites.
            if sites.contains(['/', '|', '@', '"', '!']) {
                continue;
            }
            let (rules, selector) = if let Some(selector) = rest.strip_prefix('#') {
                (&mut self.rules, selector)
            } else if let Some(selector) = rest.strip_prefix("@#") {
                (&mut self.exceptions, selector)
            } else {
                // The others need more than CSS, such as looking for a certain text.
                continue;
            };
            if is_plain(selector) {
                let sites = sites.split(',').filter(|name| !name.is_empty());
                rules.push(Rule {
                    sites: sites.map(Site::new).collect(),
                    selector: selector.to_owned(),
                });
            }
        }
    }

    /// A stylesheet for a page. Some pages only work without the rules that are for all sites.
    pub fn css(&self, page: &Url, with_general: bool) -> String {
        let names = names(page);
        let shown = self.exceptions.iter().filter(|rule| rule.applies(&names));
        let shown: HashSet<_> = shown.map(|rule| rule.selector.as_str()).collect();
        let mut css = String::new();
        for rule in &self.rules {
            let is_wanted = with_general || rule.sites.iter().any(|site| site.is_in);
            if is_wanted && rule.applies(&names) && !shown.contains(rule.selector.as_str()) {
                // Each one has its own block, because one that is wrong spoils all that share it.
                css.push_str(&rule.selector);
                css.push_str("{display:none!important}\n");
            }
        }
        css
    }
}

impl Site {
    fn new(name: &str) -> Self {
        let (name, is_in) = match name.trim().strip_prefix('~') {
            Some(name) => (name, false),
            None => (name.trim(), true),
        };
        Self {
            name: name.to_ascii_lowercase(),
            is_in,
        }
    }
}

impl Rule {
    /// Whether the rule is for a page with these names.
    fn applies(&self, names: &[String]) -> bool {
        let found = self.sites.iter().filter_map(|site| {
            let place = names.iter().position(|name| *name == site.name)?;
            Some((place, site.is_in))
        });
        // The most exact one counts.
        match found.min_by_key(|(place, _)| *place) {
            Some((_, is_in)) => is_in,
            None => !self.sites.iter().any(|site| site.is_in),
        }
    }
}

/// Whether a selector cannot do harm to the ones after it.
fn is_plain(selector: &str) -> bool {
    let count = |c| selector.matches(c).count();
    !selector.contains(['{', '}'])
        && !selector.starts_with(['+', '^'])
        && count('(') == count(')')
        && count('[') == count(']')
}

/// How lists can call the site of a page, from the most exact name to the least.
fn names(page: &Url) -> Vec<String> {
    let host = match page.host() {
        Some(Host::Domain(host)) => host,
        Some(host) => return vec![host.to_string()],
        None => return Vec::new(),
    };
    let parts = |host: &str| {
        let after = host.match_indices('.').map(|(dot, _)| &host[dot + 1..]);
        let all = std::iter::once(host).chain(after);
        all.map(str::to_owned).collect::<Vec<_>>()
    };
    let mut names = parts(host);
    let ending = psl::suffix_str(host).and_then(|ending| host.strip_suffix(ending));
    if let Some(start) = ending.and_then(|start| start.strip_suffix('.')) {
        names.extend(parts(start).iter().map(|start| format!("{start}.*")));
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "\
! Comments##.can have anything
[Adblock Plus 2.0]
||ads.test/##path^$image
@@||a.test^$generichide
##.ad
##.banner[href^=\"https://x.test/#/\"]
###top
a.test##.only-a
www.a.test,b.test##.some
shop.*##.any-ending
a.test,~news.a.test##.not-news
~a.test##.not-a
a.test#@#.ad
a.test#?#.x:has-text(Sponsored)
a.test##+js(set, a, 1)
a.test##^script
##.broken(
##.evil{}*
";

    fn hidden(page: &str, with_general: bool) -> Vec<String> {
        let mut hiding = Hiding::default();
        hiding.add(LIST);
        let css = hiding.css(&Url::parse(page).unwrap(), with_general);
        let rules = css.lines();
        rules
            .map(|rule| {
                rule.strip_suffix("{display:none!important}")
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn sites_have_their_own_rules() {
        let banner = ".banner[href^=\"https://x.test/#/\"]";
        for (page, expected) in [
            ("https://c.test/", vec![".ad", banner, "#top", ".not-a"]),
            (
                "https://a.test/x",
                vec![banner, "#top", ".only-a", ".not-news"],
            ),
            (
                "https://www.a.test/",
                vec![banner, "#top", ".only-a", ".some", ".not-news"],
            ),
            ("https://x.news.a.test/", vec![banner, "#top", ".only-a"]),
            ("https://aa.test/", vec![".ad", banner, "#top", ".not-a"]),
            (
                "https://www.shop.co.uk/",
                vec![".ad", banner, "#top", ".any-ending", ".not-a"],
            ),
            ("http://127.0.0.1/", vec![".ad", banner, "#top", ".not-a"]),
        ] {
            assert_eq!(hidden(page, true), expected, "{page}");
        }
    }

    #[test]
    fn some_pages_only_have_rules_of_their_own() {
        assert_eq!(hidden("https://a.test/", false), [".only-a", ".not-news"]);
        assert_eq!(hidden("https://c.test/", false), Vec::<String>::new());
    }
}
