//! SCD room scripts, migrated from Go `fileio/rdt_scd.go` (instruction sizes,
//! function table, instruction layouts) and `world/aot.go` (`AotDoor`,
//! `AotItem`, `AotObject`, quad test).
//!
//! Go copies each function into a map keyed by a running program counter and
//! stops copying at the function's first `EVT_END`. Rust keeps the raw
//! section bytes and uses byte offsets as program counters: inside a
//! function both numberings advance by the same instruction sizes, so every
//! relative jump lands on the same instruction, and code after an early
//! `EVT_END` (reachable through `if`/`else`) stays executable.

use super::rdt::RdtFile;

/// Go `RDTOffsets.OffsetInitScript` / `OffsetExecuteScript`.
const OFFSET_INIT_SCRIPT: usize = 16;
const OFFSET_ROOM_SCRIPT: usize = 17;

pub const OP_EVT_END: u8 = 1;
pub const OP_EVT_EXEC: u8 = 4;
pub const OP_IF_START: u8 = 6;
pub const OP_ELSE_START: u8 = 7;
pub const OP_END_IF: u8 = 8;
pub const OP_SLEEP: u8 = 9;
pub const OP_SLEEPING: u8 = 10;
pub const OP_FOR: u8 = 13;
pub const OP_FOR_END: u8 = 14;
pub const OP_SWITCH: u8 = 19;
pub const OP_CASE: u8 = 20;
pub const OP_DEFAULT: u8 = 21;
pub const OP_END_SWITCH: u8 = 22;
pub const OP_GOTO: u8 = 23;
pub const OP_GOSUB: u8 = 24;
pub const OP_BREAK: u8 = 26;
pub const OP_CHECK: u8 = 33;
pub const OP_SET_BIT: u8 = 34;
pub const OP_COMPARE: u8 = 35;
pub const OP_SAVE: u8 = 36;
pub const OP_COPY: u8 = 37;
pub const OP_CALC: u8 = 38;
pub const OP_CALC2: u8 = 39;
pub const OP_CUT_CHG: u8 = 41;
pub const OP_AOT_SET: u8 = 44;
pub const OP_OBJ_MODEL_SET: u8 = 45;
pub const OP_WORK_SET: u8 = 46;
pub const OP_POS_SET: u8 = 50;
pub const OP_MEMBER_SET: u8 = 52;
pub const OP_SCA_ID_SET: u8 = 55;
pub const OP_SCE_ESPR_ON: u8 = 58;
pub const OP_DOOR_AOT_SET: u8 = 59;
pub const OP_SCE_EM_SET: u8 = 68;
pub const OP_AOT_RESET: u8 = 70;
pub const OP_ITEM_AOT_SET: u8 = 78;
pub const OP_AOT_SET_4P: u8 = 103;
pub const OP_DOOR_AOT_SET_4P: u8 = 104;
pub const OP_ITEM_AOT_SET_4P: u8 = 105;

/// Go `world.AOT_DOOR`, `AOT_ITEM`, `AOT_EVENT`.
pub const AOT_DOOR: u8 = 1;
pub const AOT_ITEM: u8 = 2;
pub const AOT_EVENT: u8 = 5;

/// Go `InstructionSize` (opcode → instruction length in bytes), completed
/// with the RE2 opcodes Go's table lacks (27, 28, 30, 31, 56, 69, 73, 74, 79,
/// 85, 86, 112–121, 124–142). Go stops decoding a function at an unknown
/// opcode; 13 room-script threads of the local data stopped on opcodes 56,
/// 116, 117 and 133. The added lengths agree with every length Go defines
/// and resume decoding on a valid instruction at each of those places.
pub fn instruction_size(opcode: u8) -> Option<usize> {
    Some(match opcode {
        27 => 6,
        28 | 30 | 31 => 1,
        56 => 3,
        69 => 5,
        73 => 8,
        74 => 2,
        79 => 4,
        85 => 6,
        86 => 4,
        112 | 113 => 1,
        114 => 16,
        115 => 8,
        116 => 4,
        117 => 22,
        118 => 3,
        119 => 4,
        120 => 6,
        121 => 1,
        124..=127 => 6,
        128 => 2,
        129 | 130 => 3,
        131 => 1,
        132 => 2,
        133 => 6,
        134 | 135 => 1,
        136 => 3,
        137 => 1,
        138 | 139 => 6,
        140 => 8,
        141 | 142 => 24,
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

/// One SCD section: raw bytes and the byte offset where each function starts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    bytes: Vec<u8>,
    functions: Vec<usize>,
}

impl Script {
    /// Go `LoadRDT_SCDStream`: a u16 function table whose size in bytes is
    /// the first offset.
    pub fn parse(section: &[u8]) -> Result<Self, String> {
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
        let functions = (0..table_size / 2)
            .map(|index| read_u16(index * 2))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(&bad) = functions.iter().find(|&&start| start >= section.len()) {
            return Err(format!("SCD function starts at {bad}, beyond the section"));
        }
        Ok(Self {
            bytes: section.to_vec(),
            functions,
        })
    }

    #[cfg(test)]
    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// Byte offset of `function` (Go `StartProgramCounter`).
    pub fn function_start(&self, function: usize) -> Option<usize> {
        self.functions.get(function).copied()
    }

    /// Whole instruction at `pc`, or `None` past the end or on an unknown
    /// opcode.
    pub fn instruction(&self, pc: usize) -> Option<&[u8]> {
        let opcode = *self.bytes.get(pc)?;
        let size = instruction_size(opcode)?;
        self.bytes.get(pc..pc + size)
    }
}

/// Init (run once on load) and room (run every frame) scripts of an RDT.
pub fn load_scripts(rdt: &RdtFile) -> (Result<Script, String>, Result<Script, String>) {
    let load = |index: usize, label: &str| {
        let offset = *rdt
            .offsets
            .get(index)
            .ok_or_else(|| format!("RDT has no {label} offset"))? as usize;
        if offset == 0 {
            return Ok(Script::default());
        }
        let section = rdt
            .bytes
            .get(offset..)
            .ok_or_else(|| format!("{label} offset {offset} is beyond the RDT end"))?;
        Script::parse(section).map_err(|error| format!("{label}: {error}"))
    };
    (
        load(OFFSET_INIT_SCRIPT, "init script"),
        load(OFFSET_ROOM_SCRIPT, "room script"),
    )
}

fn i16_at(bytes: &[u8], at: usize) -> i16 {
    i16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

/// Go `isPointInRectangle`: strictly inside the quad, either winding.
pub fn quad_contains(corners: &[[f32; 2]; 4], x: f32, z: f32) -> bool {
    let c = corners;
    let edge = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (z - a[1]) - (b[1] - a[1]) * (x - a[0]);
    let sides = [
        edge(c[0], c[1]),
        edge(c[1], c[2]),
        edge(c[2], c[3]),
        edge(c[3], c[0]),
    ];
    sides.iter().all(|&side| side > 0.0) || sides.iter().all(|&side| side < 0.0)
}

/// Go `geometry.NewRectangle` corner order.
fn rectangle(bytes: &[u8], at: usize) -> [[f32; 2]; 4] {
    let x = f32::from(i16_at(bytes, at));
    let z = f32::from(i16_at(bytes, at + 2));
    let width = f32::from(i16_at(bytes, at + 4));
    let depth = f32::from(i16_at(bytes, at + 6));
    [
        [x, z],
        [x, z + depth],
        [x + width, z + depth],
        [x + width, z],
    ]
}

/// Go `geometry.NewQuadFourPoints`.
fn four_points(bytes: &[u8], at: usize) -> [[f32; 2]; 4] {
    let corner = |index: usize| {
        [
            f32::from(i16_at(bytes, at + index * 4)),
            f32::from(i16_at(bytes, at + 2 + index * 4)),
        ]
    };
    [corner(0), corner(1), corner(2), corner(3)]
}

/// Go `AotHeader`: slot, kind (`Id`), `Type`, floor and `Super`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AotHeader {
    pub aot: u8,
    pub id: u8,
    pub kind: u8,
    pub floor: u8,
    pub super_: u8,
}

impl AotHeader {
    fn read(bytes: &[u8]) -> Self {
        Self {
            aot: bytes[1],
            id: bytes[2],
            kind: bytes[3],
            floor: bytes[4],
            super_: bytes[5],
        }
    }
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
    pub fn contains(&self, x: f32, z: f32) -> bool {
        quad_contains(&self.corners, x, z)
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

    /// Go `ScriptInstrDoorAotSet` (32 bytes) or `ScriptInstrDoorAotSet4p`
    /// (40 bytes).
    pub fn decode(instruction: &[u8]) -> Self {
        let (corners, at) = if instruction[0] == OP_DOOR_AOT_SET_4P {
            (four_points(instruction, 6), 22)
        } else {
            (rectangle(instruction, 6), 14)
        };
        let b = instruction;
        Door {
            aot: b[1],
            floor: b[4],
            corners,
            next_position: [
                f32::from(i16_at(b, at)),
                f32::from(i16_at(b, at + 2)),
                f32::from(i16_at(b, at + 4)),
            ],
            next_dir: i16_at(b, at + 6),
            stage: b[at + 8],
            room: b[at + 9],
            camera: b[at + 10],
            next_floor: b[at + 11],
            door_type: b[at + 13],
            key_id: b[at + 15],
        }
    }
}

/// Go `AotItem`: an item lying in the room.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemAot {
    pub header: AotHeader,
    pub corners: [[f32; 2]; 4],
    pub item_id: u16,
    pub amount: u16,
    /// Flag index that records the item as picked up.
    pub picked_index: u16,
    pub md1_model_id: u8,
    pub act: u8,
}

impl ItemAot {
    /// Go `ScriptInstrItemAotSet` (22 bytes) or `ScriptInstrItemAotSet4p`
    /// (30 bytes).
    pub fn decode(instruction: &[u8]) -> Self {
        let (corners, at) = if instruction[0] == OP_ITEM_AOT_SET_4P {
            (four_points(instruction, 6), 22)
        } else {
            (rectangle(instruction, 6), 14)
        };
        let b = instruction;
        Self {
            header: AotHeader::read(b),
            corners,
            item_id: u16_at(b, at),
            amount: u16_at(b, at + 2),
            picked_index: u16_at(b, at + 4),
            md1_model_id: b[at + 6],
            act: b[at + 7],
        }
    }
}

/// Go `AotObject`: a generic trigger (events, messages, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct AotTrigger {
    pub header: AotHeader,
    pub corners: [[f32; 2]; 4],
    pub data: [u8; 6],
}

impl AotTrigger {
    /// Go `ScriptInstrAotSet` (20 bytes) or `ScriptInstrAotSet4p` (28 bytes).
    pub fn decode(instruction: &[u8]) -> Self {
        let (corners, at) = if instruction[0] == OP_AOT_SET_4P {
            (four_points(instruction, 6), 22)
        } else {
            (rectangle(instruction, 6), 14)
        };
        let mut data = [0; 6];
        data.copy_from_slice(&instruction[at..at + 6]);
        Self {
            header: AotHeader::read(instruction),
            corners,
            data,
        }
    }

    pub fn contains(&self, x: f32, z: f32) -> bool {
        quad_contains(&self.corners, x, z)
    }
}

/// Go `ScriptInstrSceEsprOn`: a room sprite effect (fire, smoke, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptSprite {
    pub id: u8,
    pub kind: u8,
    pub work: u16,
    pub position: [i16; 3],
    pub dir_y: u16,
}

impl ScriptSprite {
    pub fn decode(b: &[u8]) -> Self {
        Self {
            id: b[2],
            kind: b[3],
            work: u16_at(b, 4),
            position: [i16_at(b, 8), i16_at(b, 10), i16_at(b, 12)],
            dir_y: u16_at(b, 14),
        }
    }
}

/// Go `ScriptInstrSceEmSet`: an enemy placed by the script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnemySet {
    pub aot: u8,
    /// Enemy kind: the model file is `EM0xx.EMD` with this value. On the
    /// local data every enemy resolves to an existing file this way.
    pub id: u8,
    /// Go loads `EM%03X.EMD` from this value; on the local data that names
    /// files that do not exist (e.g. 0x46, 0xC2 in ROOM1000).
    pub kind: u8,
    pub status: u8,
    pub floor: u8,
    pub sound_flag: u8,
    pub model_type: u8,
    pub em_set_flag: i8,
    pub position: [i16; 3],
    pub dir_y: u16,
    pub motion: u16,
    pub ctr_flag: u16,
}

impl EnemySet {
    pub fn decode(b: &[u8]) -> Self {
        Self {
            aot: b[2],
            id: b[3],
            kind: b[4],
            status: b[5],
            floor: b[6],
            sound_flag: b[7],
            model_type: b[8],
            em_set_flag: b[9] as i8,
            position: [i16_at(b, 10), i16_at(b, 12), i16_at(b, 14)],
            dir_y: u16_at(b, 16),
            motion: u16_at(b, 18),
            ctr_flag: u16_at(b, 20),
        }
    }
}

/// Go `ScriptInstrObjModelSet`: a room object model (RDT model list).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectModel {
    pub object_index: u8,
    pub object_id: u8,
    pub counter: u8,
    pub wait: u8,
    pub num: u8,
    pub floor: u8,
    pub flag0: u8,
    pub kind: u16,
    pub flag1: u16,
    pub attribute: i16,
    pub position: [i16; 3],
    pub direction: [i16; 3],
    pub offset: [i16; 3],
    pub dimensions: [u16; 3],
    /// Go `MemberSet` index 15 on the object, in degrees.
    pub rotation_degrees: Option<f32>,
}

impl ObjectModel {
    pub fn decode(b: &[u8]) -> Self {
        let triple = |at: usize| [i16_at(b, at), i16_at(b, at + 2), i16_at(b, at + 4)];
        Self {
            object_index: b[1],
            object_id: b[2],
            counter: b[3],
            wait: b[4],
            num: b[5],
            floor: b[6],
            flag0: b[7],
            kind: u16_at(b, 8),
            flag1: u16_at(b, 10),
            attribute: i16_at(b, 12),
            position: triple(14),
            direction: triple(20),
            offset: triple(26),
            dimensions: [u16_at(b, 32), u16_at(b, 34), u16_at(b, 36)],
            rotation_degrees: None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn door_instruction(aot: u8, room: u8) -> Vec<u8> {
        let mut bytes = vec![OP_DOOR_AOT_SET, aot, AOT_DOOR, 0, 0, 0];
        for value in [100_i16, 200, 50, 60, -10, 0, 20, 1024] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&[0, room, 3, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(bytes.len(), 32);
        bytes
    }

    /// Builds an SCD section from function bodies.
    pub(crate) fn script_bytes(functions: &[Vec<u8>]) -> Vec<u8> {
        let mut section = Vec::new();
        let mut offset = functions.len() * 2;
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
    fn parses_the_function_table_and_instructions() {
        let mut first = vec![0x2e, 1, 2];
        first.push(OP_EVT_END);
        let second = vec![OP_EVT_END];
        let script = Script::parse(&script_bytes(&[first, second])).expect("valid script");
        assert_eq!(script.function_count(), 2);
        assert_eq!(script.function_start(0), Some(4));
        assert_eq!(script.function_start(1), Some(8));
        assert_eq!(script.instruction(4), Some(&[0x2e, 1, 2][..]));
        assert_eq!(script.instruction(7), Some(&[OP_EVT_END][..]));
        assert_eq!(script.instruction(99), None);
    }

    #[test]
    fn rejects_a_broken_function_table() {
        assert!(Script::parse(&[]).is_err());
        assert!(Script::parse(&[0xff, 0x00]).is_err());
        assert!(Script::parse(&[4, 0, 50, 0]).is_err());
    }

    #[test]
    fn decodes_a_door_and_its_destination() {
        let door = Door::decode(&door_instruction(0, 0x01));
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
        assert_eq!(door.room_filename(1), "ROOM1011.RDT");
    }

    #[test]
    fn point_must_be_strictly_inside_either_winding() {
        let mut door = Door::decode(&door_instruction(0, 0));
        assert!(door.contains(125.0, 230.0));
        assert!(!door.contains(100.0, 230.0));
        assert!(!door.contains(10.0, 10.0));
        door.corners.reverse();
        assert!(door.contains(125.0, 230.0));
    }

    #[test]
    fn decodes_item_trigger_and_four_point_layouts() {
        let mut item = vec![OP_ITEM_AOT_SET, 3, AOT_ITEM, 0, 0, 0];
        for value in [0_i16, 0, 10, 10, 7, 15, 99] {
            item.extend_from_slice(&value.to_le_bytes());
        }
        item.extend_from_slice(&[4, 1]);
        let item = ItemAot::decode(&item);
        assert_eq!((item.item_id, item.amount, item.picked_index), (7, 15, 99));
        assert_eq!((item.md1_model_id, item.act), (4, 1));

        let mut trigger = vec![OP_AOT_SET_4P, 2, AOT_EVENT, 0, 0, 0];
        for value in [0_i16, 0, 0, 10, 10, 10, 10, 0] {
            trigger.extend_from_slice(&value.to_le_bytes());
        }
        trigger.extend_from_slice(&[1, 0, 0, 6, 0, 0]);
        let trigger = AotTrigger::decode(&trigger);
        assert_eq!(
            trigger.corners,
            [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0]]
        );
        assert_eq!(trigger.data, [1, 0, 0, 6, 0, 0]);
        assert!(trigger.contains(5.0, 5.0));
    }
}
