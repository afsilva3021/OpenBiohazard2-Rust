//! 320×240 screen composition, migrated from Go `resource/image16bit.go`
//! (`Image16Bit`, `WriteSubImage*`, `FillPixels`, `convert16BitColor`) and
//! `render/screenimagemanager.go`, plus the TIM/ADT loaders of
//! `resource/loader.go` and `fileio.LoadTIMImages`.
//!
//! The pictures come from the user's own game files at run time; nothing is
//! embedded.

use std::fs;
use std::path::Path;

use crate::fileio::adt::{load_adt_file, AdtImage};
use crate::fileio::tim::{a1b5g5r5_to_rgba, parse_tim, TimImage};

/// Go `geometry.BACKGROUND_IMAGE_WIDTH/HEIGHT`.
pub const SCREEN_WIDTH: usize = 320;
pub const SCREEN_HEIGHT: usize = 240;

/// An RGBA picture (Go `Image16Bit` after `ConvertPixelsToImage16Bit`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiImage {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl UiImage {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width * height * 4],
        }
    }

    /// Go `convert16BitColor` over every A1B5G5R5 word.
    pub fn from_words(width: usize, height: usize, words: &[u16]) -> Self {
        let mut rgba = Vec::with_capacity(width * height * 4);
        for &word in words.iter().take(width * height) {
            rgba.extend_from_slice(&a1b5g5r5_to_rgba(word));
        }
        rgba.resize(width * height * 4, 0);
        Self {
            width,
            height,
            rgba,
        }
    }

    pub fn from_tim(tim: &TimImage) -> Self {
        Self::from_words(tim.width(), tim.height(), tim.pixels())
    }

    pub fn from_adt(adt: &AdtImage) -> Self {
        Self::from_words(adt.width() as usize, adt.height() as usize, adt.pixels())
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Go `RGBAAt`: outside the picture reads as transparent black.
    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return [0; 4];
        }
        let index = (y as usize * self.width + x as usize) * 4;
        [
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ]
    }

    /// Go `SetRGBA`: writes outside the picture are dropped.
    fn set(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return;
        }
        let index = (y as usize * self.width + x as usize) * 4;
        self.rgba[index..index + 4].copy_from_slice(&color);
    }

    /// Go `Clear`: transparent black.
    pub fn clear(&mut self) {
        self.rgba.fill(0);
    }

    /// Go `WriteSubImage`: copies `source[rect]` to `(x, y)`, skipping
    /// transparent pixels. `rect` is `[x0, y0, x1, y1]`.
    pub fn write(&mut self, x: i32, y: i32, source: &UiImage, rect: [i32; 4]) {
        self.write_tinted(x, y, source, rect, [1.0; 3]);
    }

    /// Go `WriteSubImageUniformBrightness`.
    pub fn write_brightness(
        &mut self,
        x: i32,
        y: i32,
        source: &UiImage,
        rect: [i32; 4],
        factor: f64,
    ) {
        self.write_tinted(x, y, source, rect, [factor; 3]);
    }

    /// Go `WriteSubImageVariableBrightness`: each channel is multiplied by
    /// its factor and floored.
    pub fn write_tinted(
        &mut self,
        x: i32,
        y: i32,
        source: &UiImage,
        rect: [i32; 4],
        factors: [f64; 3],
    ) {
        let [x0, y0, x1, y1] = rect;
        for offset_y in 0..(y1 - y0).max(0) {
            for offset_x in 0..(x1 - x0).max(0) {
                let color = source.at(x0 + offset_x, y0 + offset_y);
                if color[3] == 0 {
                    continue;
                }
                let scale = |channel: u8, factor: f64| (f64::from(channel) * factor).floor() as u8;
                let tinted = [
                    scale(color[0], factors[0]),
                    scale(color[1], factors[1]),
                    scale(color[2], factors[2]),
                    color[3],
                ];
                self.set(x + offset_x, y + offset_y, tinted);
            }
        }
    }

    /// Go `FillPixels`: a `width`×`height` block of `color` at `(x, y)`.
    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: [u8; 4]) {
        for offset_y in 0..height.max(0) {
            for offset_x in 0..width.max(0) {
                self.set(x + offset_x, y + offset_y, color);
            }
        }
    }
}

/// Go `fileio.LoadTIMImages`: TIMs stored back to back until the file ends.
pub fn load_tim_images(path: &Path) -> Result<Vec<UiImage>, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    parse_tim_images(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

pub(crate) fn parse_tim_images(bytes: &[u8]) -> Result<Vec<UiImage>, String> {
    let mut images = Vec::new();
    let mut offset = 0;
    while offset < bytes.len() {
        let tim = parse_tim(&bytes[offset..])
            .map_err(|error| format!("TIM at byte {offset}: {error}"))?;
        if tim.byte_len() == 0 {
            return Err(format!("TIM at byte {offset} has no length"));
        }
        offset += tim.byte_len();
        images.push(UiImage::from_tim(&tim));
    }
    Ok(images)
}

pub fn load_adt_image(path: &Path) -> Result<UiImage, String> {
    Ok(UiImage::from_adt(&load_adt_file(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: usize, height: usize, color: [u8; 4]) -> UiImage {
        let mut image = UiImage::new(width, height);
        image.fill(0, 0, width as i32, height as i32, color);
        image
    }

    #[test]
    fn write_skips_transparent_pixels_and_clips() {
        let mut screen = solid(4, 4, [9, 9, 9, 255]);
        let mut source = solid(2, 2, [200, 100, 50, 255]);
        source.set(1, 1, [0, 0, 0, 0]);
        screen.write(3, 3, &source, [0, 0, 2, 2]);
        assert_eq!(screen.at(3, 3), [200, 100, 50, 255]);
        screen.write(0, 0, &source, [0, 0, 2, 2]);
        assert_eq!(screen.at(1, 1), [9, 9, 9, 255]);
        // Source reads past its edge are transparent.
        screen.write(0, 0, &source, [1, 1, 3, 3]);
        assert_eq!(screen.at(0, 0), [200, 100, 50, 255]);
        assert_eq!(screen.at(1, 1), [9, 9, 9, 255]);
    }

    #[test]
    fn brightness_floors_each_channel_and_keeps_alpha() {
        let mut screen = UiImage::new(1, 1);
        let source = solid(1, 1, [200, 101, 3, 255]);
        screen.write_brightness(0, 0, &source, [0, 0, 1, 1], 0.3);
        assert_eq!(screen.at(0, 0), [60, 30, 0, 255]);
        screen.write_tinted(0, 0, &source, [0, 0, 1, 1], [1.0, 0.5, 0.5]);
        assert_eq!(screen.at(0, 0), [200, 50, 1, 255]);
    }

    #[test]
    fn converts_words_like_go() {
        let image = UiImage::from_words(2, 1, &[0, 0x7c1f]);
        assert_eq!(image.at(0, 0), [0, 0, 0, 0]);
        assert_eq!(image.at(1, 0), [248, 0, 248, 255]);
    }

    #[test]
    fn reads_back_to_back_tims() {
        // 16-bit direct-colour TIMs are not supported by the parser; use two
        // tiny 8-bit TIMs (1 palette of 256 colours, 2×1 pixels).
        let mut tim = Vec::new();
        tim.extend_from_slice(&16u32.to_le_bytes());
        tim.extend_from_slice(&9u32.to_le_bytes());
        tim.extend_from_slice(&(12u32 + 512).to_le_bytes());
        tim.extend_from_slice(&[0, 0, 0, 0]);
        tim.extend_from_slice(&256u16.to_le_bytes());
        tim.extend_from_slice(&1u16.to_le_bytes());
        let mut palette = vec![0u8; 512];
        palette[2] = 0x1f;
        tim.extend_from_slice(&palette);
        tim.extend_from_slice(&(12u32 + 2).to_le_bytes());
        tim.extend_from_slice(&[0, 0, 0, 0]);
        tim.extend_from_slice(&1u16.to_le_bytes());
        tim.extend_from_slice(&1u16.to_le_bytes());
        tim.extend_from_slice(&[1, 0]);
        let mut file = tim.clone();
        file.extend_from_slice(&tim);
        let images = parse_tim_images(&file).expect("two TIMs");
        assert_eq!(images.len(), 2);
        assert_eq!((images[1].width(), images[1].height()), (2, 1));
        assert_eq!(images[1].at(0, 0), [248, 0, 0, 255]);
    }
}
