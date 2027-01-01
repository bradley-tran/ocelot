//! What pages learn about the mouse.

use super::*;
use crate::wire::Pointed;

impl Running {
    /// Has the mouse rest on the first place that shows a text.
    fn point_at(&mut self, text: &str) {
        let all = self.text();
        let row = all.lines().position(|line| line.contains(text));
        let row = row.unwrap_or_else(|| panic!("no {text:?} in {all}"));
        let line = all.lines().nth(row).unwrap();
        let col = line[..line.find(text).unwrap()].chars().count();
        self.point(Some((row, col)), None);
    }

    fn point(&mut self, cell: Option<(usize, usize)>, node: Option<NodeId>) {
        let place = cell.map(|(row, col)| Pointed {
            node,
            row,
            col,
            plays_clips: true,
        });
        self.tell(ToPage::Point(place));
        self.catch_up();
    }
}

#[test]
fn pages_learn_where_the_mouse_rests() {
    let html = "<style>* { margin: 0 }</style><div id=a><p id=b>one</p><p id=c>two</p></div><p id=d>three</p><script>
        for (const type of ['over', 'enter', 'move', 'out', 'leave'])
            for (const el of [a, b, c, d]) el.addEventListener('mouse' + type, (event) => {
                if (event.eventPhase === 2) console.log(type, el.id, event.relatedTarget?.id, event.isTrusted);
            });
        d.addEventListener('mousemove', (event) => console.log(event.clientX, event.clientY, event.offsetX, event.offsetY, event.buttons));
        d.addEventListener('mouseenter', () => { console.log(window.open('/x')); });
    </script>";
    let mut page = Running::with_files(html, &[]);
    let mut steps = |step: &dyn Fn(&mut Running)| {
        page.log.clear();
        step(&mut page);
        page.log.join("\n").replace("log: ", "")
    };
    let first = steps(&|page| page.point_at("one"));
    assert_eq!(
        first,
        "over b undefined true\nenter a undefined true\nenter b undefined true\nmove b undefined true"
    );
    let second = steps(&|page| page.point_at("two"));
    assert_eq!(
        second,
        "out b c true\nleave b c true\nover c b true\nenter c b true\nmove c undefined true"
    );
    let same = steps(&|page| page.point_at("wo"));
    assert_eq!(same, "move c undefined true");
    let third = steps(&|page| page.point(Some((2, 3)), None));
    assert_eq!(
        third,
        "out c d true\nleave c d true\nleave a d true\nover d c true\nenter d c true\nnull\n\
         move d undefined true\n28 40 28 8 0"
    );
    let last = steps(&|page| page.point(None, None));
    assert_eq!(last, "out d undefined true\nleave d undefined true");
    assert_eq!(steps(&|page| page.point(None, None)), "");
}

#[test]
fn what_is_under_the_mouse_gets_its_styles() {
    let html = "<style>* { margin: 0 } ul { display: none } li:hover ul, .on ul { display: block }</style>
        <ol><li id=a>Cats<ul><li>Margay</ul><li id=b>Dogs<ul><li>Dhole</ul></ol><p>End</p><script>
        b.onmouseenter = () => console.log(b.matches(':hover'), document.querySelectorAll(':hover').length);</script>";
    let mut page = Running::with_files(html, &[]);
    assert!(!page.text().contains("Margay"));
    page.point_at("Cats");
    assert!(page.text().contains("Margay") && !page.text().contains("Dhole"));
    page.point_at("Margay");
    assert!(page.text().contains("Margay"), "the menu stays open");
    page.point_at("Dogs");
    assert!(!page.text().contains("Margay") && page.text().contains("Dhole"));
    assert_eq!(page.log, ["log: true 4"]);
    page.point(None, None);
    assert!(!page.text().contains("Dhole"));
}

#[test]
fn the_link_that_the_user_sees_is_what_counts() {
    let html = "<style>* { margin: 0 } button { position: absolute; top: 2px; left: 80px }</style><p id=p>text</p>
        <button id=b><i>press</i></button><script>
        document.onmouseover = (event) => console.log(event.target.id || event.target.tagName);</script>";
    let mut page = Running::with_files(html, &[]);
    let button = page.find("press");
    page.point(Some((0, 0)), Some(button));
    page.point(Some((0, 0)), None);
    page.point_at("press");
    page.point(Some((0, 12)), Some(NodeId::from_u64(u64::MAX)));
    assert_eq!(page.log[..3], ["log: b", "log: p", "log: I"]);
}

/// Most pages have styles for this, but those that have none do not have to be drawn again.
#[test]
fn the_mouse_alone_changes_nothing() {
    let html = "<p id=p>one</p><p>two</p>";
    let mut page = Running::with_files(&format!("{html}<script>1</script>"), &[]);
    page.view = None;
    page.tell(ToPage::Point(Some(Pointed {
        node: None,
        row: 1,
        col: 1,
        plays_clips: true,
    })));
    page.tell(ToPage::Explain);
    while !page
        .said
        .iter()
        .any(|said| matches!(said, FromPage::Waits(_)))
    {
        page.next();
    }
    assert!(page.view.is_none());
}

/// Many pages only show a video once it plays, and only start it when the mouse is there.
#[test]
fn pages_can_play_clips_where_the_mouse_is() {
    let html = "<style>* { margin: 0 } .card { width: 160px; height: 64px } video { display: none; width: 160px; height: 64px }
        .on { display: block }</style><div class=card id=a><video src=/a.mp4 loop></video><p>Cat</p></div>
        <div class=card id=b><video src=/b.mp4 muted></video><p>Dog</p></div><p>End</p><script>
        for (const card of [a, b]) {
            const video = card.firstChild;
            for (const type of ['play', 'playing', 'pause']) video.addEventListener(type, () => { console.log(type, card.id, video.paused); video.className = video.paused ? '' : 'on'; });
            card.onmouseenter = () => video.play().then(() => console.log('started', video.readyState), (error) => console.log(error.name));
            card.onmouseleave = () => video.pause();
        }
        console.log(a.firstChild.muted, b.firstChild.muted);
        a.firstChild.muted = true;
        b.firstChild.play().catch((error) => console.log(error.name));
    </script>";
    let mut page = Running::with_files(html, &[]);
    assert_eq!(page.log, ["log: false true", "log: NotAllowedError"]);
    let media = &page.view().painting.media;
    assert!(
        media
            .iter()
            .all(|media| media.is_clip && media.area.is_none())
    );
    assert!(media[0].loops);
    page.log.clear();
    page.point_at("Cat");
    assert_eq!(
        page.log,
        [
            "log: started 4",
            "log: play a false",
            "log: playing a false"
        ]
    );
    assert!(page.view().painting.media[0].area.is_some());
    page.log.clear();
    page.point_at("End");
    assert_eq!(page.log, ["log: pause a true"]);
    assert!(page.view().painting.media[0].area.is_none());
    // Ocelot has started this one by itself.
    page.log.clear();
    let node = page.view().painting.media[1].node.unwrap();
    for is_on in [true, false] {
        page.tell(ToPage::Play {
            node,
            is_on,
            is_clip: true,
        });
        page.catch_up();
    }
    assert_eq!(
        page.log,
        [
            "log: play b false",
            "log: playing b false",
            "log: pause b true"
        ]
    );
}

/// This is what the cards of Mixkit do.
#[test]
fn pages_can_wait_until_a_clip_has_loaded() {
    let html = "<style>* { margin: 0 } #card { position: relative; width: 160px; height: 64px } #in { position: absolute; inset: 0; opacity: 0 }
        .loaded #in { opacity: 1 } video { width: 160px; height: 64px }</style><div id=card><p>Cat</p><div id=in><video src=/a.mp4 muted preload=none></video></div></div><p>End</p><script>
        const video = document.querySelector('video');
        card.addEventListener('mouseover', () => {
            console.log(video.readyState === video.HAVE_NOTHING);
            video.onloadeddata = () => video.play().then(() => { card.className = 'loaded'; console.log('plays'); });
            video.load();
        });
        card.addEventListener('mouseout', () => video.pause());</script>";
    let mut page = Running::with_files(html, &[]);
    let look = |page: &Running| {
        let media = &page.view().painting.media[0];
        (media.area.is_some(), media.is_hidden)
    };
    assert_eq!(look(&page), (true, true));
    page.point_at("Cat");
    assert_eq!(page.log, ["log: true", "log: plays"]);
    assert_eq!(look(&page), (true, false));
}

#[test]
fn only_players_that_need_it_can_put_videos_together() {
    let html = "<video id=v></video><script>
        if (!window.MediaSource) console.log('none');
        else {
            const source = new MediaSource(), url = URL.createObjectURL(source);
            const kinds = ['video/mp4; codecs=\"avc1.42E01E\"', 'video/strange'];
            console.log(...kinds.map((kind) => MediaSource.isTypeSupported(kind)), url.startsWith('blob:https://'));
            v.src = url;
            console.log(source.readyState, source.sourceBuffers.length, v.currentSrc === url);
            try { source.addSourceBuffer(kinds[0]) } catch (error) { console.log(error.name) }
            source.onsourceopen = () => console.log('open');
            v.play().catch((error) => console.log(error.name));
        }
        </script>";
    for (url, wanted) in [
        ("https://a.test/", &["log: none"][..]),
        ("https://notyoutube.com/", &["log: none"]),
        (
            "https://www.youtube.com/watch?v=1",
            &[
                "log: true false true",
                "log: closed 0 true",
                "log: InvalidStateError",
                "log: NotAllowedError",
            ],
        ),
    ] {
        let mut page = Running::begin_at(url, html, &[], Databases::default(), false);
        page.settle();
        assert_eq!(page.log, wanted, "{url}");
    }
}
