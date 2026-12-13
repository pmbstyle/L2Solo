#![forbid(unsafe_code)]

//! Aeneas-verified core integer primitives for L2 C4 geodata decoding, step rules,
//! region/cell indexing, A* vertical admissibility, and line-of-sight clearance.
//!
//! Every function in this crate is total, panic-free, overflow-free, and called at
//! runtime by `l2-geodata-core`.

pub const MAX_LAYER_STEP: i64 = 64;
pub const SEE_OVER_HEIGHT: i64 = 64;

/// Exact L2J signed 15-bit Z height decoder (`((raw & 0xFFF0) << 16) >> 17`).
/// Output is always a multiple of 8 in `[-16384, 16376]`.
pub fn decode_cell_z(raw: u16) -> i32 {
    let hi: u32 = ((raw as u32) / 16u32) * 8u32;
    if hi >= 16384u32 {
        (hi as i32) - 32768i32
    } else {
        hi as i32
    }
}

/// Exact L2J 4-bit NSWE flag decoder (`raw & 0x000F`, always in `0..=15`).
pub fn decode_cell_nswe(raw: u16) -> u8 {
    (raw % 16u16) as u8
}

/// Exact C4 step rule (`GeodataEngine.stepTo`):
/// `(from_nswe & exit_bit) != 0 && to_nswe != 0 && to_z - from_z <= 64`.
/// Free-fall down any distance is permitted; climbing is capped at `MAX_LAYER_STEP`.
pub fn cell_step_allowed(
    from_nswe: u8,
    exit_bit: u8,
    to_nswe: u8,
    from_z: i32,
    to_z: i32,
) -> bool {
    if (from_nswe & exit_bit) == 0u8 {
        return false;
    }
    if to_nswe == 0u8 {
        return false;
    }
    let diff: i64 = (to_z as i64) - (from_z as i64);
    diff <= MAX_LAYER_STEP
}

/// Maps local region coordinates `[0, 32767]` to a valid L2J block index `< 65536`.
pub fn block_index_in_region(local_x: u32, local_y: u32) -> u32 {
    let bx: u32 = (local_x / 128u32) % 256u32;
    let by: u32 = (local_y / 128u32) % 256u32;
    bx * 256u32 + by
}

/// Maps local region coordinates `[0, 32767]` to a valid L2J cell index `< 64` within its block.
pub fn cell_in_block(local_x: u32, local_y: u32) -> u32 {
    let cx: u32 = (local_x / 16u32) % 8u32;
    let cy: u32 = (local_y / 16u32) % 8u32;
    cx * 8u32 + cy
}

/// Exact vertical A* heuristic (`Math.ceil(Math.abs(end_z - cz) / 64) * 16`).
/// Overflow-free across full `i32` range.
pub fn vertical_heuristic_units(cz: i32, end_z: i32) -> u64 {
    let diff: u64 = if end_z >= cz {
        ((end_z as i64) - (cz as i64)) as u64
    } else {
        ((cz as i64) - (end_z as i64)) as u64
    };
    let steps: u64 = (diff + 63u64) / 64u64;
    steps * 16u64
}

/// Exact line-of-sight vertical clearance (`cur_z <= ref_z + SEE_OVER_HEIGHT`).
pub fn see_over_clear(cur_z: i32, ref_z: i32) -> bool {
    let diff: i64 = (cur_z as i64) - (ref_z as i64);
    diff <= SEE_OVER_HEIGHT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_matches_js_bitshift_for_all_65536_u16() {
        for raw in 0u32..=65535u32 {
            let v = raw as u16;
            let js_val = v as i16 as i32;
            let expected_z = ((js_val & 0xFFF0) << 16) >> 17;
            let expected_nswe = (js_val & 0x000F) as u8;
            assert_eq!(decode_cell_z(v), expected_z, "z mismatch at raw={raw:#06x}");
            assert_eq!(decode_cell_nswe(v), expected_nswe, "nswe mismatch at raw={raw:#06x}");
        }
    }

    #[test]
    fn step_bounds_and_heuristics() {
        assert!(cell_step_allowed(15, 1, 15, 100, 164));
        assert!(!cell_step_allowed(15, 1, 15, 100, 165));
        assert!(cell_step_allowed(15, 1, 15, 100, -10000));
        assert!(!cell_step_allowed(15, 1, 0, 100, 100));
        assert!(!cell_step_allowed(14, 1, 15, 100, 100));
        assert!(block_index_in_region(32767, 32767) < 65536);
        assert!(cell_in_block(32767, 32767) < 64);
        assert_eq!(vertical_heuristic_units(100, 100), 0);
        assert_eq!(vertical_heuristic_units(100, 164), 16);
        assert_eq!(vertical_heuristic_units(100, 165), 32);
        assert!(see_over_clear(164, 100));
        assert!(!see_over_clear(165, 100));
    }
}
