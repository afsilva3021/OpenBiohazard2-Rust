//! Room messages (RDT offset 13, Go `fileio/rdt_msg.go`).
//!
//! Go reads and decodes every message when it loads a room, then discards
//! the result: no screen shows them yet. Rust keeps the decoded text so a
//! later message box can use it, and reports the count at room load.

use super::rdt::RdtFile;

/// Go `RDTOffsets.OffsetLang1`.
const OFFSET_LANG1: usize = 13;
/// Go reads at most 200 bytes of the last message.
const LAST_MESSAGE_LIMIT: usize = 200;
const END_OF_MESSAGE: u8 = 0xfe;

/// Go `convertText`: byte = row × 16 + column; `_` marks unused codes.
const CONVERT_TEXT: [&[u8; 16]; 6] = [
    b" .___()_____0123",
    b"456789:_,\"!?_ABC",
    b"DEFGHIJKLMNOPQRS",
    b"TUVWXYZ[/]'-_abc",
    b"defghijklmnopqrs",
    b"tuvwxyz_________",
];

/// Go `convertBytesToText`: control codes become nothing, except 0xF3 (`?`)
/// and 0xFC (line break).
pub fn decode(bytes: &[u8]) -> String {
    bytes
        .iter()
        .filter_map(|&byte| match byte {
            0xf3 => Some('?'),
            0xfc => Some('\n'),
            96.. => None,
            _ => Some(char::from(
                CONVERT_TEXT[usize::from(byte / 16)][usize::from(byte % 16)],
            )),
        })
        .collect()
}

/// Messages of the room's first language, or none when the RDT has no
/// message section.
pub fn parse_room_messages(rdt: &RdtFile) -> Result<Vec<String>, String> {
    let offset = rdt
        .offsets
        .get(OFFSET_LANG1)
        .copied()
        .ok_or_else(|| "RDT has no message offset".to_owned())? as usize;
    if offset == 0 {
        return Ok(Vec::new());
    }
    let section = rdt
        .bytes
        .get(offset..)
        .ok_or_else(|| format!("message offset {offset} is beyond the RDT end"))?;
    parse_messages(section)
}

/// Go `LoadRDT_MSGStream`: a u16 offset table whose size is the first
/// offset; every message but the last ends at the next offset, the last at
/// 0xFE or after 200 bytes.
pub(crate) fn parse_messages(section: &[u8]) -> Result<Vec<String>, String> {
    let read_u16 = |at: usize| {
        section
            .get(at..at + 2)
            .map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
            .ok_or_else(|| format!("MSG offset table truncated at byte {at}"))
    };
    let first = read_u16(0)?;
    if first < 2 || first % 2 != 0 {
        return Err(format!("MSG offset table size {first} is invalid"));
    }
    let mut offsets = Vec::with_capacity(first / 2);
    for index in 0..first / 2 {
        offsets.push(read_u16(index * 2)?);
    }
    let mut messages = Vec::with_capacity(offsets.len());
    for pair in offsets.windows(2) {
        if pair[0] >= pair[1] {
            return Err("MSG offsets are not sorted".to_owned());
        }
        let text = section
            .get(pair[0]..pair[1])
            .ok_or_else(|| format!("MSG text {}..{} is beyond the section", pair[0], pair[1]))?;
        messages.push(decode(text));
    }
    let last = offsets[offsets.len() - 1];
    let tail = section
        .get(last..)
        .ok_or_else(|| format!("last MSG text at {last} is beyond the section"))?;
    let tail = &tail[..tail.len().min(LAST_MESSAGE_LIMIT)];
    let end = tail
        .iter()
        .position(|&byte| byte == END_OF_MESSAGE)
        .map_or(tail.len(), |index| index + 1);
    if end == tail.len() && tail.len() < LAST_MESSAGE_LIMIT && tail.last() != Some(&END_OF_MESSAGE)
    {
        return Err("last MSG text has no end marker before the RDT end".to_owned());
    }
    messages.push(decode(&tail[..end]));
    Ok(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_go_character_table_and_control_codes() {
        // "Hi!" = H(0x24) i(0x45) !(0x1a); 0xFC line break; 0xF3 '?'; 0xFE end.
        assert_eq!(
            decode(&[0x24, 0x45, 0x1a, 0xfc, 0x0d, 0xf3, 0xfe]),
            "Hi!\n1?"
        );
        assert_eq!(decode(&[0x00, 0x01]), " .");
    }

    #[test]
    fn splits_messages_by_offset_and_ends_the_last_at_fe() {
        let mut section = vec![4, 0, 6, 0];
        section.extend_from_slice(&[0x24, 0xfe]); // "H"
        section.extend_from_slice(&[0x45, 0xfe, 0x24]); // "i", trailing byte ignored
        assert_eq!(parse_messages(&section).unwrap(), vec!["H", "i"]);
    }

    #[test]
    fn rejects_unsorted_or_truncated_tables() {
        assert!(parse_messages(&[4, 0, 4, 0, 0xfe]).is_err());
        assert!(parse_messages(&[6, 0, 6]).is_err());
        assert!(parse_messages(&[2, 0, 0x28]).is_err());
    }
}
