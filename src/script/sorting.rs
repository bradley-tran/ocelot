//! Compares texts like people sort them in a language, for scripts.

use std::cell::RefCell;

use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, Strength};
use icu_collator::{CollatorBorrowed, CollatorPreferences};
use icu_locale_core::Locale;

/// The ways to sort that scripts of a thread have asked for.
#[derive(Default)]
pub struct Sortings(RefCell<Vec<CollatorBorrowed<'static>>>);

impl Sortings {
    /// The number of a new way to sort. The name of the language can have wishes, such as `de-u-co-phonebk-kn`.
    ///
    /// `sensitivity` is the smallest difference that counts: `base` for letters, `accent`, `case` or `variant` for all.
    pub fn add(
        &self,
        language: &str,
        sensitivity: &str,
        ignores_punctuation: Option<bool>,
    ) -> usize {
        let mut options = CollatorOptions::default();
        options.strength = Some(match sensitivity {
            "base" | "case" => Strength::Primary,
            "accent" => Strength::Secondary,
            _ => Strength::Tertiary,
        });
        options.case_level = Some(match sensitivity {
            "case" => CaseLevel::On,
            _ => CaseLevel::Off,
        });
        options.alternate_handling = ignores_punctuation.map(|ignores| match ignores {
            true => AlternateHandling::Shifted,
            false => AlternateHandling::NonIgnorable,
        });
        let language = Locale::try_from_str(language).unwrap_or(Locale::UNKNOWN);
        let sorting = CollatorBorrowed::try_new(CollatorPreferences::from(&language), options)
            .or_else(|_| CollatorBorrowed::try_new(CollatorPreferences::default(), options))
            .expect("sorting without a language is always possible");
        let mut sortings = self.0.borrow_mut();
        sortings.push(sorting);
        sortings.len() - 1
    }

    /// Whether the first text comes before the second one (-1), after it (1) or neither (0).
    pub fn compare(&self, sorting: usize, one: &str, other: &str) -> i32 {
        self.0
            .borrow()
            .get(sorting)
            .map_or(0, |sorting| sorting.compare(one, other) as i32)
    }
}
