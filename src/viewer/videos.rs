//! Lets the user play the videos and sounds of a page, and stop the pictures that move.

use super::*;
use crate::gallery::Mover;
use crate::media::{Media, is_media_file, is_media_link};
use crate::player::Video;

/// Something on screen that the user can play.
#[derive(Clone)]
pub(super) enum Playable {
    /// Some have a player on the page.
    Video(Video, Option<Element>),
    /// The terminal plays this one as a part of the page.
    Picture(Mover),
}

impl Viewer {
    /// Plays what is on screen, or asks which one if there are several. If there is nothing, this is about
    /// the rest of the page. Pictures all move or stand still together, unless there is a video too. If one of the videos
    /// plays already, its player gets the keys again.
    pub(super) fn play_here(&mut self) {
        if self.plays_clip() {
            self.take_player();
            return;
        }
        let mut found = self.playable();
        if found.iter().all(|(_, it)| self.plays(it)) && self.take_player() {
            return;
        }
        let movers = found.iter().filter_map(|(_, it)| match it {
            Playable::Picture(mover) => Some(*mover),
            Playable::Video(..) => None,
        });
        let movers: Vec<_> = movers.collect();
        if !movers.is_empty() && movers.len() == found.len() {
            return self.move_or_stop(&movers);
        }
        if found.len() > 1 {
            let spots: Vec<_> = found.iter().map(|(spot, _)| *spot).collect();
            self.mode = Mode::Hints(Hints::new(Hint::Video, &spots, self.cols));
            return;
        }
        let video = match found.pop() {
            Some((_, Playable::Video(video, element))) => Some((video, element)),
            _ => None,
        };
        match video.map_or_else(|| self.playable_elsewhere(), Ok) {
            Ok((video, element)) => self.play(&video, element),
            Err(message) => self.message = Some(message.into()),
        }
    }

    /// Plays the one with a label from [`Self::play_here`]. The page has not changed since then.
    pub(super) fn play_label(&mut self, spot: Spot) {
        match self.playable_at(spot) {
            Some(it) if self.plays(&it) => {
                self.take_player();
            }
            Some(Playable::Video(video, element)) => self.play(&video, element),
            Some(Playable::Picture(mover)) => self.move_or_stop(&[mover]),
            None => {}
        }
    }

    /// What there is to play at a label.
    pub(super) fn playable_at(&self, spot: Spot) -> Option<Playable> {
        let mut found = self.playable().into_iter();
        found.find(|(other, _)| *other == spot).map(|(_, it)| it)
    }

    /// Whether a picture moves now.
    pub(super) fn is_moving(&self, mover: Mover) -> bool {
        self.gallery.is_moving(mover) == Some(true)
    }

    /// Stops these pictures if any of them moves, or else has all of them move.
    fn move_or_stop(&mut self, movers: &[Mover]) {
        let may_move = !movers.iter().any(|mover| self.is_moving(*mover));
        for mover in movers {
            self.gallery.set_moving(*mover, may_move);
        }
        let press = self.keys.press(Command::Play);
        self.message = Some(match (may_move, movers.len()) {
            (true, 1) => "The picture moves".into(),
            (true, count) => format!("{count} pictures move"),
            (false, 1) => format!("The picture stands still. {press} to have it move"),
            (false, count) => {
                format!("{count} pictures stand still. {press} to have them move")
            }
        });
    }

    pub(super) fn play_source(&mut self, frame: FrameId, source: &str) {
        let found = self.look(frame, |page| {
            let mut media = page.painting.all_media();
            let own =
                media.find(|(inner, media)| *inner == 0 && media.source.as_deref() == Some(source));
            let own = own.map(|(_, media)| media);
            let node = own.and_then(|media| media.node);
            let element = node.map(|node| Element { frame, node });
            let known = own.and_then(|media| video_of(page, media));
            let video = known.map_or_else(|| video(page, source), Ok);
            video.map(|video| (video, element))
        });
        match found {
            Some(Ok((video, element))) => self.play(&video, element),
            Some(Err(message)) => self.message = Some(message),
            None => {}
        }
    }

    /// Whether this is what plays already.
    fn plays(&self, playable: &Playable) -> bool {
        let Playable::Video(video, element) = playable else {
            return false;
        };
        self.show
            .as_ref()
            .is_some_and(|show| show.is_of(video, *element))
    }

    /// Plays something in its place on the page, or in a window of its own. `element` is the player that the page has for
    /// it.
    pub(super) fn play(&mut self, video: &Video, element: Option<Element>) {
        if self.plays_inside && self.gallery.cell().is_some() {
            return self.start_show(video, element);
        }
        self.message = Some(match self.player.play(video, None) {
            Ok(()) if video.is_page => "mpv looks for a video on this page".into(),
            Ok(()) => format!("Playing {} in mpv", video.name()),
            Err(message) => message,
        });
    }

    /// Everything on screen that the user can play, in reading order. The numbers of the places only say which one
    /// it is.
    fn playable(&self) -> Vec<(Spot, Playable)> {
        let Some(entry) = self.tab.history.get(self.tab.current) else {
            return Vec::new();
        };
        let rows = entry.scroll..entry.scroll + self.rows;
        let videos = self.videos(rows.clone()).into_iter();
        let videos = videos.map(|(spot, video, own)| (spot, Playable::Video(video, own)));
        let movers = self.movers(rows).into_iter();
        let movers = movers.map(|(spot, mover)| (spot, Playable::Picture(mover)));
        let mut found: Vec<_> = videos.chain(movers).collect();
        found.sort_by_key(|(spot, _)| (spot.row, spot.col));
        for (index, (spot, _)) in found.iter_mut().enumerate() {
            spot.id = index as Id;
        }
        found
    }

    /// The pictures in some rows that can move, each with the first of its cells there. The same file is only there
    /// once.
    fn movers(&self, rows: Range<usize>) -> Vec<(Spot, Mover)> {
        let (Some(page), Some(cell)) = (self.page(), self.gallery.cell()) else {
            return Vec::new();
        };
        let page = page.borrow();
        let (mut seen, mut files) = (HashSet::new(), HashSet::new());
        let cells = page.painting.grid.sharp_cells(rows);
        let first = cells.filter(|(_, _, id)| seen.insert(*id));
        let movers = first.filter_map(|(col, row, id)| {
            let (_, mover) = page.mover(id, cell)?;
            self.gallery.is_moving(mover)?;
            Some((Spot { id, col, row }, mover))
        });
        movers
            .filter(|(_, mover)| files.insert(mover.file()))
            .collect()
    }

    /// Everything in some rows that has an address to play, in reading order, with the players that belong to it.
    fn videos(&self, rows: Range<usize>) -> Vec<(Spot, Video, Option<Element>)> {
        let Some(page) = self.page() else {
            return Vec::new();
        };
        let page = page.borrow();
        let part = |frame| page.part(frame).unwrap_or(&page);
        let painting = &page.painting;
        let players = painting.all_media().filter_map(|(frame, media)| {
            let area = media.seen()?;
            let is_seen = area.rows.start < rows.end && area.rows.end > rows.start;
            let video = video_of(part(frame), media)?;
            let spot = Spot {
                id: 0,
                col: area.cols.start,
                row: area.rows.start.max(rows.start),
            };
            let element = media.node.map(|node| Element { frame, node });
            is_seen.then_some((spot, video, element))
        });
        let links = painting.grid.actions_in(rows.clone());
        let links = links.into_iter().filter_map(|spot| {
            let (frame, action) = painting.action(spot.id)?;
            let video = video(part(frame), action.address()?).ok()?;
            is_media_link(&video.url).then_some((spot, video, None))
        });
        let mut found: Vec<_> = players.chain(links).collect();
        found.sort_by_key(|(spot, ..)| (spot.row, spot.col));
        // Many players have a link to the same file.
        let mut owners = HashMap::new();
        for (_, video, element) in &found {
            let owner = owners.entry(video.url.clone()).or_insert(*element);
            *owner = owner.or(*element);
        }
        found.retain_mut(|(_, video, element)| {
            let owner = owners.remove(&video.url);
            *element = owner.flatten();
            owner.is_some()
        });
        found
    }

    /// The video without sound in a cell of the page.
    pub(super) fn clip_at(&self, row: usize, col: usize) -> Option<(Video, Element)> {
        let page = self.page()?;
        let page = page.borrow();
        let clips = page.painting.all_media().filter_map(|(frame, media)| {
            let area = media.area.as_ref().filter(|_| media.is_clip)?;
            let Area { cols, rows } = area;
            let is_there = cols.contains(&col) && rows.contains(&row);
            let (least_cols, least_rows) = playing::SMALLEST_CLIP;
            let is_large = cols.len() >= least_cols && rows.len() >= least_rows;
            (is_there && is_large).then_some((frame, media, cols.len() * rows.len()))
        });
        // Some pages have a large one behind everything.
        let (frame, media, _) = clips.min_by_key(|(.., size)| *size)?;
        let node = media.node?;
        let video = video_of(page.part(frame).unwrap_or(&page), media)?;
        Some((video, Element { frame, node }))
    }

    /// What to play if there is nothing with an address on screen.
    fn playable_elsewhere(&self) -> Result<(Video, Option<Element>), &'static str> {
        const NOTHING: &str = "There is nothing to play on this page";
        let page = self.page().ok_or(NOTHING)?;
        let page = page.borrow();
        let scroll = self.tab.history[self.tab.current].scroll;
        let rows = scroll..scroll + self.rows;
        // The user probably means a player that they see, even if only its page knows what is in there.
        let shown = page.painting.all_media().find(|(_, media)| {
            let area = media.seen();
            area.is_some_and(|it| it.rows.start < rows.end && it.rows.end > rows.start)
        });
        let part = |frame| page.part(frame).unwrap_or(&page);
        let element =
            |(frame, media): (FrameId, &Media)| media.node.map(|node| Element { frame, node });
        // The page can have a player for something that only the rest of it knows an address of.
        let any_player = || {
            let mut media = page.painting.all_media();
            media.find(|(_, media)| !media.is_sound && media.node.is_some())
        };
        let mut hidden = (page.painting.all_media()).filter(|(_, media)| media.seen().is_none());
        let hidden = hidden.find_map(|(frame, media)| {
            let video = video_of(part(frame), media)?;
            let has_player = media.node.is_some() || media.is_sound;
            let player = has_player.then_some((frame, media));
            Some((video, player.or_else(any_player).and_then(element)))
        });
        if shown.is_none() {
            let mut players = page.painting.all_media();
            let has_players =
                players.any(|(_, media)| media.seen().is_some() && media.source.is_some());
            let mut all = self
                .videos(0..page.painting.grid.height())
                .into_iter()
                .map(|(_, video, element)| (video, element));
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
        let video = Video {
            is_page: true,
            ..Video::new(url.clone(), None)
        };
        Ok((video, shown.or_else(any_player).and_then(element)))
    }

    /// Tells the user how to play what a page wanted to play itself after they have used it.
    pub(super) fn offer_to_play(&mut self, frame: FrameId) {
        let page = self.page();
        let state = page.and_then(|page| page.borrow_mut().live_state(frame));
        let is_touched = state.is_some_and(|(is_touched, _)| is_touched);
        if is_touched && self.message.is_none() && matches!(self.mode, Mode::Normal) {
            let press = self.keys.press(Command::Play);
            let place = if self.plays_inside { "" } else { " in mpv" };
            self.message = Some(format!("{press} to play this{place}"));
        }
    }
}

/// What a page has at an address, if it may lead there.
fn video(page: &Page, source: &str) -> Result<Video, String> {
    let url = page.resolve(source)?;
    let referer = forms::referer(&page.url, &url);
    Ok(Video::new(url, referer))
}

/// What a page has in a player, with all of its versions.
fn video_of(page: &Page, media: &Media) -> Option<Video> {
    let versions = media.versions.iter();
    let versions =
        versions.filter_map(|(height, source)| Some((*height, page.resolve(source).ok()?)));
    Some(Video {
        loops: media.loops,
        fills: media.fills,
        versions: versions.collect(),
        ..video(page, media.source.as_ref()?).ok()?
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
    let referer = referer.and_then(|it| it.to_str().ok()).map(str::to_owned);
    Some(Video::new(request.url.clone(), referer))
}

#[cfg(test)]
mod tests;
