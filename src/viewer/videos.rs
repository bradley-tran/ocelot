//! Lets the user play the videos and sounds of a page in another program.

use super::*;
use crate::media::{is_media_file, is_media_link};
use crate::player::Video;

impl Viewer {
    /// Plays what is on screen, or asks which one if there are several. If there is nothing, this is about
    /// the rest of the page.
    pub(super) fn play_here(&mut self) {
        let Some(entry) = self.tab.history.get(self.tab.current) else {
            return;
        };
        let found = self.playable(entry.scroll..entry.scroll + self.rows);
        if found.len() > 1 {
            let spots: Vec<_> = found.iter().map(|(spot, _)| *spot).collect();
            self.mode = Mode::Hints(Hints::new(Hint::Video, &spots, self.cols));
            return;
        }
        let video = found.into_iter().next().map(|(_, video)| video);
        match video.map_or_else(|| self.playable_elsewhere(), Ok) {
            Ok(video) => self.play(&video),
            Err(message) => self.message = Some(message.into()),
        }
    }

    /// Plays the one with a label from [`Self::play_here`]. The page has not changed since then.
    pub(super) fn play_label(&mut self, spot: Spot) {
        if let Some(video) = self.playable_at(spot) {
            self.play(&video);
        }
    }

    /// What there is to play at a label.
    pub(super) fn playable_at(&self, spot: Spot) -> Option<Video> {
        let scroll = self.tab.history[self.tab.current].scroll;
        let found = self.playable(scroll..scroll + self.rows).into_iter();
        let mut found = found.filter(|(other, _)| *other == spot);
        found.next().map(|(_, video)| video)
    }

    pub(super) fn play_source(&mut self, frame: FrameId, source: &str) {
        match self.look(frame, |page| video(page, source)) {
            Some(Ok(video)) => self.play(&video),
            Some(Err(message)) => self.message = Some(message),
            None => {}
        }
    }

    pub(super) fn play(&mut self, video: &Video) {
        self.message = Some(match self.player.play(video) {
            Ok(()) if video.is_page => "mpv looks for a video on this page".into(),
            Ok(()) => format!("Playing {} in mpv", video.name()),
            Err(message) => message,
        });
    }

    /// Everything in some rows that has an address to play, in reading order.
    fn playable(&self, rows: Range<usize>) -> Vec<(Spot, Video)> {
        let Some(page) = self.page() else {
            return Vec::new();
        };
        let page = page.borrow();
        let part = |frame| page.part(frame).unwrap_or(&page);
        let painting = &page.painting;
        let players = painting.all_media().filter_map(|(frame, media)| {
            let area = media.area.as_ref()?;
            let is_seen = area.rows.start < rows.end && area.rows.end > rows.start;
            let video = video(part(frame), media.source.as_ref()?).ok()?;
            let spot = Spot {
                id: 0,
                col: area.cols.start,
                row: area.rows.start.max(rows.start),
            };
            is_seen.then_some((spot, video))
        });
        let links = painting.grid.actions_in(rows.clone());
        let links = links.into_iter().filter_map(|spot| {
            let (frame, action) = painting.action(spot.id)?;
            let video = video(part(frame), action.address()?).ok()?;
            is_media_link(&video.url).then_some((spot, video))
        });
        let mut found: Vec<_> = players.chain(links).collect();
        found.sort_by_key(|(spot, _)| (spot.row, spot.col));
        // Many players have a link to the same file.
        let mut seen = HashSet::new();
        found.retain(|(_, video)| seen.insert(video.url.clone()));
        for (index, (spot, _)) in found.iter_mut().enumerate() {
            spot.id = index as Id;
        }
        found
    }

    /// What to play if there is nothing with an address on screen.
    fn playable_elsewhere(&self) -> Result<Video, &'static str> {
        const NOTHING: &str = "There is nothing to play on this page";
        let page = self.page().ok_or(NOTHING)?;
        let page = page.borrow();
        let scroll = self.tab.history[self.tab.current].scroll;
        let rows = scroll..scroll + self.rows;
        // The user probably means a player that they see, even if only its page knows what is in there.
        let shown = page.painting.all_media().find(|(_, media)| {
            let area = media.area.as_ref();
            area.is_some_and(|it| it.rows.start < rows.end && it.rows.end > rows.start)
        });
        let part = |frame| page.part(frame).unwrap_or(&page);
        let mut hidden = (page.painting.all_media()).filter(|(_, media)| media.area.is_none());
        let hidden =
            hidden.find_map(|(frame, media)| video(part(frame), media.source.as_ref()?).ok());
        if shown.is_none() {
            let mut players = page.painting.all_media();
            let has_players =
                players.any(|(_, media)| media.area.is_some() && media.source.is_some());
            let mut all = self
                .playable(0..page.painting.grid.height())
                .into_iter()
                .map(|(_, video)| video);
            match (all.next(), all.next()) {
                (Some(video), None) => return Ok(video),
                // Links to files are often other versions of the video that the page is about.
                (Some(_), Some(_)) if has_players || hidden.is_none() => {
                    return Err("There is something to play further up or down");
                }
                _ => {}
            }
        }
        if let Some(video) = hidden {
            return Ok(video);
        }
        let url = &shown.map_or(&*page, |(frame, _)| part(frame)).url;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(NOTHING);
        }
        if !self.player.can_search() {
            return Err("No video found. If you install yt-dlp, mpv can look for one");
        }
        Ok(Video {
            url: url.clone(),
            referer: None,
            is_page: true,
        })
    }

    /// Tells the user how to play what a page wanted to play itself after they have used it.
    pub(super) fn offer_to_play(&mut self, frame: FrameId) {
        let page = self.page();
        let state = page.and_then(|page| page.borrow_mut().live_state(frame));
        let is_touched = state.is_some_and(|(is_touched, _)| is_touched);
        if is_touched && self.message.is_none() && matches!(self.mode, Mode::Normal) {
            let press = self.keys.press(Command::Play);
            self.message = Some(format!("{press} to play this in mpv"));
        }
    }
}

/// What a page has at an address, if it may lead there.
fn video(page: &Page, source: &str) -> Result<Video, String> {
    let url = page.resolve(source)?;
    Ok(Video {
        referer: forms::referer(&page.url, &url),
        url,
        is_page: false,
    })
}

/// How to play a file instead of saving it.
pub(super) fn offered(offer: &Offer) -> Option<Video> {
    let request = offer.request()?;
    let is_web = matches!(request.url.scheme(), "http" | "https" | "file");
    if !is_web || !is_media_file(&offer.name) {
        return None;
    }
    let referer = request.headers.get("referer");
    Some(Video {
        url: request.url.clone(),
        referer: referer.and_then(|it| it.to_str().ok()).map(str::to_owned),
        is_page: false,
    })
}

#[cfg(test)]
mod tests;
