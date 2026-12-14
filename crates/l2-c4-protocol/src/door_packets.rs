//! Lineage 2 Chronicle 4 door packet encoders (`DoorInfo` 0x4c and `DoorStatusUpdate` 0x4d).

use crate::wire::PacketWriter;

pub fn encode_door_info(
    object_id: i32,
    door_id: i32,
    include_state: bool,
    open: bool,
    max_hp: i32,
    hp: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x4c, 48);
    w.write_d(object_id).write_d(door_id);
    if include_state {
        w.write_d(1)
            .write_d(1)
            .write_d(if open { 0 } else { 1 })
            .write_d(max_hp)
            .write_d(hp)
            .write_d(0)
            .write_d(0);
    }
    w.finish(true)
}

pub fn encode_door_status_update(
    object_id: i32,
    open: bool,
    damage: i32,
    attackable: bool,
    door_id: i32,
    max_hp: i32,
    hp: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x4d, 40);
    w.write_d(object_id)
        .write_d(if open { 0 } else { 1 })
        .write_d(damage)
        .write_d(i32::from(attackable))
        .write_d(door_id)
        .write_d(max_hp)
        .write_d(hp);
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn door_info_and_status_update_roundtrip() {
        let bare = encode_door_info(5001, 19160001, false, true, 0, 0);
        let mut r = PacketReader::new(&bare);
        assert_eq!(r.opcode(), Some(0x4c));
        assert_eq!(r.read_d().unwrap(), 5001);
        assert_eq!(r.read_d().unwrap(), 19160001);

        let full = encode_door_info(5001, 19160001, true, false, 10000, 7500);
        let mut fr = PacketReader::new(&full);
        assert_eq!(fr.opcode(), Some(0x4c));
        assert_eq!(fr.read_d().unwrap(), 5001);
        assert_eq!(fr.read_d().unwrap(), 19160001);
        assert_eq!(fr.read_d().unwrap(), 1);
        assert_eq!(fr.read_d().unwrap(), 1);
        assert_eq!(fr.read_d().unwrap(), 1);
        assert_eq!(fr.read_d().unwrap(), 10000);
        assert_eq!(fr.read_d().unwrap(), 7500);

        let st = encode_door_status_update(5001, false, 2, true, 19160001, 10000, 7500);
        let mut sr = PacketReader::new(&st);
        assert_eq!(sr.opcode(), Some(0x4d));
        assert_eq!(sr.read_d().unwrap(), 5001);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 2);
        assert_eq!(sr.read_d().unwrap(), 1);
        assert_eq!(sr.read_d().unwrap(), 19160001);
        assert_eq!(sr.read_d().unwrap(), 10000);
        assert_eq!(sr.read_d().unwrap(), 7500);
    }
}
