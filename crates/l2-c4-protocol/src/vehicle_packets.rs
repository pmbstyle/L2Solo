//! Lineage 2 Chronicle 4 (protocol 656) Boats & Vehicles server-to-client packet codecs.
//!
//! Opcodes (S->C):
//! - `0x59` `VehicleInfo`: `d(object_id) d(x) d(y) d(z) d(heading)`
//! - `0x5a` `VehicleDeparture`: `d(object_id) d(move_speed) d(rotation_speed) d(dst_x) d(dst_y) d(dst_z)`
//! - `0x5b` `VehicleCheckLocation`: `d(object_id) d(x) d(y) d(z) d(heading)`
//! - `0x5c` `GetOnVehicle`: `d(char_id) d(vehicle_id) d(rel_x) d(rel_y) d(rel_z)`
//! - `0x5d` `GetOffVehicle`: `d(char_id) d(vehicle_id) d(x) d(y) d(z)`
//! - `0x71` `MoveToLocationInVehicle`: `d(char_id) d(vehicle_id) d(dst_x) d(dst_y) d(dst_z) d(orig_x) d(orig_y) d(orig_z)`
//! - `0x72` `StopMoveInVehicle`: `d(char_id) d(vehicle_id) d(x) d(y) d(z) d(heading)`
//! - `0x73` `ValidateLocationInVehicle`: `d(char_id) d(vehicle_id) d(x) d(y) d(z) d(heading)`

use crate::wire::{PacketReader, PacketWriter, WireError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VehicleInfoMsg {
    pub object_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VehicleDepartureMsg {
    pub object_id: i32,
    pub move_speed: i32,
    pub rotation_speed: i32,
    pub dst_x: i32,
    pub dst_y: i32,
    pub dst_z: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VehicleCheckLocationMsg {
    pub object_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetOnVehicleMsg {
    pub char_id: i32,
    pub vehicle_id: i32,
    pub rel_x: i32,
    pub rel_y: i32,
    pub rel_z: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetOffVehicleMsg {
    pub char_id: i32,
    pub vehicle_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveToLocationInVehicleMsg {
    pub char_id: i32,
    pub vehicle_id: i32,
    pub dst_x: i32,
    pub dst_y: i32,
    pub dst_z: i32,
    pub orig_x: i32,
    pub orig_y: i32,
    pub orig_z: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopMoveInVehicleMsg {
    pub char_id: i32,
    pub vehicle_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidateLocationInVehicleMsg {
    pub char_id: i32,
    pub vehicle_id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub heading: i32,
}

fn expect_opcode(buf: &[u8], expected: u8) -> Result<PacketReader<'_>, WireError> {
    let r = PacketReader::new(buf);
    match r.opcode() {
        Some(op) if op == expected => Ok(r),
        _ => Err(WireError::UnexpectedEof { offset: 0, needed: 1 }),
    }
}

pub fn encode_vehicle_info(object_id: i32, x: i32, y: i32, z: i32, heading: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x59, 24);
    w.write_d(object_id)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_d(heading);
    w.finish(true)
}

pub fn decode_vehicle_info(buf: &[u8]) -> Result<VehicleInfoMsg, WireError> {
    let mut r = expect_opcode(buf, 0x59)?;
    Ok(VehicleInfoMsg {
        object_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        heading: r.read_d()?,
    })
}

pub fn encode_vehicle_departure(
    object_id: i32,
    move_speed: i32,
    rotation_speed: i32,
    dst_x: i32,
    dst_y: i32,
    dst_z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x5a, 28);
    w.write_d(object_id)
        .write_d(move_speed)
        .write_d(rotation_speed)
        .write_d(dst_x)
        .write_d(dst_y)
        .write_d(dst_z);
    w.finish(true)
}

pub fn decode_vehicle_departure(buf: &[u8]) -> Result<VehicleDepartureMsg, WireError> {
    let mut r = expect_opcode(buf, 0x5a)?;
    Ok(VehicleDepartureMsg {
        object_id: r.read_d()?,
        move_speed: r.read_d()?,
        rotation_speed: r.read_d()?,
        dst_x: r.read_d()?,
        dst_y: r.read_d()?,
        dst_z: r.read_d()?,
    })
}

pub fn encode_vehicle_check_location(
    object_id: i32,
    x: i32,
    y: i32,
    z: i32,
    heading: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x5b, 24);
    w.write_d(object_id)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_d(heading);
    w.finish(true)
}

pub fn decode_vehicle_check_location(buf: &[u8]) -> Result<VehicleCheckLocationMsg, WireError> {
    let mut r = expect_opcode(buf, 0x5b)?;
    Ok(VehicleCheckLocationMsg {
        object_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        heading: r.read_d()?,
    })
}

pub fn encode_get_on_vehicle(
    char_id: i32,
    vehicle_id: i32,
    rel_x: i32,
    rel_y: i32,
    rel_z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x5c, 24);
    w.write_d(char_id)
        .write_d(vehicle_id)
        .write_d(rel_x)
        .write_d(rel_y)
        .write_d(rel_z);
    w.finish(true)
}

pub fn decode_get_on_vehicle(buf: &[u8]) -> Result<GetOnVehicleMsg, WireError> {
    let mut r = expect_opcode(buf, 0x5c)?;
    Ok(GetOnVehicleMsg {
        char_id: r.read_d()?,
        vehicle_id: r.read_d()?,
        rel_x: r.read_d()?,
        rel_y: r.read_d()?,
        rel_z: r.read_d()?,
    })
}

pub fn encode_get_off_vehicle(
    char_id: i32,
    vehicle_id: i32,
    x: i32,
    y: i32,
    z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x5d, 24);
    w.write_d(char_id)
        .write_d(vehicle_id)
        .write_d(x)
        .write_d(y)
        .write_d(z);
    w.finish(true)
}

pub fn decode_get_off_vehicle(buf: &[u8]) -> Result<GetOffVehicleMsg, WireError> {
    let mut r = expect_opcode(buf, 0x5d)?;
    Ok(GetOffVehicleMsg {
        char_id: r.read_d()?,
        vehicle_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn encode_move_to_location_in_vehicle(
    char_id: i32,
    vehicle_id: i32,
    dst_x: i32,
    dst_y: i32,
    dst_z: i32,
    orig_x: i32,
    orig_y: i32,
    orig_z: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x71, 36);
    w.write_d(char_id)
        .write_d(vehicle_id)
        .write_d(dst_x)
        .write_d(dst_y)
        .write_d(dst_z)
        .write_d(orig_x)
        .write_d(orig_y)
        .write_d(orig_z);
    w.finish(true)
}

pub fn decode_move_to_location_in_vehicle(
    buf: &[u8],
) -> Result<MoveToLocationInVehicleMsg, WireError> {
    let mut r = expect_opcode(buf, 0x71)?;
    Ok(MoveToLocationInVehicleMsg {
        char_id: r.read_d()?,
        vehicle_id: r.read_d()?,
        dst_x: r.read_d()?,
        dst_y: r.read_d()?,
        dst_z: r.read_d()?,
        orig_x: r.read_d()?,
        orig_y: r.read_d()?,
        orig_z: r.read_d()?,
    })
}

pub fn encode_stop_move_in_vehicle(
    char_id: i32,
    vehicle_id: i32,
    x: i32,
    y: i32,
    z: i32,
    heading: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x72, 28);
    w.write_d(char_id)
        .write_d(vehicle_id)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_d(heading);
    w.finish(true)
}

pub fn decode_stop_move_in_vehicle(buf: &[u8]) -> Result<StopMoveInVehicleMsg, WireError> {
    let mut r = expect_opcode(buf, 0x72)?;
    Ok(StopMoveInVehicleMsg {
        char_id: r.read_d()?,
        vehicle_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        heading: r.read_d()?,
    })
}

pub fn encode_validate_location_in_vehicle(
    char_id: i32,
    vehicle_id: i32,
    x: i32,
    y: i32,
    z: i32,
    heading: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x73, 28);
    w.write_d(char_id)
        .write_d(vehicle_id)
        .write_d(x)
        .write_d(y)
        .write_d(z)
        .write_d(heading);
    w.finish(true)
}

pub fn decode_validate_location_in_vehicle(
    buf: &[u8],
) -> Result<ValidateLocationInVehicleMsg, WireError> {
    let mut r = expect_opcode(buf, 0x73)?;
    Ok(ValidateLocationInVehicleMsg {
        char_id: r.read_d()?,
        vehicle_id: r.read_d()?,
        x: r.read_d()?,
        y: r.read_d()?,
        z: r.read_d()?,
        heading: r.read_d()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vehicle_packets_roundtrip_and_reject_wrong_opcode_or_truncated() {
        let info = encode_vehicle_info(600_001, -96_622, 261_660, -3_610, 16_384);
        assert_eq!(
            decode_vehicle_info(&info).unwrap(),
            VehicleInfoMsg {
                object_id: 600_001,
                x: -96_622,
                y: 261_660,
                z: -3_610,
                heading: 16_384,
            }
        );
        assert!(decode_vehicle_info(&[0x5a, 0, 0, 0, 0]).is_err());
        assert!(decode_vehicle_info(&info[..10]).is_err());

        let dep = encode_vehicle_departure(600_001, 350, 800, -113_580, 260_000, -3_610);
        assert_eq!(
            decode_vehicle_departure(&dep).unwrap(),
            VehicleDepartureMsg {
                object_id: 600_001,
                move_speed: 350,
                rotation_speed: 800,
                dst_x: -113_580,
                dst_y: 260_000,
                dst_z: -3_610,
            }
        );

        let chk = encode_vehicle_check_location(600_001, -100_000, 255_000, -3_610, 32_768);
        assert_eq!(
            decode_vehicle_check_location(&chk).unwrap(),
            VehicleCheckLocationMsg {
                object_id: 600_001,
                x: -100_000,
                y: 255_000,
                z: -3_610,
                heading: 32_768,
            }
        );

        let on = encode_get_on_vehicle(2_000_001, 600_001, 12, -34, 5);
        assert_eq!(
            decode_get_on_vehicle(&on).unwrap(),
            GetOnVehicleMsg {
                char_id: 2_000_001,
                vehicle_id: 600_001,
                rel_x: 12,
                rel_y: -34,
                rel_z: 5,
            }
        );

        let off = encode_get_off_vehicle(2_000_001, 600_001, -95_000, 150_576, -3_610);
        assert_eq!(
            decode_get_off_vehicle(&off).unwrap(),
            GetOffVehicleMsg {
                char_id: 2_000_001,
                vehicle_id: 600_001,
                x: -95_000,
                y: 150_576,
                z: -3_610,
            }
        );

        let mv = encode_move_to_location_in_vehicle(2_000_001, 600_001, 50, -60, 0, 10, -20, 0);
        assert_eq!(
            decode_move_to_location_in_vehicle(&mv).unwrap(),
            MoveToLocationInVehicleMsg {
                char_id: 2_000_001,
                vehicle_id: 600_001,
                dst_x: 50,
                dst_y: -60,
                dst_z: 0,
                orig_x: 10,
                orig_y: -20,
                orig_z: 0,
            }
        );

        let st = encode_stop_move_in_vehicle(2_000_001, 600_001, 50, -60, 0, 1234);
        assert_eq!(
            decode_stop_move_in_vehicle(&st).unwrap(),
            StopMoveInVehicleMsg {
                char_id: 2_000_001,
                vehicle_id: 600_001,
                x: 50,
                y: -60,
                z: 0,
                heading: 1234,
            }
        );

        let val = encode_validate_location_in_vehicle(2_000_001, 600_001, 50, -60, 0, 1234);
        assert_eq!(
            decode_validate_location_in_vehicle(&val).unwrap(),
            ValidateLocationInVehicleMsg {
                char_id: 2_000_001,
                vehicle_id: 600_001,
                x: 50,
                y: -60,
                z: 0,
                heading: 1234,
            }
        );
    }
}
