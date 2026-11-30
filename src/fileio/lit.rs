//! Per-camera lights, migrated from Go `fileio/rdt_lit.go` (`LITCameraLight`)
//! and `render/room.go` (`BuildEnvironmentLight`).

use super::rdt::RdtFile;

/// Go `RDTOffsets.OffsetLights`.
const OFFSET_LIGHTS: usize = 9;
/// Go `LITCameraLight`: 2×u16 type, 3 RGB colours, ambient RGB, 3 positions
/// (3×i16 each), 3 brightness u16 values.
pub const LIT_RECORD_SIZE: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraLight {
    pub light_type: [u16; 2],
    pub colors: [[u8; 3]; 3],
    pub ambient: [u8; 3],
    pub positions: [[i16; 3]; 3],
    pub brightness: [u16; 3],
}

/// The LIT record of `camera_index` (Go reads one record per camera).
pub fn camera_light(rdt: &RdtFile, camera_index: usize) -> Result<CameraLight, String> {
    if camera_index >= rdt.cameras.len() {
        return Err(format!(
            "camera {camera_index} has no LIT record ({} cameras)",
            rdt.cameras.len()
        ));
    }
    let offset = *rdt
        .offsets
        .get(OFFSET_LIGHTS)
        .ok_or_else(|| "RDT has no LIT offset".to_owned())? as usize;
    if offset == 0 {
        return Err("RDT has no LIT section".to_owned());
    }
    let start = offset + camera_index * LIT_RECORD_SIZE;
    let record = rdt
        .bytes
        .get(start..start + LIT_RECORD_SIZE)
        .ok_or_else(|| format!("LIT record {camera_index} at {start} is beyond the RDT end"))?;
    Ok(parse_record(record))
}

pub(crate) fn parse_record(bytes: &[u8]) -> CameraLight {
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let i16_at = |at: usize| i16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let rgb = |at: usize| [bytes[at], bytes[at + 1], bytes[at + 2]];
    let position = |at: usize| [i16_at(at), i16_at(at + 2), i16_at(at + 4)];
    CameraLight {
        light_type: [u16_at(0), u16_at(2)],
        colors: [rgb(4), rgb(7), rgb(10)],
        ambient: rgb(13),
        positions: [position(16), position(22), position(28)],
        brightness: [u16_at(34), u16_at(36), u16_at(38)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_40_byte_go_layout() {
        let mut bytes = vec![0x01, 0x00, 0x02, 0x00];
        bytes.extend_from_slice(&[10, 20, 30, 40, 50, 60, 70, 80, 90]);
        bytes.extend_from_slice(&[255, 128, 0]);
        for value in [100_i16, -200, 300, 1, 2, 3, -4, -5, -6] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for value in [1000_u16, 2000, 3000] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        assert_eq!(bytes.len(), LIT_RECORD_SIZE);

        let light = parse_record(&bytes);
        assert_eq!(light.light_type, [1, 2]);
        assert_eq!(light.colors, [[10, 20, 30], [40, 50, 60], [70, 80, 90]]);
        assert_eq!(light.ambient, [255, 128, 0]);
        assert_eq!(light.positions[0], [100, -200, 300]);
        assert_eq!(light.positions[2], [-4, -5, -6]);
        assert_eq!(light.brightness, [1000, 2000, 3000]);
    }
}
