//! Remembers what has kept a page busy lately, for people who want to know why it does not come to rest.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// What happened longer ago than this no longer matters.
const RECENT: Duration = Duration::from_secs(5);
/// How many events are kept.
const MOST: usize = 1000;
/// How many kinds of them are told.
const MOST_KINDS: usize = 8;

#[derive(Default)]
pub struct Diary {
    /// Nobody will ask if this is false.
    is_read: bool,
    events: VecDeque<(Instant, String)>,
}

impl Diary {
    pub fn new(is_read: bool) -> Self {
        Self {
            is_read,
            events: VecDeque::new(),
        }
    }

    pub fn note(&mut self, event: impl FnOnce() -> String) {
        if !self.is_read {
            return;
        }
        if self.events.len() >= MOST {
            self.events.pop_front();
        }
        self.events.push_back((Instant::now(), event()));
    }

    /// The kinds of events of the last few seconds with their numbers, the most common ones first.
    pub fn sum_up(&self) -> Vec<String> {
        let mut kinds: Vec<(&str, usize)> = Vec::new();
        for (when, event) in &self.events {
            if when.elapsed() > RECENT {
                continue;
            }
            match kinds.iter_mut().find(|(kind, _)| kind == event) {
                Some((_, count)) => *count += 1,
                None => kinds.push((event, 1)),
            }
        }
        kinds.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let recent = RECENT.as_secs();
        let kinds = kinds.into_iter().take(MOST_KINDS);
        kinds
            .map(|(kind, count)| format!("{kind}, {count} times in the last {recent} seconds"))
            .collect()
    }
}
