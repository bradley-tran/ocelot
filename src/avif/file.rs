//! Finds what a picture consists of in an AVIF file. Such a file is made of boxes, like a video. They
//! say where the parts of the picture are, and what to do with them.

use std::collections::HashMap;

/// What is in a file. Parts have numbers, by which they know each other.
#[derive(Default)]
pub struct Contents<'a> {
    file: &'a [u8],
    /// Where the data of very small parts can be.
    inner: &'a [u8],
    /// The part that is the picture.
    pub main: u32,
    parts: HashMap<u32, Part>,
    properties: Vec<Property>,
    links: Vec<Link>,
}

#[derive(Default)]
struct Part {
    kind: [u8; 4],
    is_inner: bool,
    /// The start and the length of each piece of its data.
    pieces: Vec<(usize, usize)>,
    /// Indices of its properties, in the order in which they apply.
    properties: Vec<usize>,
}

/// Says that a part has something to do with others.
struct Link {
    kind: [u8; 4],
    from: u32,
    to: Vec<u32>,
}

/// What a file says about some of its parts.
#[derive(Clone, Copy)]
pub enum Property {
    /// How many pixels it says that it has.
    Size(usize),
    Colors(Colors),
    Crop(Crop),
    /// Turns the picture to the left by this many right angles.
    Turn(u8),
    /// Swaps left and right, or otherwise the top and the bottom.
    Flip {
        is_sideways: bool,
    },
    /// The part does not have colors, but says where another one is see-through.
    Alpha,
    Other,
}

/// How to get from the numbers in a part to colors.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colors {
    /// How the brightness depends on red, green and blue, as a number from a list that all video
    /// formats share.
    pub matrix: u16,
    /// Whether black is zero and white the largest number. Television needs some room around them.
    pub is_full: bool,
}

/// The part of a picture that is to be seen. Its middle is this far from the middle of the picture.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Crop {
    pub width: f64,
    pub height: f64,
    pub right: f64,
    pub down: f64,
}

/// A picture that is made of others that lie next to each other.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tiles {
    pub cols: usize,
    pub rows: usize,
    /// How large it is, which can be less than the size of all tiles.
    pub width: usize,
    pub height: usize,
}

/// Whether a file is an AVIF picture, going by how it starts.
pub fn is_avif(start: &[u8]) -> bool {
    let Some((size, rest)) = start.split_first_chunk() else {
        return false;
    };
    let end = u32::from_be_bytes(*size) as usize;
    let rest = &rest[..rest.len().min(end.saturating_sub(4))];
    let names = rest.strip_prefix(b"ftyp").unwrap_or_default();
    // After the main name there is a version, and then all other names that fit as well.
    let mut names = names.as_chunks().0.iter().enumerate();
    names.any(|(index, name)| index != 1 && matches!(name, b"avif" | b"avis"))
}

impl<'a> Contents<'a> {
    /// Gives nothing if the file is broken.
    pub fn read(file: &'a [u8]) -> Option<Self> {
        let mut contents = Self {
            file,
            ..Self::default()
        };
        let mut boxes = Bytes(file);
        let mut about = loop {
            let (kind, content) = boxes.next_box()?;
            if kind == *b"meta" {
                break content;
            }
        };
        about.version()?;
        while let Some((kind, mut content)) = about.next_box() {
            match &kind {
                b"pitm" => {
                    let (version, _) = content.version()?;
                    contents.main = content.id(version > 0)?;
                }
                b"idat" => contents.inner = content.0,
                b"iinf" => contents.read_kinds(content)?,
                b"iloc" => contents.read_places(content)?,
                b"iprp" => contents.read_properties(content)?,
                b"iref" => contents.read_links(content)?,
                _ => {}
            }
        }
        Some(contents)
    }

    fn part(&mut self, id: u32) -> &mut Part {
        self.parts.entry(id).or_default()
    }

    fn read_kinds(&mut self, mut list: Bytes) -> Option<()> {
        let (version, _) = list.version()?;
        list.id(version > 0)?;
        while let Some((kind, mut entry)) = list.next_box() {
            if kind != *b"infe" {
                continue;
            }
            // Older versions are for other files than pictures.
            let (version, _) = entry.version()?;
            if version < 2 {
                continue;
            }
            let id = entry.id(version > 2)?;
            entry.take(2)?;
            self.part(id).kind = entry.name()?;
        }
        Some(())
    }

    fn read_places(&mut self, mut list: Bytes) -> Option<()> {
        let (version, _) = list.version()?;
        let sizes = list.number(2)?;
        let size = |shift: u32| (sizes >> shift) & 15;
        let index = if version > 0 { size(0) } else { 0 };
        for _ in 0..list.id(version > 1)? {
            let id = list.id(version > 1)?;
            let method = if version > 0 { list.number(2)? & 15 } else { 0 };
            // Which file it is in. There are no others here.
            list.take(2)?;
            let base = list.number(size(4))?;
            let mut pieces = Vec::new();
            for _ in 0..list.number(2)? {
                list.take(index)?;
                let start = base.checked_add(list.number(size(12))?)?;
                pieces.push((start, list.number(size(8))?));
            }
            // Pictures never use the third way, which is to be a piece of another part.
            let part = self.part(id);
            (part.is_inner, part.pieces) = (method == 1, pieces);
        }
        Some(())
    }

    fn read_properties(&mut self, mut boxes: Bytes) -> Option<()> {
        while let Some((kind, mut content)) = boxes.next_box() {
            match &kind {
                b"ipco" => {
                    while let Some((kind, content)) = content.next_box() {
                        let property = Property::read(kind, content);
                        self.properties.push(property.unwrap_or(Property::Other));
                    }
                }
                b"ipma" => {
                    let (version, flags) = content.version()?;
                    let is_wide = flags & 1 == 1;
                    for _ in 0..content.number(4)? {
                        let id = content.id(version > 0)?;
                        for _ in 0..content.number(1)? {
                            // The first bit says whether one has to know what it means.
                            let index = if is_wide {
                                content.number(2)? & 0x7fff
                            } else {
                                content.number(1)? & 0x7f
                            };
                            if let Some(index) = index.checked_sub(1) {
                                self.part(id).properties.push(index);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Some(())
    }

    fn read_links(&mut self, mut list: Bytes) -> Option<()> {
        let is_long = list.version()?.0 > 0;
        while let Some((kind, mut link)) = list.next_box() {
            let from = link.id(is_long)?;
            let count = link.number(2)?;
            let to = (0..count)
                .map(|_| link.id(is_long))
                .collect::<Option<_>>()?;
            self.links.push(Link { kind, from, to });
        }
        Some(())
    }

    /// What a part is, such as `av01` for a picture and `grid` for one that is made of others.
    pub fn kind(&self, part: u32) -> [u8; 4] {
        self.parts
            .get(&part)
            .map(|part| part.kind)
            .unwrap_or_default()
    }

    pub fn data(&self, part: u32) -> Option<Vec<u8>> {
        let part = self.parts.get(&part)?;
        let source = if part.is_inner { self.inner } else { self.file };
        let mut data = Vec::new();
        for (start, length) in &part.pieces {
            let rest = source.get(*start..)?;
            // Without a length, it is all of the rest.
            let end = if *length == 0 { rest.len() } else { *length };
            data.extend_from_slice(rest.get(..end)?);
        }
        Some(data)
    }

    pub fn properties(&self, part: u32) -> impl Iterator<Item = Property> {
        let properties = self.parts.get(&part).into_iter();
        let properties = properties.flat_map(|part| &part.properties);
        properties.filter_map(|index| self.properties.get(*index).copied())
    }

    /// How many pixels a part says that it has.
    pub fn size(&self, part: u32) -> Option<usize> {
        self.properties(part).find_map(|property| match property {
            Property::Size(size) => Some(size),
            _ => None,
        })
    }

    pub fn colors(&self, part: u32) -> Option<Colors> {
        self.properties(part).find_map(|property| match property {
            Property::Colors(colors) => Some(colors),
            _ => None,
        })
    }

    /// The part that says where another one is see-through. Also whether the colors of the other one
    /// are already darker there.
    pub fn alpha(&self, part: u32) -> Option<(u32, bool)> {
        let is_alpha = |id: u32| {
            let mut properties = self.properties(id);
            properties.any(|property| matches!(property, Property::Alpha))
        };
        let mut links = self.links.iter();
        let alpha = links
            .find(|link| link.kind == *b"auxl" && link.to.contains(&part) && is_alpha(link.from))?;
        let is_multiplied = self.links.iter().any(|link| {
            link.kind == *b"prem" && link.from == part && link.to.contains(&alpha.from)
        });
        Some((alpha.from, is_multiplied))
    }

    /// How a part is made of others, and which ones, row by row.
    pub fn tiles(&self, part: u32) -> Option<(Tiles, &[u32])> {
        let data = self.data(part)?;
        let mut data = Bytes(&data);
        let has_long_numbers = data.number(2)? & 1 == 1;
        let (rows, cols) = (data.number(1)? + 1, data.number(1)? + 1);
        let mut length = || data.number(if has_long_numbers { 4 } else { 2 });
        let tiles = Tiles {
            cols,
            rows,
            width: length()?,
            height: length()?,
        };
        let mut links = self.links.iter();
        let parts = links.find(|link| link.kind == *b"dimg" && link.from == part)?;
        Some((tiles, parts.to.get(..rows * cols)?))
    }
}

impl Property {
    fn read(kind: [u8; 4], mut content: Bytes) -> Option<Self> {
        Some(match &kind {
            b"ispe" => {
                content.version()?;
                Self::Size(content.number(4)?.saturating_mul(content.number(4)?))
            }
            b"colr" if content.name()? == *b"nclx" => {
                // These two only matter for colors that no terminal can show.
                content.take(4)?;
                Self::Colors(Colors {
                    matrix: content.number(2)? as u16,
                    is_full: content.number(1)? >> 7 == 1,
                })
            }
            b"clap" => {
                let mut signed = || Some(f64::from(content.number(4)? as u32 as i32));
                let mut fraction = || Some(signed()? / signed()?);
                Self::Crop(Crop {
                    width: fraction()?,
                    height: fraction()?,
                    right: fraction()?,
                    down: fraction()?,
                })
            }
            b"irot" => Self::Turn(content.number(1)? as u8 & 3),
            b"imir" => Self::Flip {
                is_sideways: content.number(1)? & 1 == 1,
            },
            b"auxC" => {
                const NAMES: [&[u8]; 2] = [
                    b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0",
                    b"urn:mpeg:hevc:2015:auxid:1\0",
                ];
                content.version()?;
                if NAMES.iter().any(|name| content.0.starts_with(name)) {
                    Self::Alpha
                } else {
                    Self::Other
                }
            }
            _ => Self::Other,
        })
    }
}

/// Bytes that have not been read yet.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (start, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(start)
    }

    fn number(&mut self, size: usize) -> Option<usize> {
        let bytes = self.take(size)?.iter();
        Some(bytes.fold(0, |number, byte| number << 8 | usize::from(*byte)))
    }

    /// Goes to the end of the next box, and gives its name and content.
    fn next_box(&mut self) -> Option<([u8; 4], Self)> {
        const HEAD: usize = 8;
        let size = self.number(4)?;
        let kind = self.name()?;
        let length = match size {
            // The last one can have all of the rest.
            0 => self.0.len(),
            1 => self.number(8)?.checked_sub(2 * HEAD)?,
            size => size.checked_sub(HEAD)?,
        };
        Some((kind, Self(self.take(length)?)))
    }

    /// The version of a box, and 24 bits for something else that it can say.
    fn version(&mut self) -> Option<(usize, usize)> {
        Some((self.number(1)?, self.number(3)?))
    }

    fn name(&mut self) -> Option<[u8; 4]> {
        self.take(4)?.try_into().ok()
    }

    /// The number of a part, or how many there are.
    fn id(&mut self, is_long: bool) -> Option<u32> {
        let id = self.number(if is_long { 4 } else { 2 })?;
        u32::try_from(id).ok()
    }
}
