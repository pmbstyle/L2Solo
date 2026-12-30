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
    w.write_c(error_code.clamp(0, i32::from(u8::MAX)) as u8);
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
    w.write_c(error_code.clamp(0, i32::from(u8::MAX)) as u8);
    w.finish(true)
}

pub fn encode_game_success(key1: i32, key2: i32, server_id: u8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(0x07, 16);
    w.write_d(key1).write_d(key2).write_c(server_id);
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
        let lf = encode_login_fail(2);
        assert_eq!(&lf[0..5], &[0x01, 2, 0, 0, 0]);
        assert_eq!(lf.len(), 8);
        let gf = encode_game_fail(1);
        assert_eq!(&gf[0..5], &[0x06, 1, 0, 0, 0]);
        assert_eq!(gf.len(), 8);
        let gs = encode_game_success(10, 20, 7);
        assert_eq!(gs[0], 0x07);
        assert_eq!(gs.len(), 16);
        assert_eq!(i32::from_le_bytes([gs[1], gs[2], gs[3], gs[4]]), 10);
        assert_eq!(i32::from_le_bytes([gs[5], gs[6], gs[7], gs[8]]), 20);
        assert_eq!(gs[9], 7);
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(8)]
    fn decode_auth_gg_request_bounds_and_exact() {
        let buf: [u8; 24] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());

        let res = decode_auth_gg_request(&buf[..len]);
        if len < 21 {
            assert!(matches!(res, Err(WireError::UnexpectedEof { .. })));
            kani::cover!(true, "auth_gg truncated rejected");
        } else {
            let expected = i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]);
            assert_eq!(res, Ok(AuthGgRequest { session_id: expected }));
            kani::cover!(len == 21, "auth_gg exact length accepted");
            kani::cover!(len > 21, "auth_gg trailing bytes accepted");
        }
    }

    #[kani::proof]
    #[kani::unwind(130)]
    fn decode_auth_login_request_bounds_and_exact() {
        let buf: [u8; 136] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());

        let res = decode_auth_login_request(&buf[..len]);
        if len < 129 {
            let expected_offset = usize::from(len != 0);
            assert_eq!(
                res,
                Err(WireError::UnexpectedEof {
                    offset: expected_offset,
                    needed: 128,
                })
            );
            kani::cover!(len == 0, "auth_login empty rejected");
            kani::cover!(len == 128, "auth_login short rsa block rejected");
        } else if len < 133 {
            assert_eq!(
                res,
                Err(WireError::UnexpectedEof {
                    offset: 129,
                    needed: 4,
                })
            );
            kani::cover!(true, "auth_login short session_id rejected");
        } else {
            let req = res.expect("valid auth_login length must decode");
            assert_eq!(req.rsa_block[..], buf[1..129]);
            assert_eq!(
                req.session_id,
                i32::from_le_bytes([buf[129], buf[130], buf[131], buf[132]])
            );
            kani::cover!(len == 133, "auth_login exact length accepted");
            kani::cover!(len > 133, "auth_login trailing bytes accepted");
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn decode_server_list_and_game_login_requests() {
        let buf: [u8; 16] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= buf.len());
        let slice = &buf[..len];

        let sl = decode_server_list_request(slice);
        if len < 9 {
            assert!(matches!(sl, Err(WireError::UnexpectedEof { .. })));
            kani::cover!(true, "server_list truncated");
        } else {
            assert_eq!(
                sl,
                Ok(ServerListRequest {
                    key1: i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]),
                    key2: i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]),
                })
            );
            kani::cover!(len == 9, "server_list exact");
        }

        let gl = decode_game_login_request(slice);
        if len < 10 {
            assert!(matches!(gl, Err(WireError::UnexpectedEof { .. })));
            kani::cover!(true, "game_login truncated");
        } else {
            assert_eq!(
                gl,
                Ok(GameLoginRequest {
                    key1: i32::from_le_bytes([buf[1], buf[2], buf[3], buf[4]]),
                    key2: i32::from_le_bytes([buf[5], buf[6], buf[7], buf[8]]),
                    server_id: buf[9],
                })
            );
            kani::cover!(len == 10, "game_login exact");
        }
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_init_ls_contract() {
        let session_id: i32 = kani::any();
        let protocol: i32 = kani::any();
        let mod_buf: [u8; 4] = kani::any();
        let init = encode_init_ls(session_id, protocol, &mod_buf);
        assert_eq!(init[0], 0x00);
        assert_eq!(init.len(), 16);
        assert_eq!(init.len() % 4, 0);
        assert_eq!(i32::from_le_bytes([init[1], init[2], init[3], init[4]]), session_id);
        assert_eq!(i32::from_le_bytes([init[5], init[6], init[7], init[8]]), protocol);
        assert_eq!(&init[9..13], &mod_buf);
        assert_eq!(&init[13..16], &[0, 0, 0]);
        kani::cover!(session_id != 0 && protocol != 0, "init_ls non-zero header");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_login_fail_contract() {
        let error_code: i32 = kani::any();
        let lf = encode_login_fail(error_code);
        assert_eq!(lf[0], 0x01);
        assert_eq!(lf.len(), 8);
        assert_eq!(lf.len() % 8, 0);
        assert_eq!(lf[1], error_code.clamp(0, i32::from(u8::MAX)) as u8);
        assert_eq!(&lf[2..5], &[0, 0, 0]);
        kani::cover!(error_code != 0, "login_fail non-zero error");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_login_success_contract() {
        let key1: i32 = kani::any();
        let key2: i32 = kani::any();
        let ls = encode_login_success(key1, key2);
        assert_eq!(ls[0], 0x03);
        assert_eq!(ls.len(), 40);
        assert_eq!(ls.len() % 8, 0);
        assert_eq!(i32::from_le_bytes([ls[1], ls[2], ls[3], ls[4]]), key1);
        assert_eq!(i32::from_le_bytes([ls[5], ls[6], ls[7], ls[8]]), key2);
        assert_eq!(i32::from_le_bytes([ls[17], ls[18], ls[19], ls[20]]), 0x03EA);
        assert_eq!(i32::from_le_bytes([ls[29], ls[30], ls[31], ls[32]]), 0x02);
        kani::cover!(key1 != key2, "login_success distinct keys");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_server_list_contract() {
        let server_id: u8 = kani::any();
        let ip: [u8; 4] = kani::any();
        let port: i32 = kani::any();
        let pvp: u8 = kani::any();
        let max_online: i16 = kani::any();
        let sl = encode_server_list(server_id, ip, port, pvp, max_online);
        assert_eq!(sl[0], 0x04);
        assert_eq!(sl.len(), 32);
        assert_eq!(sl.len() % 8, 0);
        assert_eq!(sl[1], 0x01);
        assert_eq!(sl[2], 0x00);
        assert_eq!(sl[3], server_id);
        assert_eq!(&sl[4..8], &ip);
        assert_eq!(i32::from_le_bytes([sl[8], sl[9], sl[10], sl[11]]), port);
        assert_eq!(sl[13], pvp);
        assert_eq!(i16::from_le_bytes([sl[16], sl[17]]), max_online);
        assert_eq!(sl[18], 0x01);
        kani::cover!(pvp == 1 && max_online > 0, "server_list pvp server");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_game_fail_contract() {
        let error_code: i32 = kani::any();
        let gf = encode_game_fail(error_code);
        assert_eq!(gf[0], 0x06);
        assert_eq!(gf.len(), 8);
        assert_eq!(gf.len() % 8, 0);
        assert_eq!(gf[1], error_code.clamp(0, i32::from(u8::MAX)) as u8);
        assert_eq!(&gf[2..5], &[0, 0, 0]);
        kani::cover!(error_code != 0, "game_fail non-zero error");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_game_success_contract() {
        let key1: i32 = kani::any();
        let key2: i32 = kani::any();
        let server_id: u8 = kani::any();
        let gs = encode_game_success(key1, key2, server_id);
        assert_eq!(gs[0], 0x07);
        assert_eq!(gs.len(), 16);
        assert_eq!(gs.len() % 8, 0);
        assert_eq!(i32::from_le_bytes([gs[1], gs[2], gs[3], gs[4]]), key1);
        assert_eq!(i32::from_le_bytes([gs[5], gs[6], gs[7], gs[8]]), key2);
        assert_eq!(gs[9], server_id);
        kani::cover!(key1 != key2, "game_success distinct keys");
    }

    #[kani::proof]
    #[kani::unwind(12)]
    fn encode_auth_gg_contract() {
        let session_id: i32 = kani::any();
        let agg = encode_auth_gg(session_id);
        assert_eq!(agg[0], 0x0b);
        assert_eq!(agg.len(), 16);
        assert_eq!(agg.len() % 8, 0);
        assert_eq!(i32::from_le_bytes([agg[1], agg[2], agg[3], agg[4]]), session_id);
        kani::cover!(session_id != 0, "auth_gg non-zero session");
    }
}
