//! C4 Castle Manor extended server packets (`0xfe:0x1f` / `0xfe:0x20`).
//!
//! Uses 32-bit `d` fields matching Lineage 2 Chronicle 4 (protocol 656).
//! Reward-slot counts emit `c(1)` for both slot 1 and slot 2 in C4 protocol 656.

use crate::wire::PacketWriter;

/// Extended sub-opcode for `ExShowSeedSetting` (`0xfe:0x1f`).
pub const EX_SHOW_SEED_SETTING_SUB_OP: u16 = 0x001f;
/// Extended sub-opcode for `ExShowCropSetting` (`0xfe:0x20`).
pub const EX_SHOW_CROP_SETTING_SUB_OP: u16 = 0x0020;

/// One seed entry in C4 `ExShowSeedSetting` (`0xfe:0x1f`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeedSettingEntry {
    pub seed_id: i32,
    pub level: i32,
    pub reward1_id: i32,
    pub reward2_id: i32,
    pub sales_limit: i32,
    pub base_price: i32,
    pub min_price: i32,
    pub max_price: i32,
    pub today_sales: i32,
    pub today_price: i32,
    pub next_sales: i32,
    pub next_price: i32,
}

/// One crop entry in C4 `ExShowCropSetting` (`0xfe:0x20`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CropSettingEntry {
    pub crop_id: i32,
    pub level: i32,
    pub reward1_id: i32,
    pub reward2_id: i32,
    pub buy_limit: i32,
    pub base_price: i32,
    pub min_price: i32,
    pub max_price: i32,
    pub today_buy: i32,
    pub today_price: i32,
    pub today_reward_type: u8,
    pub next_buy: i32,
    pub next_price: i32,
    pub next_reward_type: u8,
}

/// Encodes C4 `ExShowSeedSetting` (`0xfe`, LE `u16` `0x001f`).
pub fn encode_ex_show_seed_setting(manor_id: i32, entries: &[SeedSettingEntry]) -> Vec<u8> {
    let count = entries.len().min(i32::MAX as usize);
    let mut w = PacketWriter::with_capacity(0xfe, 12 + count * 50);
    w.write_h(EX_SHOW_SEED_SETTING_SUB_OP as i16);
    w.write_d(manor_id);
    w.write_d(count as i32);
    for e in entries.iter().take(count) {
        w.write_d(e.seed_id);
        w.write_d(e.level);
        w.write_c(1);
        w.write_d(e.reward1_id);
        w.write_c(1);
        w.write_d(e.reward2_id);
        w.write_d(e.sales_limit);
        w.write_d(e.base_price);
        w.write_d(e.min_price);
        w.write_d(e.max_price);
        w.write_d(e.today_sales);
        w.write_d(e.today_price);
        w.write_d(e.next_sales);
        w.write_d(e.next_price);
    }
    w.finish(true)
}

/// Encodes C4 `ExShowCropSetting` (`0xfe`, LE `u16` `0x0020`).
pub fn encode_ex_show_crop_setting(manor_id: i32, entries: &[CropSettingEntry]) -> Vec<u8> {
    let count = entries.len().min(i32::MAX as usize);
    let mut w = PacketWriter::with_capacity(0xfe, 12 + count * 52);
    w.write_h(EX_SHOW_CROP_SETTING_SUB_OP as i16);
    w.write_d(manor_id);
    w.write_d(count as i32);
    for e in entries.iter().take(count) {
        w.write_d(e.crop_id);
        w.write_d(e.level);
        w.write_c(1);
        w.write_d(e.reward1_id);
        w.write_c(1);
        w.write_d(e.reward2_id);
        w.write_d(e.buy_limit);
        w.write_d(e.base_price);
        w.write_d(e.min_price);
        w.write_d(e.max_price);
        w.write_d(e.today_buy);
        w.write_d(e.today_price);
        w.write_c(e.today_reward_type);
        w.write_d(e.next_buy);
        w.write_d(e.next_price);
        w.write_c(e.next_reward_type);
    }
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn encodes_seed_and_crop_setting_roundtrip() {
        let s_pkt = encode_ex_show_seed_setting(
            7,
            &[SeedSettingEntry {
                seed_id: 5016,
                level: 10,
                reward1_id: 1864,
                reward2_id: 1878,
                sales_limit: 8100,
                base_price: 5,
                min_price: 3,
                max_price: 50,
                today_sales: 100,
                today_price: 10,
                next_sales: 200,
                next_price: 12,
            }],
        );
        let mut r = PacketReader::new(&s_pkt);
        assert_eq!(r.opcode(), Some(0xfe));
        assert_eq!(r.read_h(), Ok(0x001f));
        assert_eq!(r.read_d(), Ok(7));
        assert_eq!(r.read_d(), Ok(1));
        assert_eq!(r.read_d(), Ok(5016));
        assert_eq!(r.read_d(), Ok(10));
        assert_eq!(r.read_c(), Ok(1));
        assert_eq!(r.read_d(), Ok(1864));
        assert_eq!(r.read_c(), Ok(1));
        assert_eq!(r.read_d(), Ok(1878));
        assert_eq!(r.read_d(), Ok(8100));
        assert_eq!(r.read_d(), Ok(5));
        assert_eq!(r.read_d(), Ok(3));
        assert_eq!(r.read_d(), Ok(50));
        assert_eq!(r.read_d(), Ok(100));
        assert_eq!(r.read_d(), Ok(10));
        assert_eq!(r.read_d(), Ok(200));
        assert_eq!(r.read_d(), Ok(12));
        // PacketWriter::finish(true): 61 -> 64 (align 4) -> 72 (checksum + 8-byte align).
        assert_eq!(r.remaining(), 11);
        assert!(s_pkt[s_pkt.len() - 11..].iter().all(|&b| b == 0));

        let c_pkt = encode_ex_show_crop_setting(
            7,
            &[CropSettingEntry {
                crop_id: 5073,
                level: 10,
                reward1_id: 1864,
                reward2_id: 1878,
                buy_limit: 9000,
                base_price: 50,
                min_price: 30,
                max_price: 500,
                today_buy: 50,
                today_price: 60,
                today_reward_type: 1,
                next_buy: 80,
                next_price: 70,
                next_reward_type: 2,
            }],
        );
        let mut cr = PacketReader::new(&c_pkt);
        assert_eq!(cr.opcode(), Some(0xfe));
        assert_eq!(cr.read_h(), Ok(0x0020));
        assert_eq!(cr.read_d(), Ok(7));
        assert_eq!(cr.read_d(), Ok(1));
        assert_eq!(cr.read_d(), Ok(5073));
        assert_eq!(cr.read_d(), Ok(10));
        assert_eq!(cr.read_c(), Ok(1));
        assert_eq!(cr.read_d(), Ok(1864));
        assert_eq!(cr.read_c(), Ok(1));
        assert_eq!(cr.read_d(), Ok(1878));
        assert_eq!(cr.read_d(), Ok(9000));
        assert_eq!(cr.read_d(), Ok(50));
        assert_eq!(cr.read_d(), Ok(30));
        assert_eq!(cr.read_d(), Ok(500));
        assert_eq!(cr.read_d(), Ok(50));
        assert_eq!(cr.read_d(), Ok(60));
        assert_eq!(cr.read_c(), Ok(1));
        assert_eq!(cr.read_d(), Ok(80));
        assert_eq!(cr.read_d(), Ok(70));
        assert_eq!(cr.read_c(), Ok(2));
        // PacketWriter::finish(true): 63 -> 64 (align 4) -> 72 (checksum + 8-byte align).
        assert_eq!(cr.remaining(), 9);
        assert!(c_pkt[c_pkt.len() - 9..].iter().all(|&b| b == 0));
    }
}
