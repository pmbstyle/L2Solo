//! Lineage 2 Chronicle 4 AuthenticationServer response encoders and request decoders.

use crate::wire::{PacketReader, PacketWriter, WireError};

// --- AuthenticationServer Responses ---

pub fn encode_init_ls(session_id: i32, protocol: i32, scrambled_mod: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x00, 16 + scrambled_mod.len());
    w.write_d(session_id)
        .write_d(protocol)
        .write_b(scrambled_mod);
    w.finish(false)
}

pub fn encode_login_fail(error_code: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x01, 16);
    w.write_d(error_code);
    w.finish(true)
}

pub fn encode_login_success(key1: i32, key2: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x03, 40);
    w.write_d(key1)
        .write_d(key2)
        .write_d(0)
        .write_d(0)
        .write_d(0x0000_03EA)
        .write_d(0)
        .write_d(0)
        .write_d(0x02);
    w.finish(true)
}

pub fn encode_server_list(
    server_id: u8,
    ip: [u8; 4],
    port: i32,
    pvp: u8,
    max_online: i16,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x04, 32);
    w.write_c(0x01)
        .write_c(0x00)
        .write_c(server_id)
        .write_c(ip[0])
        .write_c(ip[1])
        .write_c(ip[2])
        .write_c(ip[3])
        .write_d(port)
        .write_c(0x00)
        .write_c(pvp)
        .write_h(0x00)
        .write_h(max_online)
        .write_c(0x01)
        .write_d(0x00)
        .write_c(0x00);
    w.finish(true)
}

pub fn encode_game_fail(error_code: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x06, 16);
    w.write_d(error_code);
    w.finish(true)
}

pub fn encode_game_success(key1: i32, key2: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x07, 16);
    w.write_d(key1).write_d(key2);
    w.finish(true)
}

pub fn encode_auth_gg(session_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x0b, 16);
    w.write_d(session_id);
    w.finish(true)
}

// --- AuthenticationServer Requests ---

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthGgRequest {
    pub session_id: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthLoginRequest {
    pub rsa_block: [u8; 128],
    pub session_id: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerListRequest {
    pub key1: i32,
    pub key2: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLoginRequest {
    pub key1: i32,
    pub key2: i32,
    pub server_id: u8,
}

pub fn decode_auth_gg_request(buf: &[u8]) -> Result<AuthGgRequest, WireError> {
    let mut r = PacketReader::new(buf);
    let session_id = r.read_d()?;
    let _ = r.read_d()?;
    let _ = r.read_d()?;
    let _ = r.read_d()?;
    let _ = r.read_d()?;
    Ok(AuthGgRequest { session_id })
}

pub fn decode_auth_login_request(buf: &[u8]) -> Result<AuthLoginRequest, WireError> {
    let mut r = PacketReader::new(buf);
    let block = r.read_b(128)?;
    let mut rsa_block = [0u8; 128];
    rsa_block.copy_from_slice(block);
    let session_id = r.read_d()?;
    Ok(AuthLoginRequest {
        rsa_block,
        session_id,
    })
}

pub fn decode_server_list_request(buf: &[u8]) -> Result<ServerListRequest, WireError> {
    let mut r = PacketReader::new(buf);
    let key1 = r.read_d()?;
    let key2 = r.read_d()?;
    Ok(ServerListRequest { key1, key2 })
}

pub fn decode_game_login_request(buf: &[u8]) -> Result<GameLoginRequest, WireError> {
    let mut r = PacketReader::new(buf);
    let key1 = r.read_d()?;
    let key2 = r.read_d()?;
    let server_id = r.read_c()?;
    Ok(GameLoginRequest {
        key1,
        key2,
        server_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_responses_match_exact_l2_lengths_and_opcodes() {
        let init = encode_init_ls(0x1122_3344, 0x0000_C621, &[0x55; 128]);
        assert_eq!(init.len(), 140);
        assert_eq!(init[0], 0x00);

        let ls = encode_login_success(100, 200);
        assert_eq!(ls.len(), 40);
        assert_eq!(ls[0], 0x03);
        assert_eq!(i32::from_le_bytes([ls[17], ls[18], ls[19], ls[20]]), 0x03EA);
        assert_eq!(i32::from_le_bytes([ls[29], ls[30], ls[31], ls[32]]), 2);

        let sl = encode_server_list(1, [127, 0, 0, 1], 7777, 1, 200);
        assert_eq!(sl[0], 0x04);
        assert_eq!(sl[1], 1);
        assert_eq!(sl[2], 0);
        assert_eq!(sl[3], 1);
        assert_eq!(&sl[4..8], &[127, 0, 0, 1]);
        assert_eq!(i32::from_le_bytes([sl[8], sl[9], sl[10], sl[11]]), 7777);
        assert_eq!(sl.len() % 8, 0);

        assert_eq!(encode_auth_gg(9)[0], 0x0b);
        assert_eq!(encode_login_fail(2)[0], 0x01);
        assert_eq!(encode_game_fail(1)[0], 0x06);
        assert_eq!(encode_game_success(10, 20)[0], 0x07);
    }
}
