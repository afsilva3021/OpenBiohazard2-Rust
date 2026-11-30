//! Effect sprites (fire, smoke, sparks), migrated from Go `fileio/esp.go`
//! (`LoadESPStream`) and `fileio/rdt_esp.go` (`LoadRDT_ESP`).
//!
//! An ESP block starts with 8 sprite ids (0xFF = unused slot). For every used
//! slot `i`, a u32 block offset is stored at `eof - i × 4`, counting back from
//! the end of the section. Each block holds an 8-byte header, `NumFrames`
//! 8-byte frames, `NumSprites` 4-byte sprite-sheet positions and 8 u16
//! movement offsets. In an RDT, offset index 18 starts the section, index 19
//! points at its last offset word, and index 20 starts one TIM per used slot,
//! stored back to back.

use super::rdt::RdtFile;
use super::tim::{parse_tim, TimImage};

/// Go `RDTOffsets.OffsetSpriteAnimations`, `…AnimationsOffset`, `…SpriteImage`.
const OFFSET_SPRITE_ANIMATIONS: usize = 18;
const OFFSET_SPRITE_ANIMATIONS_END: usize = 19;
const OFFSET_SPRITE_IMAGE: usize = 20;

const SLOT_COUNT: usize = 8;
const UNUSED_SLOT: u8 = 0xff;
const BLOCK_HEADER_SIZE: usize = 8;
const FRAME_SIZE: usize = 8;
const SPRITE_SIZE: usize = 4;
const MOVEMENT_TABLE_SIZE: usize = 16;

/// Go `AnimFrame`: which sprite-sheet cell to show and its square size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EspFrame {
    pub sprite_id: u8,
    pub count: u8,
    pub time: u8,
    /// Width and height of the frame in TIM pixels.
    pub square_side: u8,
    pub x: i16,
    pub y: i16,
}

/// Go `AnimSprite`: top-left corner of a cell in the TIM sprite sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EspCell {
    pub image_x: u8,
    pub image_y: u8,
    pub offset_x: i8,
    pub offset_y: i8,
}

/// Go `SpriteData`.
#[derive(Debug, Clone)]
pub struct EspAnimation {
    /// Header id of the slot; `SCE_ESPR_ON` refers to it.
    pub id: u8,
    pub frames: Vec<EspFrame>,
    pub cells: Vec<EspCell>,
    pub image: Option<TimImage>,
}

/// Pixel rectangle of one drawable frame in the sprite sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRect {
    pub x: usize,
    pub y: usize,
    pub side: usize,
}

impl EspAnimation {
    /// Frames Go builds a texture for (`BuildSpriteTexture`): side > 0 and a
    /// sprite id inside the cell list. Rust also drops frames that would
    /// read outside the TIM (Go would panic); `image` must be loaded.
    pub fn drawable_frames(&self) -> Vec<FrameRect> {
        let Some(image) = self.image.as_ref() else {
            return Vec::new();
        };
        self.frames
            .iter()
            .filter_map(|frame| {
                let side = usize::from(frame.square_side);
                let cell = self.cells.get(usize::from(frame.sprite_id))?;
                let rect = FrameRect {
                    x: usize::from(cell.image_x),
                    y: usize::from(cell.image_y),
                    side,
                };
                (side > 0 && rect.x + side <= image.width() && rect.y + side <= image.height())
                    .then_some(rect)
            })
            .collect()
    }
}

/// Room sprites: an empty list when the RDT has no ESP section.
pub fn parse_room_esp(rdt: &RdtFile) -> Result<Vec<EspAnimation>, String> {
    let offset = |index: usize| rdt.offsets.get(index).map(|&value| value as usize);
    let (Some(begin), Some(end)) = (
        offset(OFFSET_SPRITE_ANIMATIONS),
        offset(OFFSET_SPRITE_ANIMATIONS_END),
    ) else {
        return Ok(Vec::new());
    };
    if begin == 0 || end == 0 {
        return Ok(Vec::new());
    }
    if end < begin {
        return Err(format!("ESP end offset {end} is before its start {begin}"));
    }
    let section = rdt
        .bytes
        .get(begin..end + 4)
        .ok_or_else(|| format!("ESP section {begin}..{} is beyond the RDT end", end + 4))?;
    let mut animations = parse_esp(section, end - begin)?;

    // Go `LoadRDT_ESP`: one TIM per used slot, back to back from offset 20.
    let mut tim_offset = offset(OFFSET_SPRITE_IMAGE).unwrap_or(0);
    if tim_offset == 0 {
        return Ok(animations);
    }
    for animation in &mut animations {
        let bytes = rdt
            .bytes
            .get(tim_offset..)
            .ok_or_else(|| format!("ESP TIM offset {tim_offset} is beyond the RDT end"))?;
        let image = parse_tim(bytes)
            .map_err(|error| format!("ESP sprite {} TIM at {tim_offset}: {error}", animation.id))?;
        tim_offset += image.byte_len();
        animation.image = Some(image);
    }
    Ok(animations)
}

/// Go `LoadESPStream`; `eof_offset` is the position of slot 0's block offset.
pub fn parse_esp(section: &[u8], eof_offset: usize) -> Result<Vec<EspAnimation>, String> {
    let ids = section
        .get(..SLOT_COUNT)
        .ok_or_else(|| "ESP is shorter than its 8-byte header".to_owned())?;
    let mut animations = Vec::new();
    for (slot, &id) in ids.iter().enumerate() {
        if id == UNUSED_SLOT {
            continue;
        }
        let at = eof_offset
            .checked_sub(slot * 4)
            .ok_or_else(|| format!("ESP slot {slot} offset is before the section"))?;
        let block = read_u32(section, at, "ESP block offset")? as usize;
        animations.push(parse_block(section, block, id)?);
    }
    Ok(animations)
}

fn parse_block(section: &[u8], start: usize, id: u8) -> Result<EspAnimation, String> {
    let label = format!("ESP sprite {id} block at {start}");
    let frame_count = usize::from(read_u16(section, start, &label)?);
    let cell_count = usize::from(read_u16(section, start + 2, &label)?);

    let frames_start = start + BLOCK_HEADER_SIZE;
    let mut frames = Vec::with_capacity(frame_count);
    for index in 0..frame_count {
        let at = frames_start + index * FRAME_SIZE;
        let bytes = slice(section, at, FRAME_SIZE, &label)?;
        frames.push(EspFrame {
            sprite_id: bytes[0],
            count: bytes[1],
            time: bytes[2],
            square_side: bytes[3],
            x: i16::from_le_bytes([bytes[4], bytes[5]]),
            y: i16::from_le_bytes([bytes[6], bytes[7]]),
        });
    }

    let cells_start = frames_start + frame_count * FRAME_SIZE;
    let mut cells = Vec::with_capacity(cell_count);
    for index in 0..cell_count {
        let bytes = slice(
            section,
            cells_start + index * SPRITE_SIZE,
            SPRITE_SIZE,
            &label,
        )?;
        cells.push(EspCell {
            image_x: bytes[0],
            image_y: bytes[1],
            offset_x: bytes[2] as i8,
            offset_y: bytes[3] as i8,
        });
    }

    // Go reads the 8 movement offsets after the cells but never uses the
    // movement records; Rust only checks that the table is present.
    slice(
        section,
        cells_start + cell_count * SPRITE_SIZE,
        MOVEMENT_TABLE_SIZE,
        &label,
    )?;

    Ok(EspAnimation {
        id,
        frames,
        cells,
        image: None,
    })
}

fn slice<'a>(bytes: &'a [u8], at: usize, length: usize, label: &str) -> Result<&'a [u8], String> {
    bytes
        .get(at..at + length)
        .ok_or_else(|| format!("{label}: needs {length} bytes at {at}"))
}

fn read_u16(bytes: &[u8], at: usize, label: &str) -> Result<u16, String> {
    slice(bytes, at, 2, label).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32(bytes: &[u8], at: usize, label: &str) -> Result<u32, String> {
    slice(bytes, at, 4, label).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One block: 2 frames, 2 cells, one movement offset.
    fn block() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&2_u16.to_le_bytes());
        bytes.extend_from_slice(&[16, 16, 0, 0]);
        bytes.extend_from_slice(&[0, 1, 2, 16, 5, 0, 0xfa, 0xff]);
        bytes.extend_from_slice(&[1, 1, 2, 8, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&[16, 8, 0xff, 1]);
        let mut movements = [0_u8; 16];
        movements[0] = 3;
        bytes.extend_from_slice(&movements);
        bytes
    }

    /// Section with slots 0 and 2 used; returns (section, eof offset).
    pub(crate) fn section() -> (Vec<u8>, usize) {
        let mut section = vec![7, 0xff, 9, 0xff, 0xff, 0xff, 0xff, 0xff];
        let first = section.len();
        section.extend(block());
        let second = section.len();
        section.extend(block());
        // Offsets counted back from eof: slot 2 at eof-8, slot 1 unused at eof-4.
        section.extend_from_slice(&(second as u32).to_le_bytes());
        section.extend_from_slice(&0_u32.to_le_bytes());
        let eof = section.len();
        section.extend_from_slice(&(first as u32).to_le_bytes());
        (section, eof)
    }

    #[test]
    fn reads_used_slots_with_offsets_counted_back_from_the_end() {
        let (section, eof) = section();
        let animations = parse_esp(&section, eof).expect("valid ESP");
        assert_eq!(animations.iter().map(|a| a.id).collect::<Vec<_>>(), [7, 9]);
        let first = &animations[0];
        assert_eq!(first.frames.len(), 2);
        assert_eq!(
            first.frames[0],
            EspFrame {
                sprite_id: 0,
                count: 1,
                time: 2,
                square_side: 16,
                x: 5,
                y: -6
            }
        );
        assert_eq!(
            first.cells[1],
            EspCell {
                image_x: 16,
                image_y: 8,
                offset_x: -1,
                offset_y: 1
            }
        );
    }

    #[test]
    fn drawable_frames_skip_empty_out_of_range_and_unloaded() {
        let (section, eof) = section();
        let mut animation = parse_esp(&section, eof).expect("valid ESP").remove(0);
        assert!(animation.drawable_frames().is_empty(), "no TIM loaded yet");

        let tim = crate::fileio::tim::tests::tim_4bpp(6, 24, 1, &[0; 24 * 24 / 2]);
        let image = crate::fileio::tim::parse_tim(&tim).expect("valid TIM");
        assert_eq!(image.byte_len(), tim.len());
        animation.image = Some(image);
        // Frame 0: cell (0,0) side 16 fits. Frame 1: cell (16,8) side 8 fits.
        assert_eq!(
            animation.drawable_frames(),
            [
                FrameRect {
                    x: 0,
                    y: 0,
                    side: 16
                },
                FrameRect {
                    x: 16,
                    y: 8,
                    side: 8
                }
            ]
        );
        animation.frames[1].square_side = 0;
        animation.frames[0].sprite_id = 5;
        assert!(animation.drawable_frames().is_empty());
    }

    #[test]
    fn rejects_truncated_blocks() {
        let (section, eof) = section();
        assert!(parse_esp(&section[..20], eof).is_err());
        assert!(parse_esp(&[0, 0, 0], 0).is_err());
    }
}
