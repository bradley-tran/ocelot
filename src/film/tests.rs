use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use blitz_dom::net::MovingFile;
use blitz_traits::net::Bytes;
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Rgba, RgbaImage};

use super::*;

/// Three frames with 16x12 pixels, in which a red square goes over a white ground. They take 50, 60 and 70 ms.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAABAAAAAMCAYAAABr5z2BAAAACGFjVEwAAAADAAAAAiDj2+wAAAAaZmNUTAAAAAAAAAAQAAAADAAAAAAAAAAA\
    AAEAFAAAdGl39AAAADBJREFUeJxj/P///38GCgATJZoHhwGM/xkYUMOAxCBhotQFTANuAAupfqa6CwbeAAAxxwoPVMD5kQAAABpmY1RMAAAAAQAA\
    AAgAAAAEAAAAAAAAAAQAAwAyAACIPzoJAAAAH2ZkQVQAAAACeJxj/P///38GZMDIiMJlQuFhAZQrAAAHjwQGKfUyJgAAABpmY1RMAAAAAwAAAAgA\
    AAAEAAAABAAAAAQABwBkAABIwW6gAAAAH2ZkQVQAAAAEeJxj/P///38GZMDIiMJlQuFhAZQrAAAHjwQGLEk8aAAAAABJRU5ErkJggg==";
const WEBP: &str = "UklGRsoAAABXRUJQVlA4WAoAAAACAAAADwAACwAAQU5JTQYAAAAAAAAAAwBBTk1GNgAAAAAAAAAAAA8AAAsAADIAAAJWUDhMHgAAAC8PwAIA\
    DzD/8z//8x9aEAsm/rYZ7Mohov/jANDsAUFOTUYsAAAAAAAAAgAABwAAAwAAPAAAAFZQOEwTAAAALwfAAAAPMP/zP//zH1roQ0T/AwBBTk1GLAAA\
    AAIAAAIAAAcAAAMAAEYAAABWUDhMEwAAAC8HwAAADzD/8z//8x9a6ENE/wMA";

/// Its frames use every way to cover others and to go away. Some have lost details, and some are half clear.
const PARTS: &str = "UklGRrYBAABXRUJQVlA4WAoAAAASAAAAHwAAFwAAQU5JTQYAAAAAAAAAAABBTk1GKgAAAAAAAAAAAB8AABcAADIAAABWUDhMEQAAAC8fwAUAB1\
    CeUhS5/4GI6H8AAEFOTUZKAAAAAgAAAgAABwAABwAAMgAAAVZQOCAyAAAAEAIAnQEqCAAIAADAEiWgAnS6AfgB+gADyAD+8ql//gzB6fM/+HKf\
    /lR+KKi6/+UiAABBTk1GKgAAAAcAAAMAAAkAAAcAADIAAABWUDhMEQAAAC8JwAEQB1DkKpSngIGI6H8AAEFOTUYqAAAACAAABAAABwAABwAAMg\
    AAA1ZQOEwRAAAALwfAARAHUPjql6JkgYjofwAAQU5NRkoAAAABAAAGAAALAAAHAAAyAAABVlA4IDIAAADQAQCdASoMAAgAAMASJaACdLoB+AAD\
    sAD+9IiH/tLP0rH0rH8Un/68y+vMvrzL/rrQAEFOTUZQAAAAAAAAAAAAHwAAFwAAMgAAAEFMUEgKAAAAAQdQvIgIRET/A1ZQOCAmAAAA0AIAnQ\
    EqIAAYAD4xGIpDoiGhFAQAIAMEtIAAHtHQAAD+82IAAAA=";

/// How many frames and plays a file says that it has.
fn found(file: &[u8]) -> Option<(u32, u32)> {
    let moving = MovingFile::of(&Bytes::copy_from_slice(file))?;
    Some((moving.frames, moving.plays))
}

/// A GIF with these pictures, and how long each of them takes. All of them can only have a few colors.
pub fn gif(pictures: &[(RgbaImage, u32)], repeat: Option<Repeat>) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = GifEncoder::new_with_speed(&mut file, 1);
    if let Some(repeat) = repeat {
        encoder.set_repeat(repeat).unwrap();
    }
    for (picture, millis) in pictures {
        let delay = Delay::from_numer_denom_ms(*millis, 1);
        let frame = image::Frame::from_parts(picture.clone(), 0, 0, delay);
        encoder.encode_frame(frame).unwrap();
    }
    drop(encoder);
    file
}

/// A picture with stripes in which a square is at another place in each step.
pub fn step(width: u32, height: u32, step: u32) -> RgbaImage {
    let (left, top) = (step * 7 % (width - 5), step * 5 % (height - 5));
    RgbaImage::from_fn(width, height, |x, y| {
        let is_in = (left..left + 5).contains(&x) && (top..top + 5).contains(&y);
        Rgba(match (is_in, x / 3 % 2 == 0) {
            (true, _) => [250, 40, 10, 255],
            (_, true) => [20, 90, 200, 255],
            (_, false) => [240, 230, 80, 255],
        })
    })
}

/// What a page has of a file.
fn read(file: &[u8]) -> RasterImageData {
    let first = image::load_from_memory(file).unwrap().into_rgba8();
    let (width, height) = first.dimensions();
    RasterImageData {
        moving: MovingFile::of(&Bytes::copy_from_slice(file)),
        ..RasterImageData::new(width, height, first.into_raw().into())
    }
}

/// How to make a film of all of a picture.
fn recipe(image: RasterImageData, size: (u32, u32), cell: (u16, u16)) -> Recipe {
    let part = Rect::new(0.0, 0.0, image.width.into(), image.height.into());
    Recipe {
        image,
        part,
        size,
        filter: Filter::default(),
        cell,
    }
}

fn film(recipe: &Recipe) -> Film {
    let Made::Film(film) = recipe.make(|| true) else {
        panic!("there is no film");
    };
    assert!(film.is_valid());
    film
}

/// All frames as the terminal puts them together.
fn whole_frames(film: &Film) -> Vec<RgbaImage> {
    let mut picture = RgbaImage::new(film.size.0, film.size.1);
    let frames = film.frames.iter().map(|frame| {
        let mut pixels = Vec::new();
        let mut packed = ZlibDecoder::new(&frame.pixels[..]);
        packed.read_to_end(&mut pixels).unwrap();
        let part = RgbaImage::from_raw(frame.size.0, frame.size.1, pixels).unwrap();
        for (x, y, color) in part.enumerate_pixels() {
            picture.put_pixel(frame.corner.0 + x, frame.corner.1 + y, *color);
        }
        picture.clone()
    });
    frames.collect()
}

#[test]
fn files_say_how_many_frames_they_have() {
    let step = |at| (step(16, 12, at), 50);
    let two = [step(0), step(1)];
    assert_eq!(found(&gif(&two[..1], Some(Repeat::Infinite))), None);
    assert_eq!(found(&gif(&two, Some(Repeat::Infinite))), Some((2, 0)));
    assert_eq!(found(&gif(&two, None)), Some((2, 1)));
    // This is how often it is shown again.
    assert_eq!(found(&gif(&two, Some(Repeat::Finite(4)))), Some((2, 5)));
    let many: Vec<_> = (0..40).map(step).collect();
    assert_eq!(found(&gif(&many, Some(Repeat::Infinite))), Some((40, 0)));
    assert_eq!(found(&BASE64.decode(PNG).unwrap()), Some((3, 2)));
    assert_eq!(found(&BASE64.decode(WEBP).unwrap()), Some((3, 3)));
    let mut png = Cursor::new(Vec::new());
    two[0].0.write_to(&mut png, ImageFormat::Png).unwrap();
    assert_eq!(found(png.get_ref()), None);
}

#[test]
fn broken_files_do_no_harm() {
    let pictures: Vec<_> = (0..4).map(|at| (step(16, 12, at), 50)).collect();
    let files = [
        gif(&pictures, Some(Repeat::Infinite)),
        BASE64.decode(PNG).unwrap(),
        BASE64.decode(WEBP).unwrap(),
    ];
    let whole = read(&files[0]);
    for file in files {
        for end in 0..file.len() {
            let Some(moving) = MovingFile::of(&Bytes::copy_from_slice(&file[..end])) else {
                continue;
            };
            let image = RasterImageData {
                moving: Some(moving),
                ..whole.clone()
            };
            let Made::Film(film) = recipe(image, (2, 1), (8, 12)).make(|| true) else {
                continue;
            };
            assert!(film.is_valid());
        }
    }
    for start in [
        &b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffIHDR"[..],
        b"RIFF\0\0\0\0WEBPVP8X\xff\xff\xff\xff",
        b"GIF89a\x01\0\x01\0\xff\0\0",
        b"GIF",
    ] {
        assert_eq!(found(start), None);
    }
}

#[test]
fn frames_only_have_what_is_new() {
    let pictures: Vec<_> = (0..6).map(|at| (step(80, 48, at), 40 + at * 10)).collect();
    let file = gif(&pictures, Some(Repeat::Finite(1)));
    let film = film(&recipe(read(&file), (10, 3), (8, 16)));
    assert_eq!((film.size, film.plays), ((80, 48), 2));
    let times: Vec<_> = film.frames.iter().map(|frame| frame.millis).collect();
    assert_eq!(times, [40, 50, 60, 70, 80, 90]);
    assert_eq!(film.length(), 390);
    for (frame, (picture, _)) in whole_frames(&film).iter().zip(&pictures) {
        assert!(frame == picture);
    }
    // Two squares touch at most 12x10 pixels.
    for frame in &film.frames[1..] {
        assert!(frame.size.0 <= 12 && frame.size.1 <= 10, "{:?}", frame.size);
    }
    // Kitty makes a whole picture of the last one.
    let whole = 80 * 48 * 4;
    let weight = film.weight();
    assert!((whole * 2..whole * 3).contains(&weight), "{weight}");
}

#[test]
fn png_and_webp_move_too() {
    for (file, plays) in [(PNG, 2), (WEBP, 3)] {
        let film = film(&recipe(
            read(&BASE64.decode(file).unwrap()),
            (2, 1),
            (8, 12),
        ));
        assert_eq!((film.size, film.plays), ((16, 12), plays));
        let times: Vec<_> = film.frames.iter().map(|frame| frame.millis).collect();
        assert_eq!(times, [50, 60, 70]);
        for (step, frame) in (0..).zip(whole_frames(&film)) {
            for (x, y, color) in frame.enumerate_pixels() {
                let is_red = (4 * step..4 * step + 4).contains(&x) && (4..8).contains(&y);
                let expected = if is_red { [255, 0, 0, 255] } else { [255; 4] };
                assert_eq!(color.0, expected, "{plays}, {step}: {x}, {y}");
            }
        }
    }
}

#[test]
fn frames_of_any_size_are_like_pictures_of_that_size() {
    let pictures: Vec<_> = (0..5).map(|at| (step(61, 47, at), 100)).collect();
    let image = read(&gif(&pictures, Some(Repeat::Infinite)));
    for (size, cell, part) in [
        ((13, 5), (9, 19), Rect::new(0.0, 0.0, 61.0, 47.0)),
        ((3, 2), (7, 11), Rect::new(0.0, 0.0, 61.0, 47.0)),
        ((9, 4), (10, 22), Rect::new(3.5, 7.25, 40.0, 44.0)),
    ] {
        let recipe = Recipe {
            part,
            ..recipe(image.clone(), size, cell)
        };
        let film = film(&recipe);
        let (width, height) = (size.0 * u32::from(cell.0), size.1 * u32::from(cell.1));
        assert_eq!(film.size, (width, height));
        assert_eq!(film.frames.len(), 5);
        for (frame, (picture, _)) in whole_frames(&film).iter().zip(&pictures) {
            let pixels = picture.as_raw().clone().into();
            let image = RasterImageData::new(61, 47, pixels);
            let whole = Size::new(width.into(), height.into());
            let picture = Picture::from_raster(&image);
            let colors = picture.pixels(part, whole, &(0..width), &(0..height));
            assert!(
                frame.as_raw() == &to_bytes(colors, &recipe.filter),
                "{size:?}"
            );
        }
    }
}

#[test]
fn nothing_happens_where_nobody_sees_it() {
    let still = step(80, 48, 0);
    let mut pictures = vec![(still.clone(), 100); 3];
    let image = |pictures: &[_]| read(&gif(pictures, Some(Repeat::Infinite)));
    // All frames are the same.
    assert_eq!(
        recipe(image(&pictures), (10, 3), (8, 16)).make(|| true),
        Made::Nothing
    );
    pictures.push((step(80, 48, 1), 5));
    let whole = recipe(image(&pictures), (10, 3), (8, 16));
    let times: Vec<_> = film(&whole)
        .frames
        .iter()
        .map(|frame| frame.millis)
        .collect();
    assert_eq!(times, [300, 100]);
    // Only a part of the picture is shown, and nothing changes in there.
    let part = Recipe {
        part: Rect::new(40.0, 0.0, 80.0, 48.0),
        ..recipe(whole.image.clone(), (5, 3), (8, 16))
    };
    assert_eq!(part.make(|| true), Made::Nothing);
    // Nobody waits for it anymore.
    assert_eq!(whole.make(|| false), Made::Nothing);
}

#[test]
fn what_has_too_much_stands_still() {
    let pictures: Vec<_> = (0..3).map(|at| (step(80, 48, at), 50)).collect();
    let image = read(&gif(&pictures, None));
    let with = |frames: u32, side: u32| {
        let moving = image.moving.clone().unwrap();
        let moving = Some(MovingFile { frames, ..moving });
        let (width, height) = (side, side);
        RasterImageData {
            width,
            height,
            moving,
            ..image.clone()
        }
    };
    let can_be_made = |frames, side, size| can_be_made(&with(frames, side), size);
    assert!(can_be_made(500, 1000, (256, 256)));
    assert!(!can_be_made(501, 1000, (256, 256)));
    assert!(!can_be_made(500, 2000, (256, 256)));
    assert!(!can_be_made(3, 1000, (257, 2)) && !can_be_made(3, 1000, (2, 257)));
    let plain = RasterImageData {
        moving: None,
        ..image.clone()
    };
    assert!(!super::can_be_made(&plain, (2, 2)));
    // The file has more frames than it says, or another size.
    assert_eq!(
        recipe(with(2, 80), (2, 2), (8, 16)).make(|| true),
        Made::Nothing
    );
}

#[test]
fn many_frames_are_not_larger_than_in_the_file() {
    let image = read(&gif(
        &[(step(100, 60, 0), 50), (step(100, 60, 1), 50)],
        None,
    ));
    let recipe = recipe(image, (100, 30), (10, 20));
    assert_eq!(recipe.size_of_frames(2), (1000, 600));
    let (width, height) = recipe.size_of_frames(400);
    assert_eq!((width, height), (100, 60));
    // This place has other proportions than the picture, so that is a little wider.
    let recipe = Recipe {
        size: (100, 27),
        cell: (9, 19),
        ..recipe
    };
    let (width, height) = recipe.size_of_frames(400);
    let error = f64::from(width) / f64::from(height) / (900.0 / 513.0) - 1.0;
    assert!(
        (60..=70).contains(&height) && error.abs() < 0.002,
        "{width}x{height}"
    );
}

#[test]
fn only_real_films_get_out_of_a_page() {
    let pictures: Vec<_> = (0..3).map(|at| (step(80, 48, at), 50)).collect();
    let good = film(&recipe(read(&gif(&pictures, None)), (10, 3), (8, 16)));
    let mut bad = Vec::new();
    let mut with = |what, change: &dyn Fn(&mut Film)| {
        let mut film = good.clone();
        change(&mut film);
        bad.push((what, film));
    };
    with("one frame", &|film| film.frames.truncate(1));
    with("too many frames", &|film| {
        let last = film.frames[2].clone();
        film.frames.extend(std::iter::repeat_n(last, 498));
    });
    with("another size", &|film| film.size.0 += 1);
    with("no size", &|film| film.size = (0, 0));
    with("a huge size", &|film| {
        film.size = (u32::MAX, u32::MAX);
        film.frames[0].size = film.size;
    });
    with("a first frame that is not whole", &|film| {
        film.frames.reverse()
    });
    with("a part outside", &|film| film.frames[1].corner.0 = 79);
    with("a part far outside", &|film| {
        film.frames[1].corner.1 = u32::MAX
    });
    with("an empty part", &|film| film.frames[1].size.0 = 0);
    with("no time", &|film| film.frames[1].millis = 0);
    with("too much time", &|film| film.frames[1].millis = u32::MAX);
    with("too few pixels", &|film| {
        film.frames[1].pixels = packed(&[1; 40])
    });
    with("too many pixels", &|film| {
        film.frames[0].pixels = packed(&vec![0; 1 << 24])
    });
    with("something else", &|film| {
        film.frames[1].pixels = b"pixels".to_vec()
    });
    for (what, film) in bad {
        assert!(!film.is_valid(), "{what}");
        assert!(!Made::Film(film).is_valid(), "{what}");
    }
}

#[test]
fn parts_of_a_webp_cover_each_other_and_go_away() {
    // This is what the library of the people who have made the format says about some pixels.
    const PLACES: [(u32, u32); 7] = [
        (1, 1),
        (6, 6),
        (15, 7),
        (18, 10),
        (23, 9),
        (4, 14),
        (30, 22),
    ];
    const BLUE: [u8; 4] = [20, 60, 200, 255];
    const MIXED: [u8; 4] = [14, 130, 129, 255];
    const GRAY: [u8; 4] = [89, 89, 89, 120];
    const YELLOW: [u8; 4] = [250, 240, 20, 100];
    const CLEAR: [u8; 4] = [0; 4];
    let expected = [
        [BLUE; 7],
        [BLUE, [251, 39, 10, 255], BLUE, BLUE, BLUE, BLUE, BLUE],
        [BLUE, CLEAR, MIXED, MIXED, MIXED, BLUE, BLUE],
        [BLUE, CLEAR, MIXED, YELLOW, YELLOW, BLUE, BLUE],
        [BLUE, CLEAR, MIXED, CLEAR, CLEAR, [199, 30, 162, 255], BLUE],
        [
            [52, 74, 148, 255],
            GRAY,
            [49, 111, 110, 255],
            GRAY,
            GRAY,
            GRAY,
            [52, 74, 148, 255],
        ],
    ];
    let film = film(&recipe(
        read(&BASE64.decode(PARTS).unwrap()),
        (4, 2),
        (8, 12),
    ));
    let frames = whole_frames(&film);
    assert_eq!((frames.len(), film.plays), (6, 0));
    for (step, (frame, expected)) in frames.iter().zip(expected).enumerate() {
        for ((x, y), expected) in PLACES.into_iter().zip(expected) {
            let seen = frame.get_pixel(x, y).0;
            let mut parts = seen.into_iter().zip(expected);
            let is_near = |(a, b): (u8, u8)| a.abs_diff(b) <= 2;
            assert!(
                parts.all(is_near),
                "{step}: {seen:?} at {x}, {y}, not {expected:?}"
            );
        }
    }
}
