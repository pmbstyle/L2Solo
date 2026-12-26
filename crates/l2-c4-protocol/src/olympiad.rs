//! Lineage 2 Chronicle 4 Grand Olympiad extended wire packets (`0xfe 0x29..=0x2c`).

use crate::wire::PacketWriter;

/// Encodes `ExOlympiadUserInfo` (`0xfe 0x29`):
/// `chcdSddddd` — side (`1` or `2`), object id, name, class id, cur/max HP, cur/max CP.
#[allow(clippy::too_many_arguments)]
pub fn encode_ex_olympiad_user_info(
    side: u8,
    object_id: i32,
    name: &str,
    class_id: i32,
    cur_hp: i32,
    max_hp: i32,
    cur_cp: i32,
    max_cp: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 64);
    w.write_h_u16(0x29)
        .write_c(side)
        .write_d(object_id)
        .write_s(name)
        .write_d(class_id)
        .write_d(cur_hp)
        .write_d(max_hp)
        .write_d(cur_cp)
        .write_d(max_cp);
    w.finish(true)
}

/// Encodes `ExOlympiadSpelledInfo` (`0xfe 0x2a`):
/// `chdd` followed by `count` entries of `(skill_id: i32, dat: u16, duration_sec: i32)`.
pub fn encode_ex_olympiad_spelled_info(
    object_id: i32,
    effects: &[(i32, u16, i32)],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 16 + effects.len() * 10);
    w.write_h_u16(0x2a)
        .write_d(object_id)
        .write_d(i32::try_from(effects.len()).unwrap_or(i32::MAX));
    for &(skill_id, dat, duration_sec) in effects {
        w.write_d(skill_id).write_h_u16(dat).write_d(duration_sec);
    }
    w.finish(true)
}

/// Encodes `ExOlympiadMode` (`0xfe 0x2b`):
/// `0` = normal/exit, `1` = contestant side 1, `2` = contestant side 2, `3` = spectator.
pub fn encode_ex_olympiad_mode(mode: u8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 8);
    w.write_h_u16(0x2b).write_c(mode);
    w.finish(true)
}

/// Encodes `ExOlympiadMatchEnd` (`0xfe 0x2c`).
pub fn encode_ex_olympiad_match_end() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xfe, 4);
    w.write_h_u16(0x2c);
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn olympiad_ex_packets_roundtrip() {
        let ui = encode_ex_olympiad_user_info(1, 1001, "Alpha", 88, 5000, 5200, 1800, 2000);
        let mut r = PacketReader::new(&ui);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x29);
        assert_eq!(r.read_c().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1001);
        assert_eq!(r.read_s().unwrap(), "Alpha");
        assert_eq!(r.read_d().unwrap(), 88);
        assert_eq!(r.read_d().unwrap(), 5000);
        assert_eq!(r.read_d().unwrap(), 5200);
        assert_eq!(r.read_d().unwrap(), 1800);
        assert_eq!(r.read_d().unwrap(), 2000);
        assert!(r.remaining() <= 11, "unexpected trailing padding: {}", r.remaining());

        let sp = encode_ex_olympiad_spelled_info(1001, &[(1040, 3, 1200), (1068, 3, 900)]);
        let mut r = PacketReader::new(&sp);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x2a);
        assert_eq!(r.read_d().unwrap(), 1001);
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(r.read_d().unwrap(), 1040);
        assert_eq!(r.read_h().unwrap(), 3);
        assert_eq!(r.read_d().unwrap(), 1200);
        assert_eq!(r.read_d().unwrap(), 1068);
        assert_eq!(r.read_h().unwrap(), 3);
        assert_eq!(r.read_d().unwrap(), 900);
        assert!(r.remaining() <= 11, "unexpected trailing padding: {}", r.remaining());

        let mode = encode_ex_olympiad_mode(3);
        let mut r = PacketReader::new(&mode);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x2b);
        assert_eq!(r.read_c().unwrap(), 3);
        assert!(r.remaining() <= 11, "unexpected trailing padding: {}", r.remaining());

        let end = encode_ex_olympiad_match_end();
        let mut r = PacketReader::new(&end);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h().unwrap(), 0x2c);
        assert!(r.remaining() <= 11, "unexpected trailing padding: {}", r.remaining());
    }
}
