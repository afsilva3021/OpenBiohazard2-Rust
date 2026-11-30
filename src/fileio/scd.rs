//! Room-script door triggers, migrated from Go `fileio/rdt_scd.go`
//! (instruction sizes, function table), `script/scriptaot.go`
//! (`ScriptDoorAotSet`, `ScriptDoorAotSet4p`) and `world/aot.go` (`AotDoor`,
//! `GetDoorNearPlayer`).
//!
//! Go runs the init script in its script VM. Rust does not migrate that VM
//! yet: it scans every init-script function linearly and collects the door
//! instructions it meets, without evaluating `if`/`else` conditions. When the
//! script sets the same AOT slot more than once, the last instruction wins, as
//! it would after the VM overwrote the slot.

use super::rdt::RdtFile;

/// Go `RDTOffsets.OffsetInitScript`.
const OFFSET_INIT_SCRIPT: usize = 16;

const OP_EVT_END: u8 = 1;
const OP_DOOR_AOT_SET: u8 = 59;
const OP_DOOR_AOT_SET_4P: u8 = 104;
/// Go `world.AOT_DOOR`.
const AOT_DOOR: u8 = 1;

/// Go `InstructionSize` (opcode → instruction length in bytes).
fn instruction_size(opcode: u8) -> Option<usize> {
    Some(match opcode {
        0..=2 => 1,
        3 | 4 => 4,
        5 => 2,
        6 | 7 => 4,
        8 => 1,
        9 => 4,
        10 => 3,
        11 | 12 => 1,
        13 => 6,
        14 => 2,
        15 => 4,
        16 => 2,
        17 => 4,
        18 => 2,
        19 => 4,
        20 => 6,
        21 | 22 => 2,
        23 => 6,
        24..=26 => 2,
        29 => 4,
        32 => 1,
        33 | 34 => 4,
        35 => 6,
        36 => 4,
        37 => 3,
        38 => 6,
        39 => 4,
        40 => 1,
        41 => 2,
        42 => 1,
        43 => 6,
        44 => 20,
        45 => 38,
        46 => 3,
        47 => 4,
        48 | 49 => 1,
        50 | 51 => 8,
        52 => 4,
        53 => 3,
        54 => 12,
        55 => 4,
        57 => 8,
        58 => 16,
        59 => 32,
        60 => 2,
        61 => 3,
        62 => 6,
        63 => 4,
        64 => 8,
        65 => 10,
        66 => 1,
        67 => 4,
        68 => 22,
        70 => 10,
        71 => 2,
        72 => 16,
        75 => 3,
        76 => 5,
        77 | 78 => 22,
        80 => 4,
        81..=83 => 6,
        84 => 22,
        87 => 8,
        88 | 89 => 4,
        90 | 91 => 2,
        92 => 3,
        93..=95 => 2,
        96 => 14,
        97 => 4,
        98 => 2,
        99 => 1,
        100 => 16,
        101 => 2,
        102 => 1,
        103 => 28,
        104 => 40,
        105 => 30,
        106 => 6,
        107 => 4,
        108 => 1,
        109 => 4,
        110 => 6,
        111 => 2,
        122 | 123 => 16,
        _ => return None,
    })
}

/// Go `AotDoor`: entering `corners` and opening it loads stage `stage + 1`,
/// room `room`, camera `camera`, with the player at `next_position`.
#[derive(Debug, Clone, PartialEq)]
pub struct Door {
    pub aot: u8,
    pub floor: u8,
    /// XZ corners in order (Go `geometry.Quad` vertices).
    pub corners: [[f32; 2]; 4],
    pub next_position: [f32; 3],
    /// Raw 12-bit engine direction (4096 = full turn).
    pub next_dir: i16,
    /// Zero-based stage, as stored in the script.
    pub stage: u8,
    pub room: u8,
    pub camera: u8,
    pub next_floor: u8,
    pub door_type: u8,
    pub key_id: u8,
}

impl Door {
    /// Go `isPointInRectangle`: strictly inside the quad, either winding.
    pub fn contains(&self, x: f32, z: f32) -> bool {
        let c = self.corners;
        let edge =
            |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (z - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let sides = [
            edge(c[0], c[1]),
            edge(c[1], c[2]),
            edge(c[2], c[3]),
            edge(c[3], c[0]),
        ];
        sides.iter().all(|&side| side > 0.0) || sides.iter().all(|&side| side < 0.0)
    }

    /// Filename of the destination room for `player` (Go `GetRoomFilename`,
    /// `ROOM%01d%02x%01d.RDT`, upper-case hex as on disk).
    pub fn room_filename(&self, player: u8) -> String {
        format!(
            "ROOM{}{:02X}{}.RDT",
            u16::from(self.stage) + 1,
            self.room,
            player
        )
    }
}

/// Doors set by the RDT init script.
pub fn parse_doors(rdt: &RdtFile) -> Result<Vec<Door>, String> {
    let offset = *rdt
        .offsets
        .get(OFFSET_INIT_SCRIPT)
        .ok_or_else(|| "RDT has no init script offset".to_owned())? as usize;
    if offset == 0 {
        return Ok(Vec::new());
    }
    let section = rdt
        .bytes
        .get(offset..)
        .ok_or_else(|| format!("init script offset {offset} is beyond the RDT end"))?;
    parse_script_doors(section)
}

/// Scans an SCD section: a table of u16 function offsets (its size is the
/// first offset), then the functions, each ending at `EVT_END`.
pub(crate) fn parse_script_doors(section: &[u8]) -> Result<Vec<Door>, String> {
    let read_u16 = |at: usize| {
        section
            .get(at..at + 2)
            .map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
            .ok_or_else(|| format!("SCD function table truncated at byte {at}"))
    };
    let table_size = read_u16(0)?;
    if table_size < 2 || table_size % 2 != 0 || table_size > section.len() {
        return Err(format!("SCD function table size {table_size} is invalid"));
    }
    let mut starts = Vec::with_capacity(table_size / 2);
    for index in 0..table_size / 2 {
        starts.push(read_u16(index * 2)?);
    }

    let mut doors: Vec<Door> = Vec::new();
    for (function, &start) in starts.iter().enumerate() {
        let end = starts
            .get(function + 1)
            .copied()
            .filter(|&next| next > start)
            .unwrap_or(section.len())
            .min(section.len());
        let mut at = start;
        while at < end {
            let opcode = section[at];
            let Some(size) = instruction_size(opcode) else {
                eprintln!("SCD function {function}: unknown opcode {opcode} at byte {at}; rest of the function skipped");
                break;
            };
            let Some(instruction) = section.get(at..at + size) else {
                break;
            };
            let door = match opcode {
                OP_DOOR_AOT_SET => Some(door_aot_set(instruction)),
                OP_DOOR_AOT_SET_4P => Some(door_aot_set_4p(instruction)),
                _ => None,
            };
            if let Some(door) = door {
                if instruction[2] == AOT_DOOR {
                    doors.retain(|existing| existing.aot != door.aot);
                    doors.push(door);
                } else {
                    // Go logs and ignores doors with another AOT type.
                    eprintln!(
                        "SCD door at byte {at} has AOT type {}; ignored",
                        instruction[2]
                    );
                }
            }
            if opcode == OP_EVT_END {
                break;
            }
            at += size;
        }
    }
    Ok(doors)
}

fn i16_at(bytes: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([bytes[at], bytes[at + 1]])
}

/// Go `ScriptInstrDoorAotSet` (32 bytes); bounds are Go `NewRectangle`.
fn door_aot_set(bytes: &[u8]) -> Door {
    let x = f32::from(i16_at(bytes, 6));
    let z = f32::from(i16_at(bytes, 8));
    let width = f32::from(i16_at(bytes, 10));
    let depth = f32::from(i16_at(bytes, 12));
    door_tail(
        bytes,
        [
            [x, z],
            [x, z + depth],
            [x + width, z + depth],
            [x + width, z],
        ],
        14,
    )
}

/// Go `ScriptInstrDoorAotSet4p` (40 bytes).
fn door_aot_set_4p(bytes: &[u8]) -> Door {
    let corner = |index: usize| {
        [
            f32::from(i16_at(bytes, 6 + index * 4)),
            f32::from(i16_at(bytes, 8 + index * 4)),
        ]
    };
    door_tail(bytes, [corner(0), corner(1), corner(2), corner(3)], 22)
}

/// Shared fields after the bounds: NextX/Y/Z/Dir, Stage, Room, Camera,
/// NextFloor, TextureType, DoorType, KnockType, KeyId, KeyType, Free.
fn door_tail(bytes: &[u8], corners: [[f32; 2]; 4], at: usize) -> Door {
    Door {
        aot: bytes[1],
        floor: bytes[4],
        corners,
        next_position: [
            f32::from(i16_at(bytes, at)),
            f32::from(i16_at(bytes, at + 2)),
            f32::from(i16_at(bytes, at + 4)),
        ],
        next_dir: i16_at(bytes, at + 6),
        stage: bytes[at + 8],
        room: bytes[at + 9],
        camera: bytes[at + 10],
        next_floor: bytes[at + 11],
        door_type: bytes[at + 13],
        key_id: bytes[at + 15],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door_instruction(aot: u8, room: u8) -> Vec<u8> {
        let mut bytes = vec![OP_DOOR_AOT_SET, aot, AOT_DOOR, 0, 0, 0];
        for value in [100_i16, 200, 50, 60, -10, 0, 20, 1024] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&[0, room, 3, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(bytes.len(), 32);
        bytes
    }

    fn script(functions: &[Vec<u8>]) -> Vec<u8> {
        let table = functions.len() * 2;
        let mut section = Vec::new();
        let mut offset = table;
        for function in functions {
            section.extend_from_slice(&(offset as u16).to_le_bytes());
            offset += function.len();
        }
        for function in functions {
            section.extend_from_slice(function);
        }
        section
    }

    #[test]
    fn collects_doors_across_functions_and_skips_other_instructions() {
        let mut first = vec![0x2e, 1, 2]; // WORK_SET, 3 bytes
        first.extend(door_instruction(0, 0x01));
        first.push(OP_EVT_END);
        let mut second = door_instruction(4, 0x02);
        second.push(OP_EVT_END);
        let doors = parse_script_doors(&script(&[first, second])).expect("valid script");

        assert_eq!(doors.len(), 2);
        let door = &doors[0];
        assert_eq!(
            door.corners,
            [
                [100.0, 200.0],
                [100.0, 260.0],
                [150.0, 260.0],
                [150.0, 200.0]
            ]
        );
        assert_eq!(door.next_position, [-10.0, 0.0, 20.0]);
        assert_eq!(door.next_dir, 1024);
        assert_eq!(
            (door.stage, door.room, door.camera, door.door_type),
            (0, 0x01, 3, 1)
        );
        assert_eq!(door.room_filename(0), "ROOM1010.RDT");
        assert_eq!(doors[1].room_filename(1), "ROOM1021.RDT");
    }

    #[test]
    fn later_instruction_replaces_the_same_aot_slot() {
        let mut function = door_instruction(2, 0x05);
        function.extend(door_instruction(2, 0x06));
        function.push(OP_EVT_END);
        let doors = parse_script_doors(&script(&[function])).expect("valid script");
        assert_eq!(doors.len(), 1);
        assert_eq!(doors[0].room, 0x06);
    }

    #[test]
    fn point_must_be_strictly_inside_either_winding() {
        let mut door = door_aot_set(&door_instruction(0, 0));
        assert!(door.contains(125.0, 230.0));
        assert!(!door.contains(100.0, 230.0));
        assert!(!door.contains(10.0, 10.0));
        door.corners.reverse();
        assert!(door.contains(125.0, 230.0));
    }

    #[test]
    fn rejects_a_broken_function_table() {
        assert!(parse_script_doors(&[]).is_err());
        assert!(parse_script_doors(&[0xff, 0x00]).is_err());
    }
}
