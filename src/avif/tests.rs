use std::process::ExitCode;

use tokio::runtime::Runtime;

use super::*;

#[test]
#[ignore = "this is the program that decodes pictures for the other tests"]
fn picture_process() {
    assert_eq!(run(), ExitCode::SUCCESS);
}

/// A picture with 64 by 32 pixels. Its corners are red, green, blue and white.
pub const CORNERS: &[u8] = include_bytes!("tests/full.avif");
/// A picture of the same size without colors. Its left half is black, and the other one white.
const HALVES: &[u8] = include_bytes!("tests/gray.avif");

/// What the four corners show, starting with the upper ones.
fn corners(raster: &Raster) -> [&'static str; 4] {
    let (right, bottom) = (raster.width - 1, raster.height - 1);
    [(0, 0), (right, 0), (0, bottom), (right, bottom)].map(|(x, y)| name(raster, x, y))
}

fn name(raster: &Raster, x: usize, y: usize) -> &'static str {
    let [colors @ .., alpha] = raster.pixels[y * raster.width + x];
    if alpha < 5 {
        return "nothing";
    }
    assert!(alpha > 250, "{alpha}");
    // Small differences are normal for pictures that are packed like this.
    let is_on = colors.map(|color| {
        assert!(!(5..=250).contains(&color), "{colors:?}");
        color > 250
    });
    match is_on {
        [true, false, false] => "red",
        [false, true, false] => "green",
        [false, false, true] => "blue",
        [true, true, true] => "white",
        [false, false, false] => "black",
        _ => panic!("{colors:?}"),
    }
}

/// Something in a file: what it is, its data and its properties.
type Part = (&'static [u8; 4], Vec<u8>, Vec<Vec<u8>>);

fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = (content.len() as u32 + 8).to_be_bytes();
    [&size[..], kind, content].concat()
}

fn numbers<const N: usize>(numbers: [u32; N]) -> Vec<u8> {
    numbers.map(u32::to_be_bytes).concat()
}

/// A file with some parts, which have the numbers 1, 2, 3 and so on. The first one is the picture.
/// All data goes into the same box as the description.
fn file(parts: &[Part], links: &[(&[u8; 4], u8, &[u8])]) -> Vec<u8> {
    let start = [0; 4];
    let (mut kinds, mut places, mut data) = (Vec::new(), Vec::new(), Vec::new());
    let (mut properties, mut owners) = (Vec::new(), Vec::new());
    let mut count = 0;
    for (index, (kind, content, wanted)) in parts.iter().enumerate() {
        let id = index as u8 + 1;
        kinds.extend(boxed(
            b"infe",
            &[&[2, 0, 0, 0, 0, id, 0, 0], &kind[..], &[0]].concat(),
        ));
        // It is in there, in two pieces.
        places.extend([0, id, 0, 1, 0, 0, 0, 2]);
        let half = content.len() / 2;
        for piece in [&content[..half], &content[half..]] {
            places.extend(numbers([data.len() as u32, piece.len() as u32]));
            data.extend_from_slice(piece);
        }
        owners.extend([0, id, wanted.len() as u8]);
        for property in wanted {
            properties.extend_from_slice(property);
            count += 1;
            owners.push(count);
        }
    }
    let links = links.iter().map(|(kind, from, to)| {
        let count = (to.len() as u16).to_be_bytes();
        let to: Vec<u8> = to.iter().flat_map(|id| [0, *id]).collect();
        boxed(kind, &[&[0, *from][..], &count, &to].concat())
    });
    let links: Vec<u8> = links.flatten().collect();
    let count = [0, parts.len() as u8];
    let about = [
        &start[..],
        &boxed(b"pitm", &[0, 0, 0, 0, 0, 1]),
        &boxed(b"iinf", &[&start[..], &count, &kinds].concat()),
        &boxed(
            b"iloc",
            &[&[1, 0, 0, 0, 0x44, 0], &count[..], &places].concat(),
        ),
        &boxed(b"iref", &[&start[..], &links].concat()),
        &boxed(
            b"iprp",
            &[
                boxed(b"ipco", &properties),
                boxed(b"ipma", &[&start[..], &[0, 0], &count, &owners].concat()),
            ]
            .concat(),
        ),
        &boxed(b"idat", &data),
    ];
    let head = boxed(b"ftyp", b"avif\0\0\0\0avifmif1");
    [head, boxed(b"meta", &about.concat())].concat()
}

/// The decoder's part of a file.
fn core(file: &[u8]) -> Vec<u8> {
    let contents = Contents::read(file).unwrap();
    contents.data(contents.main).unwrap()
}

fn picture(properties: &[Vec<u8>]) -> Part {
    (b"av01", core(CORNERS), properties.to_vec())
}

fn alpha(core: Vec<u8>) -> Part {
    let name = b"\0\0\0\0urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0";
    (b"av01", core, vec![boxed(b"auxC", name)])
}

fn turn(angle: u8) -> Vec<u8> {
    boxed(b"irot", &[angle])
}

fn flip(axis: u8) -> Vec<u8> {
    boxed(b"imir", &[axis])
}

#[test]
fn every_way_to_store_colors_is_known() {
    let files: [&[u8]; 5] = [
        CORNERS,
        // Few numbers for the colors, and not all that would fit into 10 bits.
        include_bytes!("tests/narrow.avif"),
        // Red, green and blue as they are.
        include_bytes!("tests/plain.avif"),
        include_bytes!("tests/differences.avif"),
        include_bytes!("tests/exact.avif"),
    ];
    for (index, file) in files.iter().enumerate() {
        let raster = decode(file).unwrap();
        assert_eq!((raster.width, raster.height), (64, 32), "{index}");
        assert_eq!(
            corners(&raster),
            ["red", "green", "blue", "white"],
            "{index}"
        );
        // The colors meet in the middle.
        let middle = [(29, 13), (34, 13), (29, 18), (34, 18)].map(|(x, y)| name(&raster, x, y));
        assert_eq!(middle, ["red", "green", "blue", "white"], "{index}");
    }
    // Some files have something else behind the picture.
    let end = [core(CORNERS), vec![0xff; 9]].concat();
    let raster = decode(&file(&[(b"av01", end, vec![])], &[])).unwrap();
    assert_eq!(corners(&raster), ["red", "green", "blue", "white"]);
    let gray = decode(HALVES).unwrap();
    assert_eq!(corners(&gray), ["black", "white", "black", "white"]);

    // The file can know better than the picture. These are the numbers of red as green, blue and red.
    let colors = |matrix: u8| {
        boxed(
            b"colr",
            &[b"nclx\0\x01\0\x0d\0", &[matrix, 0x80][..]].concat(),
        )
    };
    let raster = decode(&file(&[picture(&[colors(0)])], &[])).unwrap();
    assert!(raster.pixels[0][0] > 250 && (70..80).contains(&raster.pixels[0][1]));
    let raster = decode(&file(&[picture(&[colors(6)])], &[])).unwrap();
    assert_eq!(corners(&raster), ["red", "green", "blue", "white"]);
}

#[test]
fn pictures_can_be_turned_and_cut() {
    let crop = |width: u32, height: u32, right: i32, down: i32| {
        // Everything is in halves.
        let [width, height] = [width, height].map(|length| length * 2);
        boxed(
            b"clap",
            &numbers([width, 2, height, 2, right as u32, 2, down as u32, 2]),
        )
    };
    for (properties, size, expected) in [
        (vec![turn(0)], (64, 32), ["red", "green", "blue", "white"]),
        (vec![turn(1)], (32, 64), ["green", "white", "red", "blue"]),
        (vec![turn(2)], (64, 32), ["white", "blue", "green", "red"]),
        (vec![turn(3)], (32, 64), ["blue", "red", "white", "green"]),
        (vec![flip(0)], (64, 32), ["blue", "white", "red", "green"]),
        (vec![flip(1)], (64, 32), ["green", "red", "white", "blue"]),
        // The order matters.
        (
            vec![turn(1), flip(1)],
            (32, 64),
            ["white", "green", "blue", "red"],
        ),
        (
            vec![flip(1), turn(1)],
            (32, 64),
            ["red", "blue", "green", "white"],
        ),
        // The middle, the upper left corner and the lower right one.
        (
            vec![crop(20, 10, 0, 0)],
            (20, 10),
            ["red", "green", "blue", "white"],
        ),
        (vec![crop(20, 10, -44, -22)], (20, 10), ["red"; 4]),
        (vec![crop(21, 11, 43, 21)], (21, 11), ["white"; 4]),
        (
            vec![crop(20, 10, -44, 0), turn(1)],
            (10, 20),
            ["red", "blue", "red", "blue"],
        ),
        // These make no sense.
        (
            vec![crop(20, 10, -45, 0)],
            (64, 32),
            ["red", "green", "blue", "white"],
        ),
        (
            vec![crop(0, 10, 0, 0)],
            (64, 32),
            ["red", "green", "blue", "white"],
        ),
        (
            vec![boxed(b"clap", &[0; 32])],
            (64, 32),
            ["red", "green", "blue", "white"],
        ),
    ] {
        let raster = decode(&file(&[picture(&properties)], &[])).unwrap();
        assert_eq!((raster.width, raster.height), size, "{properties:x?}");
        assert_eq!(corners(&raster), expected, "{properties:x?}");
    }
}

#[test]
fn pictures_can_be_made_of_tiles() {
    let whole = picture(&[]);
    // Three beside each other and two on top of each other. Not all of them is wanted.
    let short = |width: u16, height: u16| {
        let [a, b] = width.to_be_bytes();
        let [c, d] = height.to_be_bytes();
        vec![0, 0, 1, 2, a, b, c, d]
    };
    let mut parts = vec![(b"grid", short(150, 40), vec![turn(2)])];
    parts.extend(std::iter::repeat_n(whole.clone(), 6));
    let links: &[(&[u8; 4], u8, &[u8])] = &[(b"dimg", 1, &[2, 3, 4, 5, 6, 7])];
    let raster = decode(&file(&parts, links)).unwrap();
    assert_eq!((raster.width, raster.height), (150, 40));
    // This is upside down.
    let at = |x: usize, y: usize| name(&raster, 149 - x, 39 - y);
    let row = |y| [2, 60, 66, 126, 130, 149].map(|x| at(x, y));
    assert_eq!(row(0), ["red", "green", "red", "green", "red", "red"]);
    assert_eq!(row(31), ["blue", "white", "blue", "white", "blue", "blue"]);
    assert_eq!(row(34), row(0));

    // Large ones have longer numbers.
    let long = |width: u32, height: u32| [vec![0, 1, 0, 0], numbers([width, height])].concat();
    let grid = |data: Vec<u8>, links: &[(&[u8; 4], u8, &[u8])]| {
        decode(&file(&[(b"grid", data, vec![]), whole.clone()], links))
    };
    let raster = grid(long(64, 32), &[(b"dimg", 1, &[2])]).unwrap();
    assert_eq!(corners(&raster), ["red", "green", "blue", "white"]);
    for (data, links) in [
        // Too large, without any size, with a tile too few and with itself as a tile.
        (long(1 << 20, 1 << 20), (b"dimg", 1, &[2_u8] as &[u8])),
        (long(0, 32), (b"dimg", 1, &[2])),
        (short(150, 40), (b"dimg", 1, &[2, 2, 2, 2, 2])),
        (long(64, 32), (b"dimg", 1, &[1])),
        (long(64, 32), (b"cdsc", 1, &[2])),
    ] {
        assert!(grid(data, &[links]).is_err(), "{links:?}");
    }
}

#[test]
fn pictures_can_be_see_through() {
    let corners_of = |parts: &[Part], links: &[(&[u8; 4], u8, &[u8])]| {
        corners(&decode(&file(parts, links)).unwrap())
    };
    let halves = alpha(core(HALVES));
    let parts = [picture(&[]), halves.clone()];
    let half = ["nothing", "green", "nothing", "white"];
    assert_eq!(corners_of(&parts, &[(b"auxl", 2, &[1])]), half);
    // This one is only a smaller version of the picture.
    assert_eq!(
        corners_of(&parts, &[(b"thmb", 2, &[1])]),
        ["red", "green", "blue", "white"]
    );
    let other = (
        b"av01",
        core(HALVES),
        vec![boxed(b"auxC", b"\0\0\0\0urn:depth\0")],
    );
    let depth = corners_of(&[picture(&[]), other], &[(b"auxl", 2, &[1])]);
    assert_eq!(depth, ["red", "green", "blue", "white"]);
    // Both are turned together.
    let turned = [picture(&[turn(1)]), halves.clone()];
    let expected = ["green", "white", "nothing", "nothing"];
    assert_eq!(corners_of(&turned, &[(b"auxl", 2, &[1])]), expected);

    // Tiles can have their own, or all of them one together, which can be smaller.
    let grid = (b"grid", vec![0, 0, 0, 1, 0, 128, 0, 32], vec![]);
    let parts = [grid, picture(&[]), picture(&[]), halves];
    let tiles = (b"dimg", 1, &[2, 3][..]);
    let colors = |links: &[(&[u8; 4], u8, &[u8])]| {
        let raster = decode(&file(&parts, links)).unwrap();
        [2, 60, 66, 126].map(|x| name(&raster, x, 2))
    };
    let of_tiles = colors(&[tiles, (b"auxl", 4, &[2, 3])]);
    assert_eq!(of_tiles, ["nothing", "green", "nothing", "green"]);
    let of_all = colors(&[tiles, (b"auxl", 4, &[1])]);
    assert_eq!(of_all, ["nothing", "nothing", "red", "green"]);
    // Nobody should have to follow these forever.
    let endless = [alpha(core(HALVES)), alpha(core(HALVES))];
    corners_of(&endless, &[(b"auxl", 1, &[2]), (b"auxl", 2, &[1])]);
    corners_of(&endless, &[(b"auxl", 1, &[1])]);
}

#[test]
fn colors_can_be_dark_where_a_picture_is_see_through() {
    let gray = |value: u8, alpha: u8| Raster {
        width: 1,
        height: 1,
        pixels: vec![[value, value / 2, 0, alpha]],
    };
    let fade = |value: u8, alpha: u8, is_done: bool| {
        let mut raster = gray(value, 255);
        // Only the second number counts.
        let alpha = Raster {
            width: 1,
            height: 1,
            pixels: vec![[1, alpha, 2, 255]],
        };
        raster.fade(&alpha, is_done);
        raster.pixels[0]
    };
    assert_eq!(fade(100, 128, false), [100, 50, 0, 128]);
    assert_eq!(fade(100, 128, true), [199, 99, 0, 128]);
    // Nothing can be brighter than it was before.
    assert_eq!(fade(100, 50, true), [255, 255, 0, 50]);
    assert_eq!(fade(100, 0, true), [100, 50, 0, 0]);

    let links: [(&[u8; 4], u8, &[u8]); 2] = [(b"auxl", 2, &[1]), (b"prem", 1, &[2])];
    let parts = [picture(&[]), alpha(core(HALVES))];
    let bytes = file(&parts, &links);
    let contents = Contents::read(&bytes).unwrap();
    assert_eq!(contents.alpha(1), Some((2, true)));
    let bytes = file(&parts, &links[..1]);
    let contents = Contents::read(&bytes).unwrap();
    assert_eq!(
        (contents.alpha(1), contents.alpha(2)),
        (Some((2, false)), None)
    );
}

#[test]
fn broken_files_are_harmless() {
    let grid = (b"grid", vec![0, 0, 0, 0, 0, 64, 0, 32], vec![turn(1)]);
    let links: &[(&[u8; 4], u8, &[u8])] = &[(b"dimg", 1, &[2]), (b"auxl", 3, &[1])];
    let whole = file(&[grid, picture(&[flip(1)]), alpha(core(HALVES))], links);
    assert!(decode(&whole).is_ok());
    // Nothing is decoded here, because that would be up to another process.
    let look = |file: &[u8]| {
        let Some(contents) = Contents::read(file) else {
            return false;
        };
        for part in 0..4 {
            let _ = (
                contents.tiles(part),
                contents.alpha(part),
                contents.colors(part),
            );
            let _ = (
                contents.data(part),
                contents.size(part),
                contents.kind(part),
            );
            assert!(contents.properties(part).count() < 256);
        }
        true
    };
    for length in 0..whole.len() {
        assert!(!look(&whole[..length]), "{length}");
    }
    for file in [&whole, CORNERS] {
        let mut file = file.to_vec();
        for index in 0..file.len() {
            for change in [1, 0x80, 0xff] {
                file[index] ^= change;
                look(&file);
                file[index] ^= change;
            }
        }
    }
    assert!(decode(b"").is_err());
}

#[test]
fn sizes_can_be_left_out_or_very_long() {
    let bytes = file(&[picture(&[turn(1)])], &[]);
    let place = |name: &[u8]| {
        let mut names = bytes.windows(4);
        names.position(|other| other == name).unwrap() - 4
    };
    let (about, data) = (place(b"meta"), place(b"idat"));
    let is_fine = |file: &[u8]| {
        let raster = decode(file).unwrap();
        assert_eq!(corners(&raster), ["green", "white", "red", "blue"]);
    };
    is_fine(&bytes);

    // Both boxes go on until the end.
    let mut open = bytes.clone();
    for place in [about, data] {
        open[place..place + 4].fill(0);
    }
    is_fine(&open);

    // The size has eight bytes, which are part of the box as well.
    let mut long = bytes.clone();
    let size = (bytes.len() - about + 8) as u64;
    long[about..about + 4].copy_from_slice(&1_u32.to_be_bytes());
    long.splice(about + 8..about + 8, size.to_be_bytes());
    is_fine(&long);

    // The second piece of the data has all of the rest.
    let length = core(CORNERS).len() as u32;
    let half = length / 2;
    let pieces = numbers([0, half, half, length - half]);
    let mut places = bytes.windows(pieces.len());
    let place = places.position(|other| other == pieces).unwrap();
    let mut open = bytes.clone();
    open[place + 12..place + 16].fill(0);
    is_fine(&open);
}

#[test]
fn the_format_shows_at_the_start() {
    assert!(is_avif(CORNERS) && is_avif(&CORNERS[..40]));
    assert!(is_avif(b"\0\0\0\x14ftypavis\0\0\0\0avif"));
    // Others can read these too.
    let other = b"\0\0\0\x18ftypmif1\0\0\0\0mif1avif";
    assert!(is_avif(other));
    assert_eq!(crate::external::image_type(other), Some("avif"));
    // The box ends before the name, or the name is in the place of the version.
    assert!(!is_avif(b"\0\0\0\x14ftypmif1\0\0\0\0mif1avif"));
    assert!(!is_avif(b"\0\0\0\x14ftypmif1avifmif1"));
    for other in [
        "",
        "\0\0\0",
        "\0\0\0\x18ftypheic\0\0\0\0mif1heic",
        "\0\0\0\x10moovavif",
    ] {
        assert!(!is_avif(other.as_bytes()), "{other:?}");
    }
}

#[test]
fn another_process_decodes_them() {
    let runtime = Runtime::new().unwrap();
    // There are more than can be decoded at the same time.
    let pictures = (0..10).map(|_| to_png(CORNERS, false));
    let pictures = runtime.block_on(futures_util::future::join_all(pictures));
    assert_eq!(pictures.len(), 10);
    for png in pictures {
        let picture = image::load_from_memory(&png.unwrap()).unwrap();
        assert_eq!(picture.color(), image::ColorType::Rgb8);
        let picture = picture.to_rgba8();
        assert_eq!(picture.dimensions(), (64, 32));
        let raster = Raster {
            width: 64,
            height: 32,
            pixels: picture.pixels().map(|pixel| pixel.0).collect(),
        };
        assert_eq!(corners(&raster), ["red", "green", "blue", "white"]);
    }
    let links: &[(&[u8; 4], u8, &[u8])] = &[(b"auxl", 2, &[1])];
    let clear = file(&[picture(&[]), alpha(core(HALVES))], links);
    let png = runtime.block_on(to_png(&clear, false)).unwrap();
    let picture = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!([0, 63].map(|x| picture.get_pixel(x, 0).0[3]), [0, 255]);

    // The end is missing, there is nothing behind the start, or it is something else.
    let mut broken = CORNERS.to_vec();
    broken.truncate(CORNERS.len() - 60);
    for file in [&broken[..], &CORNERS[..32], b"\x89PNG", b""] {
        assert_eq!(runtime.block_on(to_png(file, false)), None);
    }
    // No matter how large something is that is not a picture.
    let large = [&CORNERS[..32], &vec![0; 10 << 20]].concat();
    assert_eq!(runtime.block_on(to_png(&large, false)), None);
}

#[test]
fn nobody_waits_forever() {
    // So many tiles take far longer than anybody would wait.
    let tiles = vec![0, 0, 254, 255, 32, 0, 32, 0];
    let same = vec![2; 255 * 256];
    let slow = file(
        &[(b"grid", tiles, vec![]), picture(&[])],
        &[(b"dimg", 1, &same)],
    );
    let start = Instant::now();
    assert_eq!(Runtime::new().unwrap().block_on(to_png(&slow, false)), None);
    let time = start.elapsed();
    assert!(time >= PATIENCE && time < PATIENCE * 2, "{time:?}");
}
