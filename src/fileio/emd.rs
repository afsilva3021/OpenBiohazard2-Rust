//! Enemy models, migrated from Go `fileio/emd.go` (`LoadEMDStream`).
//!
//! An `EM0xx.EMD` file has the PLD layout with more sections: an 8-byte header
//! (directory offset, field count) and a directory of 8 offsets — unknown,
//! then three EDD/EMR animation pairs, then the MD1 mesh. The texture is the
//! separate `EM0xx.TIM` next to it. Rust uses the first EDD/EMR pair, which
//! also carries the skeleton (Go reads all three and renders none of them).

use std::{fs, path::Path};

use super::pld::{
    parse_edd, parse_emr_frames, parse_md1_geometry, read_skeleton, textured_vertices, EddFrame,
    EmrFrame, PldModel,
};
use super::tim::parse_tim;

const EMD_HEADER_SIZE: usize = 8;
/// Go `EMDOffsets`: unknown, EDD1, EMR1, EDD2, EMR2, EDD3, EMR3, MD1.
const EMD_DIRECTORY_FIELDS: usize = 8;
const SECTION_EDD1: usize = 1;
const SECTION_EMR1: usize = 2;
const SECTION_MD1: usize = 7;
const MAX_EMD_BYTES: u64 = 16 * 1024 * 1024;

/// File name Go uses for a `SCE_EM_SET` type (`EM%03X.EMD`, upper-case hex
/// as on the GOG install).
pub fn emd_filename(kind: u8) -> String {
    format!("EM{:03X}.EMD", u16::from(kind))
}

/// Loads `EM0xx.EMD` and its `EM0xx.TIM`.
pub fn load_emd(emd_path: &Path) -> Result<PldModel, String> {
    let read = |path: &Path| {
        let length = fs::metadata(path)
            .map_err(|error| format!("failed to open {}: {error}", path.display()))?
            .len();
        if length > MAX_EMD_BYTES {
            return Err(format!(
                "{} is {length} bytes; limit is {MAX_EMD_BYTES}",
                path.display()
            ));
        }
        fs::read(path).map_err(|error| format!("failed to read {}: {error}", path.display()))
    };
    let emd = read(emd_path)?;
    let tim = read(&emd_path.with_extension("TIM"))?;
    parse_emd(&emd, &tim).map_err(|error| format!("invalid EMD {}: {error}", emd_path.display()))
}

pub(crate) fn parse_emd(emd: &[u8], tim: &[u8]) -> Result<PldModel, String> {
    let offsets = parse_directory(emd)?;
    let directory_offset = read_u32(emd, 0)? as usize;
    // A section ends at the next section start (or the directory).
    let end_of = |start: usize| {
        offsets
            .iter()
            .copied()
            .chain(std::iter::once(directory_offset))
            .filter(|&offset| offset > start)
            .min()
            .unwrap_or(emd.len())
            .min(emd.len())
    };
    let edd_start = offsets[SECTION_EDD1];
    let emr_start = offsets[SECTION_EMR1];
    let md1_start = offsets[SECTION_MD1];

    let animations = parse_edd(&emd[edd_start..])?;
    let emr = &emd[emr_start..end_of(emr_start)];
    // The PLD validation also bounds the EMR mesh-id list; in 9 of the 58
    // EMD files that list runs one byte past the hierarchy, so only the
    // child lists are bounds-checked here (by `read_skeleton`).
    let skeleton = read_skeleton(emr)?;
    if skeleton.relative_positions.is_empty() {
        return Err("EMR declares no bones".to_owned());
    }
    let frame_count = animations
        .iter()
        .flatten()
        .map(|entry| entry.frame_id + 1)
        .max()
        .unwrap_or(0);
    let frames = parse_emr_frames(
        &emd[emr_start..],
        frame_count,
        skeleton.relative_positions.len(),
    )?;
    let mut geometry = parse_md1_geometry(&emd[md1_start..end_of(md1_start)], None)?;
    // Most enemy MD1s carry more components than bones (zombies: 17 meshes,
    // 15 bones). The extra meshes have no bone to follow, so only the
    // components paired with a bone by index are drawn.
    geometry
        .components
        .truncate(skeleton.relative_positions.len());
    let texture = parse_tim(tim).map_err(|error| format!("EMD texture: {error}"))?;
    let (vertices, components) = textured_vertices(&geometry, &texture)?;
    Ok(PldModel {
        vertices,
        components,
        skeleton,
        animations,
        frames,
        texture,
    })
}

/// The animation table an enemy stands in: the table (2+ frames) whose EMR
/// frames move the root least. Go never animates enemies; a stationary loop
/// avoids walking in place, since enemies have no movement yet.
pub fn standing_pose(animations: &[Vec<EddFrame>], frames: &[EmrFrame]) -> Option<usize> {
    animations
        .iter()
        .enumerate()
        .filter(|(_, table)| table.len() >= 2)
        .map(|(index, table)| {
            let travel: f64 = table
                .iter()
                .filter_map(|entry| frames.get(entry.frame_id))
                .map(|frame| {
                    frame
                        .speed
                        .iter()
                        .map(|&value| f64::from(value).abs())
                        .sum::<f64>()
                })
                .sum::<f64>()
                / table.len() as f64;
            (index, travel)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, String> {
    bytes
        .get(at..at + 4)
        .map(|value| u32::from_le_bytes([value[0], value[1], value[2], value[3]]))
        .ok_or_else(|| format!("EMD truncated at byte {at}"))
}

fn parse_directory(bytes: &[u8]) -> Result<[usize; EMD_DIRECTORY_FIELDS], String> {
    if bytes.len() < EMD_HEADER_SIZE {
        return Err("truncated 8-byte EMD header".to_owned());
    }
    let directory_offset = read_u32(bytes, 0)? as usize;
    let count = read_u32(bytes, 4)? as usize;
    if count < EMD_DIRECTORY_FIELDS {
        return Err(format!(
            "EMD declares {count} directory fields; expected at least {EMD_DIRECTORY_FIELDS}"
        ));
    }
    let mut offsets = [0_usize; EMD_DIRECTORY_FIELDS];
    for (index, offset) in offsets.iter_mut().enumerate() {
        *offset = read_u32(bytes, directory_offset + index * 4)? as usize;
    }
    for index in [SECTION_EDD1, SECTION_EMR1, SECTION_MD1] {
        if offsets[index] < EMD_HEADER_SIZE || offsets[index] >= bytes.len() {
            return Err(format!(
                "EMD section {index} offset {} is outside the file",
                offsets[index]
            ));
        }
    }
    Ok(offsets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(id: usize) -> EddFrame {
        EddFrame {
            frame_id: id,
            flag: 0,
        }
    }

    fn emr(speed: i16) -> EmrFrame {
        EmrFrame {
            offset: [0; 3],
            speed: [speed, 0, 0],
            rotations: Vec::new(),
        }
    }

    #[test]
    fn file_name_is_upper_case_hex() {
        assert_eq!(emd_filename(0x10), "EM010.EMD");
        assert_eq!(emd_filename(0x1e), "EM01E.EMD");
    }

    #[test]
    fn standing_pose_picks_the_table_with_the_least_root_travel() {
        let frames = vec![emr(-60), emr(-60), emr(1), emr(0), emr(5)];
        let tables = vec![
            vec![frame(0), frame(1)],
            vec![frame(4)],
            vec![frame(2), frame(3)],
        ];
        assert_eq!(standing_pose(&tables, &frames), Some(2));
        assert_eq!(standing_pose(&[vec![frame(0)]], &frames), None);
    }

    #[test]
    fn rejects_short_or_inconsistent_directories() {
        assert!(parse_emd(&[], &[]).is_err());
        let mut bytes = vec![0_u8; 48];
        bytes[0] = 8; // directory right after the header
        bytes[4] = 8;
        // All offsets zero: sections overlap the header.
        assert!(parse_emd(&bytes, &[]).is_err());
        bytes[4] = 3;
        assert!(parse_emd(&bytes, &[]).is_err());
    }
}
