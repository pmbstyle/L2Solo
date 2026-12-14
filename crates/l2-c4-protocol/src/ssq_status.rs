//! Lineage 2 Chronicle 4 Seven Signs `SSQStatus` (0xF5) pages 2, 3, and 4 encoders.

use crate::wire::PacketWriter;

/// Encodes `SSQStatus` (0xF5) page 2 (Festival of Darkness high-score records).
///
/// Layout:
/// - `page = 2` (u8), `period` (u8), `1` (u16), `5` (u8)
/// - For each of the 5 grade brackets `i in 0..5`:
///   - `i + 1` (u8), `points[i]` (i32)
///   - For Dusk (`slot = i * 2`) then Dawn (`slot = i * 2 + 1`):
///     - `scores[slot]` (i32), `name_counts[slot]` (u8), followed by `name_counts[slot]` UCS-2 names.
pub fn encode_ssq_status_page2(
    period: u8,
    points: &[i32; 5],
    scores: &[i32; 10],
    name_counts: &[u8; 10],
    names: &[&str],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf5, 256);
    w.write_c(2).write_c(period).write_h(1).write_c(5);
    let mut name_cursor = 0usize;
    for (i, &pts) in points.iter().enumerate() {
        w.write_c((i + 1) as u8).write_d(pts);
        for side in 0..2 {
            let slot = i * 2 + side;
            let count = usize::from(name_counts[slot]);
            let avail = names.len().saturating_sub(name_cursor).min(count);
            w.write_d(scores[slot]).write_c(avail as u8);
            for &name in &names[name_cursor..name_cursor + avail] {
                w.write_s(name);
            }
            name_cursor += avail;
        }
    }
    w.finish(true)
}

/// Encodes `SSQStatus` (0xF5) page 3 (Seal Status — 3 seals with Dusk/Dawn percentages).
pub fn encode_ssq_status_page3(
    period: u8,
    owners: [u8; 3],
    dusk_pct: [u8; 3],
    dawn_pct: [u8; 3],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf5, 32);
    w.write_c(3)
        .write_c(period)
        .write_c(10)
        .write_c(35)
        .write_c(3);
    for i in 0..3 {
        w.write_c((i + 1) as u8)
            .write_c(owners[i])
            .write_c(dusk_pct[i])
            .write_c(dawn_pct[i]);
    }
    w.finish(true)
}

/// Encodes `SSQStatus` (0xF5) page 4 (or any non-1/2/3 page: Seven Signs outcome & seal messages).
pub fn encode_ssq_status_page4(
    page: u8,
    period: u8,
    outcome_winner: u8,
    seal_owners: [u8; 3],
    seal_messages: [u16; 3],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0xf5, 40);
    w.write_c(page)
        .write_c(period)
        .write_c(outcome_winner)
        .write_c(3);
    for i in 0..3 {
        w.write_c((i + 1) as u8)
            .write_c(seal_owners[i])
            .write_h_u16(seal_messages[i])
            .write_h(0);
    }
    w.finish(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::PacketReader;

    #[test]
    fn ssq_status_pages_2_3_4_roundtrip() {
        let p2 = encode_ssq_status_page2(
            1,
            &[100, 200, 300, 400, 500],
            &[10, 20, 0, 0, 0, 0, 0, 0, 0, 0],
            &[2, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            &["HeroA", "HeroB", "DawnLeader"],
        );
        let mut r2 = PacketReader::new(&p2);
        assert_eq!(r2.opcode(), Some(0xf5));
        assert_eq!(r2.read_c().unwrap(), 2);
        assert_eq!(r2.read_c().unwrap(), 1);
        assert_eq!(r2.read_h().unwrap(), 1);
        assert_eq!(r2.read_c().unwrap(), 5);
        assert_eq!(r2.read_c().unwrap(), 1);
        assert_eq!(r2.read_d().unwrap(), 100);
        assert_eq!(r2.read_d().unwrap(), 10);
        assert_eq!(r2.read_c().unwrap(), 2);
        assert_eq!(r2.read_s().unwrap(), "HeroA");
        assert_eq!(r2.read_s().unwrap(), "HeroB");
        assert_eq!(r2.read_d().unwrap(), 20);
        assert_eq!(r2.read_c().unwrap(), 1);
        assert_eq!(r2.read_s().unwrap(), "DawnLeader");

        let p3 = encode_ssq_status_page3(2, [1, 2, 0], [45, 30, 50], [55, 70, 50]);
        let mut r3 = PacketReader::new(&p3);
        assert_eq!(r3.opcode(), Some(0xf5));
        assert_eq!(r3.read_c().unwrap(), 3);
        assert_eq!(r3.read_c().unwrap(), 2);
        assert_eq!(r3.read_c().unwrap(), 10);
        assert_eq!(r3.read_c().unwrap(), 35);
        assert_eq!(r3.read_c().unwrap(), 3);
        assert_eq!(r3.read_c().unwrap(), 1);
        assert_eq!(r3.read_c().unwrap(), 1);
        assert_eq!(r3.read_c().unwrap(), 45);
        assert_eq!(r3.read_c().unwrap(), 55);

        let p4 = encode_ssq_status_page4(4, 3, 2, [2, 2, 1], [1289, 1290, 1291]);
        let mut r4 = PacketReader::new(&p4);
        assert_eq!(r4.opcode(), Some(0xf5));
        assert_eq!(r4.read_c().unwrap(), 4);
        assert_eq!(r4.read_c().unwrap(), 3);
        assert_eq!(r4.read_c().unwrap(), 2);
        assert_eq!(r4.read_c().unwrap(), 3);
        assert_eq!(r4.read_c().unwrap(), 1);
        assert_eq!(r4.read_c().unwrap(), 2);
        assert_eq!(r4.read_h().unwrap(), 1289);
        assert_eq!(r4.read_h().unwrap(), 0);
    }
}
