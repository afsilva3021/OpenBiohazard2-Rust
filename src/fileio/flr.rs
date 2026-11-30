//! Floor sound areas (RDT offset 11, Go `fileio/rdt_flr.go`).
//!
//! Go reads them when it loads a room and discards them: it plays no sound.
//! Rust keeps them for a future audio stage and reports the count.

use super::rdt::RdtFile;

/// Go `RDTOffsets.OffsetFloorSound`.
const OFFSET_FLOOR_SOUND: usize = 11;
const RECORD_SIZE: usize = 12;

/// Go `FLRSound`: an XZ rectangle and the sound effect played on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorSound {
    pub x: i16,
    pub z: i16,
    pub width: u16,
    pub depth: u16,
    pub sound_effect: u16,
    pub height: u16,
}

pub fn parse_floor_sounds(rdt: &RdtFile) -> Result<Vec<FloorSound>, String> {
    let offset = rdt
        .offsets
        .get(OFFSET_FLOOR_SOUND)
        .copied()
        .ok_or_else(|| "RDT has no floor sound offset".to_owned())? as usize;
    if offset == 0 {
        return Ok(Vec::new());
    }
    let section = rdt
        .bytes
        .get(offset..)
        .ok_or_else(|| format!("floor sound offset {offset} is beyond the RDT end"))?;
    parse(section)
}

/// Go `LoadRDT_FLRStream`: a u16 count, then 12-byte records.
pub(crate) fn parse(section: &[u8]) -> Result<Vec<FloorSound>, String> {
    let count = section
        .get(..2)
        .map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
        .ok_or_else(|| "floor sound count is truncated".to_owned())?;
    let records = section
        .get(2..2 + count * RECORD_SIZE)
        .ok_or_else(|| format!("{count} floor sound records run past the RDT end"))?;
    Ok((0..count)
        .map(|index| &records[index * RECORD_SIZE..(index + 1) * RECORD_SIZE])
        .map(|record| {
            let u = |at: usize| u16::from_le_bytes([record[at], record[at + 1]]);
            FloorSound {
                x: u(0) as i16,
                z: u(2) as i16,
                width: u(4),
                depth: u(6),
                sound_effect: u(8),
                height: u(10),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_count_and_records() {
        let mut section = vec![1, 0];
        for value in [-100_i16, 200, 300, 400, 7, 8] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        let sounds = parse(&section).unwrap();
        assert_eq!(
            sounds,
            vec![FloorSound {
                x: -100,
                z: 200,
                width: 300,
                depth: 400,
                sound_effect: 7,
                height: 8
            }]
        );
        assert!(parse(&[2, 0, 0, 0]).is_err());
        assert!(parse(&[]).is_err());
    }
}
