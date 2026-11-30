//! Room object models (items and props placed by `OBJ_MODEL_SET`), migrated
//! from Go `fileio/rdt.go` (`RDTItemOffsets`, `ItemTextureData`,
//! `ItemModelData`) and `geometry/md1geometry.go` (`NewMD1Geometry`).
//!
//! The RDT header's `NumModels` gives the number of 8-byte records at offset
//! index 10: a TIM offset and an MD1 offset. Go reads every TIM and skips
//! records whose MD1 offset is 0. Both sections are read up to the end of the
//! file, as Go does (`fileLength - offset`).

use super::pld::{parse_md1_geometry, textured_vertices, ComponentRange, ModelVertex};
use super::rdt::RdtFile;
use super::tim::{parse_tim, TimImage};

/// Go `RDTOffsets.OffsetItems`.
const OFFSET_ITEMS: usize = 10;
const RECORD_SIZE: usize = 8;

/// One room object: component-local vertices (Go draws them without bone
/// offsets) and the TIM they sample.
#[derive(Debug)]
pub struct RoomObjectModel {
    pub vertices: Vec<ModelVertex>,
    pub components: Vec<ComponentRange>,
    pub texture: TimImage,
}

/// Models indexed like Go's `ItemModelData`: `None` for a record without a
/// model or one that fails to decode (logged).
pub fn parse_room_object_models(rdt: &RdtFile) -> Vec<Option<RoomObjectModel>> {
    let count = usize::from(rdt.header.num_models);
    if count == 0 {
        return Vec::new();
    }
    let Some(&table) = rdt.offsets.get(OFFSET_ITEMS) else {
        eprintln!("RDT has no item model offset; {count} object models skipped");
        return (0..count).map(|_| None).collect();
    };
    parse_models(&rdt.bytes, table as usize, count)
}

pub(crate) fn parse_models(
    bytes: &[u8],
    table: usize,
    count: usize,
) -> Vec<Option<RoomObjectModel>> {
    (0..count)
        .map(
            |index| match parse_model(bytes, table + index * RECORD_SIZE) {
                Ok(model) => model,
                Err(error) => {
                    eprintln!("Room object model {index}: {error}");
                    None
                }
            },
        )
        .collect()
}

fn parse_model(bytes: &[u8], record: usize) -> Result<Option<RoomObjectModel>, String> {
    let field = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| format!("model record at {record} is beyond the RDT end"))
    };
    let texture_offset = field(record)?;
    let model_offset = field(record + 4)?;
    if model_offset == 0 {
        return Ok(None);
    }
    let texture = bytes
        .get(texture_offset..)
        .filter(|section| !section.is_empty())
        .ok_or_else(|| format!("TIM offset {texture_offset} is beyond the RDT end"))
        .and_then(|section| parse_tim(section).map_err(|error| format!("TIM: {error}")))?;
    let md1 = bytes
        .get(model_offset..)
        .ok_or_else(|| format!("MD1 offset {model_offset} is beyond the RDT end"))?;
    let geometry = parse_md1_geometry(md1, None).map_err(|error| format!("MD1: {error}"))?;
    let (vertices, components) = textured_vertices(&geometry, &texture)?;
    Ok(Some(RoomObjectModel {
        vertices,
        components,
        texture,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_without_model_is_none_and_bad_offsets_are_logged_as_none() {
        // Two records: model offset 0, then offsets beyond the data.
        let mut bytes = vec![0_u8; 16];
        bytes[8..12].copy_from_slice(&1000_u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&2000_u32.to_le_bytes());
        let models = parse_models(&bytes, 0, 2);
        assert_eq!(models.len(), 2);
        assert!(models.iter().all(Option::is_none));
        // A table beyond the data still yields one slot per model.
        assert_eq!(parse_models(&bytes, 100, 3).len(), 3);
    }
}
