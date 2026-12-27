//! Turns what the decoder gives into colors, and puts the parts of a picture together.

use super::MOST_PIXELS;
use super::file::{Colors, Crop, Property};
use super::frame::Frame;

/// A picture with red, green, blue and alpha for each pixel.
pub struct Raster {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

/// How to mix the color of a pixel from its three numbers.
enum Mix {
    /// They are green, blue and red.
    None,
    /// The second and third number are differences that are easy to undo.
    Differences,
    /// The same without any loss. Each number needs this many bits more than a color.
    Exact(u32),
    /// How much red and blue add to the brightness. The rest is green.
    Shares(f32, f32),
}

impl Mix {
    /// The numbers for these are in a list that all video formats share.
    fn new(matrix: u16) -> Self {
        match matrix {
            0 => Self::None,
            8 => Self::Differences,
            16 => Self::Exact(2),
            17 => Self::Exact(1),
            1 => Self::Shares(0.2126, 0.0722),
            4 => Self::Shares(0.30, 0.11),
            7 => Self::Shares(0.212, 0.087),
            9 | 10 => Self::Shares(0.2627, 0.0593),
            // Everything else is rare, or means that nobody has said it.
            _ => Self::Shares(0.299, 0.114),
        }
    }
}

impl Raster {
    /// A picture that cannot be seen yet.
    pub fn new(width: usize, height: usize) -> Result<Self, String> {
        let count = width.saturating_mul(height);
        if count == 0 {
            return Err("it has no size".into());
        }
        if count > MOST_PIXELS {
            return Err("it is too large".into());
        }
        Ok(Self {
            width,
            height,
            pixels: vec![[0; 4]; count],
        })
    }

    /// Mixes the colors of a decoded picture. What the file says about them counts more than what
    /// the picture itself says.
    pub fn mix(frame: &Frame, colors: Option<Colors>) -> Result<Self, String> {
        let mut raster = Self::new(frame.width, frame.height)?;
        let Colors { matrix, is_full } = colors.unwrap_or(frame.colors);
        let mix = Mix::new(matrix);
        let one = (1_u32 << (frame.bits - 8)) as f32;
        let most = ((1_u32 << frame.bits) - 1) as f32;
        let (black, white, tint) = if is_full {
            (0.0, most, most)
        } else {
            (16.0 * one, 235.0 * one, 224.0 * one)
        };
        let middle = 128.0 * one;
        let scale = 255.0 / (white - black);
        let tint_scale = 255.0 / tint;
        let bright = |number: u16| (f32::from(number) - black) * scale;
        let tinted = |number: u16| (f32::from(number) - middle) * tint_scale;
        // This also rounds, and stops at both ends.
        let byte = |value: f32| (value + 0.5) as u8;

        let rows = raster.pixels.chunks_exact_mut(frame.width);
        let rows = rows.zip(frame.brightness.chunks_exact(frame.width));
        for (y, (row, brightness)) in rows.enumerate() {
            let Some(tints) = &frame.tints else {
                for (pixel, number) in row.iter_mut().zip(brightness) {
                    let gray = byte(bright(*number));
                    *pixel = [gray, gray, gray, 255];
                }
                continue;
            };
            let (across, down) = tints.shared;
            let start = (y >> down) * tints.width;
            let blue = &tints.blue[start..start + tints.width];
            let red = &tints.red[start..start + tints.width];
            for (x, (pixel, number)) in row.iter_mut().zip(brightness).enumerate() {
                let (first, second) = (blue[x >> across], red[x >> across]);
                let level = bright(*number);
                let (r, g, b) = match mix {
                    Mix::None => (bright(second), level, bright(first)),
                    Mix::Differences => {
                        let (green, orange) = (tinted(first), tinted(second));
                        (
                            level - green + orange,
                            level + green,
                            level - green - orange,
                        )
                    }
                    Mix::Exact(more) => {
                        let [level, green, orange] = [*number, first, second].map(i32::from);
                        let middle = 1 << (frame.bits - 1);
                        let (green, orange) = (green - middle, orange - middle);
                        let rest = level - (green >> 1);
                        let b = rest - (orange >> 1);
                        let extra = frame.bits.saturating_sub(8 + more);
                        let part = |value: i32| (value >> extra) as f32;
                        (part(b + orange), part(rest + green), part(b))
                    }
                    Mix::Shares(red, blue) => {
                        let r = level + 2.0 * (1.0 - red) * tinted(second);
                        let b = level + 2.0 * (1.0 - blue) * tinted(first);
                        let g = (level - red * r - blue * b) / (1.0 - red - blue);
                        (r, g, b)
                    }
                };
                *pixel = [byte(r), byte(g), byte(b), 255];
            }
        }
        Ok(raster)
    }

    /// Puts another picture into this one. What does not fit is left out.
    pub fn put(&mut self, other: &Self, left: usize, top: usize) {
        let width = other.width.min(self.width.saturating_sub(left));
        if width == 0 {
            return;
        }
        let rows = self.pixels.chunks_exact_mut(self.width).skip(top);
        for (to, from) in rows.zip(other.pixels.chunks_exact(other.width)) {
            to[left..left + width].copy_from_slice(&from[..width]);
        }
    }

    /// Makes the picture see-through where another one is dark. If that `is_done` already for its
    /// colors, they get back what they had before.
    pub fn fade(&mut self, alpha: &Self, is_done: bool) {
        for (y, row) in self.pixels.chunks_exact_mut(self.width).enumerate() {
            let start = y * alpha.height / self.height * alpha.width;
            let from = &alpha.pixels[start..start + alpha.width];
            for (x, pixel) in row.iter_mut().enumerate() {
                // Without any colors, only the second number would be right in all cases.
                let [_, alpha, ..] = from[x * alpha.width / self.width];
                let [colors @ .., opacity] = pixel;
                *opacity = alpha;
                if is_done && alpha > 0 {
                    for color in colors {
                        let before = u32::from(*color) * 255 / u32::from(alpha);
                        *color = before.min(255) as u8;
                    }
                }
            }
        }
    }

    /// Does what the file wants to have done before the picture is shown.
    pub fn change(self, property: Property) -> Result<Self, String> {
        let (width, height) = (self.width, self.height);
        match property {
            Property::Crop(crop) => self.crop(crop),
            Property::Turn(1) => self.rearrange(height, width, |x, y| (width - 1 - y, x)),
            Property::Turn(2) => {
                self.rearrange(width, height, |x, y| (width - 1 - x, height - 1 - y))
            }
            Property::Turn(3) => self.rearrange(height, width, |x, y| (y, height - 1 - x)),
            Property::Flip { is_sideways: true } => {
                self.rearrange(width, height, |x, y| (width - 1 - x, y))
            }
            Property::Flip { is_sideways: false } => {
                self.rearrange(width, height, |x, y| (x, height - 1 - y))
            }
            _ => Ok(self),
        }
    }

    fn crop(self, crop: Crop) -> Result<Self, String> {
        // Where the visible part starts, and how long it is. Something that makes no sense changes
        // nothing.
        let part = |length: f64, offset: f64, whole: usize| {
            let start = ((whole as f64 - length) / 2.0 + offset).round();
            let is_inside = length >= 1.0 && start >= 0.0 && start + length <= whole as f64;
            is_inside.then_some((start as usize, length as usize))
        };
        let across = part(crop.width, crop.right, self.width);
        let down = part(crop.height, crop.down, self.height);
        match across.zip(down) {
            Some(((left, width), (top, height))) => {
                self.rearrange(width, height, |x, y| (left + x, top + y))
            }
            None => Ok(self),
        }
    }

    /// A picture that takes each of its pixels from some place in this one.
    fn rearrange(
        self,
        width: usize,
        height: usize,
        from: impl Fn(usize, usize) -> (usize, usize),
    ) -> Result<Self, String> {
        let mut raster = Self::new(width, height)?;
        for (y, row) in raster.pixels.chunks_exact_mut(width).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                let (from_x, from_y) = from(x, y);
                *pixel = self.pixels[from_y * self.width + from_x];
            }
        }
        Ok(raster)
    }
}
