//! Thin, stateless, `worker_threads`-safe Node-API bindings for `l2-c4-protocol`.
//! Zero global mutable state, `#![forbid(unsafe_code)]` inherited from `l2-napi`,
//! and strict boundary validation on all FFI inputs.

use l2_c4_protocol::{
    auth::{
        decode_auth_gg_request, decode_auth_login_request, decode_game_login_request,
        decode_server_list_request, encode_auth_gg, encode_game_fail, encode_game_success,
        encode_init_ls, encode_login_fail, encode_login_success, encode_server_list,
    },
    crypto::{blowfish_l2_decipher, blowfish_l2_encipher, C4XorCipher},
    game_responses::{
        encode_add_shortcut, encode_ask_for_team_up, encode_attack, encode_auto_soul_shot,
        encode_cipher_init, encode_console_text, encode_d_string, encode_dest_selected,
        encode_dice, encode_die, encode_empty, encode_ex_storage_max_count, encode_five_d,
        encode_four_d, encode_magic_skill_launched, encode_move_to_location, encode_move_to_pawn,
        encode_party_member_position, encode_play_sound, encode_pledge_crest, encode_pledge_info,
        encode_pledge_show_member_list_delete, encode_ride, encode_signs_sky, encode_single_d,
        encode_skill_cool_time, encode_skill_started, encode_spawn_item, encode_speak,
        encode_ssq_status, encode_status_update, encode_stop_rotation, encode_teleport_to_location,
        encode_three_d, encode_trade_done, encode_two_d, AttackHit, ConsoleParam, SsqStatusParams,
    },
    wire::{js_num_to_wire_i16, js_num_to_wire_i32, js_num_to_wire_u8},
};
use napi::bindgen_prelude::*;
use napi_derive::napi;

fn validate_opcode(opcode: u32) -> Result<u8> {
    u8::try_from(opcode).map_err(|_| Error::from_reason(format!("opcode {opcode} out of u8 range")))
}

// --- Blowfish-ECB (L2 LoginServer) & C4 XOR ---

#[napi]
pub fn c4_blowfish_encipher(key: Buffer, data: Buffer) -> Result<Buffer> {
    blowfish_l2_encipher(key.as_ref(), data.as_ref())
        .map(Buffer::from)
        .map_err(|e| Error::from_reason(e.to_string()))
}

#[napi]
pub fn c4_blowfish_decipher(key: Buffer, data: Buffer) -> Result<Buffer> {
    blowfish_l2_decipher(key.as_ref(), data.as_ref())
        .map(Buffer::from)
        .map_err(|e| Error::from_reason(e.to_string()))
}

#[napi]
pub struct NativeC4XorCipher {
    inner: C4XorCipher,
}

#[napi]
impl NativeC4XorCipher {
    #[napi(constructor)]
    pub fn new(key: Buffer) -> Result<Self> {
        let bytes: [u8; 8] = key
            .as_ref()
            .try_into()
            .map_err(|_| Error::from_reason("C4 XOR key must be exactly 8 bytes"))?;
        Ok(Self {
            inner: C4XorCipher::new(bytes),
        })
    }

    #[napi]
    pub fn enable(&mut self) {
        self.inner.enable();
    }

    #[napi]
    pub fn is_enabled(&self) -> bool {
        self.inner.is_enabled()
    }

    #[napi]
    pub fn encrypt_in_place(&mut self, mut data: Buffer) -> Buffer {
        self.inner.encrypt_in_place(data.as_mut());
        data
    }

    #[napi]
    pub fn decrypt_in_place(&mut self, mut data: Buffer) -> Buffer {
        self.inner.decrypt_in_place(data.as_mut());
        data
    }
}

// --- AuthenticationServer Responses ---

#[napi]
pub fn c4_auth_init_ls(session_id: f64, protocol: f64, scrambled_mod: Buffer) -> Buffer {
    Buffer::from(encode_init_ls(
        js_num_to_wire_i32(session_id),
        js_num_to_wire_i32(protocol),
        scrambled_mod.as_ref(),
    ))
}

#[napi]
pub fn c4_auth_login_fail(error_code: f64) -> Buffer {
    Buffer::from(encode_login_fail(js_num_to_wire_i32(error_code)))
}

#[napi]
pub fn c4_auth_login_success(key1: f64, key2: f64) -> Buffer {
    Buffer::from(encode_login_success(
        js_num_to_wire_i32(key1),
        js_num_to_wire_i32(key2),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_auth_server_list(
    server_id: f64,
    ip0: f64,
    ip1: f64,
    ip2: f64,
    ip3: f64,
    port: f64,
    pvp: f64,
    max_online: f64,
) -> Buffer {
    Buffer::from(encode_server_list(
        js_num_to_wire_u8(server_id),
        [
            js_num_to_wire_u8(ip0),
            js_num_to_wire_u8(ip1),
            js_num_to_wire_u8(ip2),
            js_num_to_wire_u8(ip3),
        ],
        js_num_to_wire_i32(port),
        js_num_to_wire_u8(pvp),
        js_num_to_wire_i16(max_online),
    ))
}

#[napi]
pub fn c4_auth_game_fail(error_code: f64) -> Buffer {
    Buffer::from(encode_game_fail(js_num_to_wire_i32(error_code)))
}

#[napi]
pub fn c4_auth_game_success(key1: f64, key2: f64) -> Buffer {
    Buffer::from(encode_game_success(
        js_num_to_wire_i32(key1),
        js_num_to_wire_i32(key2),
    ))
}

#[napi]
pub fn c4_auth_gg(session_id: f64) -> Buffer {
    Buffer::from(encode_auth_gg(js_num_to_wire_i32(session_id)))
}

// --- AuthenticationServer Requests ---

#[napi(object)]
pub struct DecodedAuthLogin {
    pub rsa_block: Buffer,
    pub session_id: i32,
}

#[napi(object)]
pub struct DecodedServerListReq {
    pub key1: i32,
    pub key2: i32,
}

#[napi(object)]
pub struct DecodedGameLoginReq {
    pub key1: i32,
    pub key2: i32,
    pub server_id: u32,
}

#[napi]
pub fn c4_auth_decode_gg(buf: Buffer) -> Result<i32> {
    decode_auth_gg_request(buf.as_ref())
        .map(|req| req.session_id)
        .map_err(|e| Error::from_reason(e.to_string()))
}

#[napi]
pub fn c4_auth_decode_login(buf: Buffer) -> Result<DecodedAuthLogin> {
    decode_auth_login_request(buf.as_ref())
        .map(|req| DecodedAuthLogin {
            rsa_block: Buffer::from(req.rsa_block.to_vec()),
            session_id: req.session_id,
        })
        .map_err(|e| Error::from_reason(e.to_string()))
}

#[napi]
pub fn c4_auth_decode_server_list(buf: Buffer) -> Result<DecodedServerListReq> {
    decode_server_list_request(buf.as_ref())
        .map(|req| DecodedServerListReq {
            key1: req.key1,
            key2: req.key2,
        })
        .map_err(|e| Error::from_reason(e.to_string()))
}

#[napi]
pub fn c4_auth_decode_game_login(buf: Buffer) -> Result<DecodedGameLoginReq> {
    decode_game_login_request(buf.as_ref())
        .map(|req| DecodedGameLoginReq {
            key1: req.key1,
            key2: req.key2,
            server_id: req.server_id as u32,
        })
        .map_err(|e| Error::from_reason(e.to_string()))
}

// --- GameServer Generic Fixed-Arity Response Encoders ---

#[napi]
pub fn c4_encode_empty(opcode: u32) -> Result<Buffer> {
    Ok(Buffer::from(encode_empty(validate_opcode(opcode)?)))
}

#[napi]
pub fn c4_encode_d1(opcode: u32, a: f64) -> Result<Buffer> {
    Ok(Buffer::from(encode_single_d(
        validate_opcode(opcode)?,
        js_num_to_wire_i32(a),
    )))
}

#[napi]
pub fn c4_encode_d2(opcode: u32, a: f64, b: f64) -> Result<Buffer> {
    Ok(Buffer::from(encode_two_d(
        validate_opcode(opcode)?,
        js_num_to_wire_i32(a),
        js_num_to_wire_i32(b),
    )))
}

#[napi]
pub fn c4_encode_d3(opcode: u32, a: f64, b: f64, c: f64) -> Result<Buffer> {
    Ok(Buffer::from(encode_three_d(
        validate_opcode(opcode)?,
        js_num_to_wire_i32(a),
        js_num_to_wire_i32(b),
        js_num_to_wire_i32(c),
    )))
}

#[napi]
pub fn c4_encode_d4(opcode: u32, a: f64, b: f64, c: f64, d: f64) -> Result<Buffer> {
    Ok(Buffer::from(encode_four_d(
        validate_opcode(opcode)?,
        js_num_to_wire_i32(a),
        js_num_to_wire_i32(b),
        js_num_to_wire_i32(c),
        js_num_to_wire_i32(d),
    )))
}

#[napi]
pub fn c4_encode_d5(opcode: u32, a: f64, b: f64, c: f64, d: f64, e: f64) -> Result<Buffer> {
    Ok(Buffer::from(encode_five_d(
        validate_opcode(opcode)?,
        js_num_to_wire_i32(a),
        js_num_to_wire_i32(b),
        js_num_to_wire_i32(c),
        js_num_to_wire_i32(d),
        js_num_to_wire_i32(e),
    )))
}

#[napi]
pub fn c4_encode_d_string(opcode: u32, id: f64, text: String) -> Result<Buffer> {
    Ok(Buffer::from(encode_d_string(
        validate_opcode(opcode)?,
        js_num_to_wire_i32(id),
        &text,
    )))
}

// --- GameServer Typed Response Encoders ---

#[napi]
pub fn c4_encode_add_shortcut(
    kind: f64,
    slot: f64,
    id: f64,
    level: f64,
    unknown: f64,
) -> Buffer {
    Buffer::from(encode_add_shortcut(
        js_num_to_wire_i32(kind),
        js_num_to_wire_i32(slot),
        js_num_to_wire_i32(id),
        js_num_to_wire_i32(level),
        js_num_to_wire_i32(unknown),
    ))
}

#[napi]
pub fn c4_encode_ask_for_team_up(name: String, distribution: f64) -> Buffer {
    Buffer::from(encode_ask_for_team_up(
        &name,
        js_num_to_wire_i32(distribution),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_attack(
    src_id: f64,
    dest_id: f64,
    damage: f64,
    flags: f64,
    x: f64,
    y: f64,
    z: f64,
    extra_hits: Int32Array,
) -> Result<Buffer> {
    if !extra_hits.len().is_multiple_of(3) {
        return Err(Error::from_reason(
            "extra_hits length must be a multiple of 3",
        ));
    }
    let mut hits = Vec::with_capacity(extra_hits.len() / 3);
    for triple in extra_hits.as_ref().as_chunks::<3>().0 {
        hits.push(AttackHit {
            target_id: triple[0],
            damage: triple[1],
            flags: (triple[2] & 0xff) as u8,
        });
    }
    Ok(Buffer::from(encode_attack(
        js_num_to_wire_i32(src_id),
        js_num_to_wire_i32(dest_id),
        js_num_to_wire_i32(damage),
        js_num_to_wire_u8(flags),
        js_num_to_wire_i32(x),
        js_num_to_wire_i32(y),
        js_num_to_wire_i32(z),
        &hits,
    )))
}

#[napi]
pub fn c4_encode_auto_soul_shot(self_id: f64, enabled: bool) -> Buffer {
    Buffer::from(encode_auto_soul_shot(js_num_to_wire_i32(self_id), enabled))
}

#[napi]
pub fn c4_encode_cipher_init(xor_key: Option<Buffer>) -> Result<Buffer> {
    let key = match xor_key {
        Some(buf) => buf
            .as_ref()
            .try_into()
            .map_err(|_| Error::from_reason("xor_key must be exactly 8 bytes"))?,
        None => [0u8; 8],
    };
    Ok(Buffer::from(encode_cipher_init(key)))
}

#[napi]
pub fn c4_encode_console_text(
    text_id: f64,
    kinds: Int32Array,
    values: Float64Array,
    levels: Int32Array,
    texts: Vec<String>,
) -> Result<Buffer> {
    let count = kinds.len();
    if values.len() != count || levels.len() != count {
        return Err(Error::from_reason(
            "console_text kinds, values, and levels arrays must have equal length",
        ));
    }
    let mut params = Vec::with_capacity(count);
    let mut text_idx = 0usize;
    for i in 0..count {
        let kind = kinds[i];
        if kind == 0 {
            let text = texts
                .get(text_idx)
                .ok_or_else(|| Error::from_reason("console_text missing text param entry"))?;
            text_idx += 1;
            params.push(ConsoleParam::Text(text.as_str()));
        } else if kind == 4 {
            params.push(ConsoleParam::Skill {
                id: js_num_to_wire_i32(values[i]),
                level: levels[i],
            });
        } else {
            params.push(ConsoleParam::Int {
                kind,
                value: js_num_to_wire_i32(values[i]),
            });
        }
    }
    if text_idx != texts.len() {
        return Err(Error::from_reason(
            "console_text texts length does not match count of kind==0 params",
        ));
    }
    Ok(Buffer::from(encode_console_text(
        js_num_to_wire_i32(text_id),
        &params,
    )))
}

#[napi]
pub fn c4_encode_dest_selected(id: f64, lvl_diff: f64) -> Buffer {
    Buffer::from(encode_dest_selected(
        js_num_to_wire_i32(id),
        js_num_to_wire_i16(lvl_diff),
    ))
}

#[napi]
pub fn c4_encode_dice(
    actor_id: f64,
    self_id: f64,
    number: f64,
    x: f64,
    y: f64,
    z: f64,
) -> Buffer {
    Buffer::from(encode_dice(
        js_num_to_wire_i32(actor_id),
        js_num_to_wire_i32(self_id),
        js_num_to_wire_i32(number),
        js_num_to_wire_i32(x),
        js_num_to_wire_i32(y),
        js_num_to_wire_i32(z),
    ))
}

#[napi]
pub fn c4_encode_die(
    id: f64,
    sweepable: bool,
    clan_hall: bool,
    castle: bool,
    headquarters: bool,
) -> Buffer {
    Buffer::from(encode_die(
        js_num_to_wire_i32(id),
        sweepable,
        clan_hall,
        castle,
        headquarters,
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_ex_storage_max_count(
    inventory: f64,
    warehouse: f64,
    clan_warehouse: f64,
    private_sell: f64,
    private_buy: f64,
    dwarf_recipe: f64,
    common_recipe: f64,
) -> Buffer {
    Buffer::from(encode_ex_storage_max_count(
        js_num_to_wire_i32(inventory),
        js_num_to_wire_i32(warehouse),
        js_num_to_wire_i32(clan_warehouse),
        js_num_to_wire_i32(private_sell),
        js_num_to_wire_i32(private_buy),
        js_num_to_wire_i32(dwarf_recipe),
        js_num_to_wire_i32(common_recipe),
    ))
}

#[napi]
pub fn c4_encode_magic_skill_launched(
    actor_id: f64,
    skill_id: f64,
    level: f64,
    target_ids: Int32Array,
) -> Buffer {
    Buffer::from(encode_magic_skill_launched(
        js_num_to_wire_i32(actor_id),
        js_num_to_wire_i32(skill_id),
        js_num_to_wire_i32(level),
        target_ids.as_ref(),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_move_to_location(
    actor_id: f64,
    to_x: f64,
    to_y: f64,
    to_z: f64,
    from_x: f64,
    from_y: f64,
    from_z: f64,
) -> Buffer {
    Buffer::from(encode_move_to_location(
        js_num_to_wire_i32(actor_id),
        js_num_to_wire_i32(to_x),
        js_num_to_wire_i32(to_y),
        js_num_to_wire_i32(to_z),
        js_num_to_wire_i32(from_x),
        js_num_to_wire_i32(from_y),
        js_num_to_wire_i32(from_z),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_move_to_pawn(
    src_id: f64,
    dst_id: f64,
    distance: f64,
    from_x: f64,
    from_y: f64,
    from_z: f64,
    dst_x: f64,
    dst_y: f64,
    dst_z: f64,
) -> Buffer {
    Buffer::from(encode_move_to_pawn(
        js_num_to_wire_i32(src_id),
        js_num_to_wire_i32(dst_id),
        js_num_to_wire_i32(distance),
        js_num_to_wire_i32(from_x),
        js_num_to_wire_i32(from_y),
        js_num_to_wire_i32(from_z),
        js_num_to_wire_i32(dst_x),
        js_num_to_wire_i32(dst_y),
        js_num_to_wire_i32(dst_z),
    ))
}

#[napi]
pub fn c4_encode_party_member_position(entries: Int32Array) -> Result<Buffer> {
    if !entries.len().is_multiple_of(4) {
        return Err(Error::from_reason(
            "party_member_position entries length must be a multiple of 4",
        ));
    }
    Ok(Buffer::from(encode_party_member_position(entries.as_ref())))
}

#[napi]
pub fn c4_encode_play_sound(sound: String) -> Buffer {
    Buffer::from(encode_play_sound(&sound))
}

#[napi]
pub fn c4_encode_pledge_crest(crest_id: f64, bytes: Buffer) -> Buffer {
    Buffer::from(encode_pledge_crest(
        js_num_to_wire_i32(crest_id),
        bytes.as_ref(),
    ))
}

#[napi]
pub fn c4_encode_pledge_info(clan_id: f64, clan_name: String, ally_name: String) -> Buffer {
    Buffer::from(encode_pledge_info(
        js_num_to_wire_i32(clan_id),
        &clan_name,
        &ally_name,
    ))
}

#[napi]
pub fn c4_encode_pledge_show_member_list_delete(name: String) -> Buffer {
    Buffer::from(encode_pledge_show_member_list_delete(&name))
}

#[napi]
pub fn c4_encode_ride(actor_id: f64, mounted: bool, npc_id: f64) -> Buffer {
    Buffer::from(encode_ride(
        js_num_to_wire_i32(actor_id),
        mounted,
        js_num_to_wire_i32(npc_id),
    ))
}

#[napi]
pub fn c4_encode_signs_sky(winner: f64) -> Buffer {
    Buffer::from(encode_signs_sky(js_num_to_wire_i32(winner)))
}

#[napi]
pub fn c4_encode_skill_cool_time(entries: Int32Array) -> Result<Buffer> {
    if !entries.len().is_multiple_of(4) {
        return Err(Error::from_reason(
            "skill_cool_time entries length must be a multiple of 4",
        ));
    }
    Ok(Buffer::from(encode_skill_cool_time(entries.as_ref())))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_skill_started(
    actor_id: f64,
    target_id: f64,
    skill_id: f64,
    level: f64,
    hit_time: f64,
    reuse_time: f64,
    x: f64,
    y: f64,
    z: f64,
) -> Buffer {
    Buffer::from(encode_skill_started(
        js_num_to_wire_i32(actor_id),
        js_num_to_wire_i32(target_id),
        js_num_to_wire_i32(skill_id),
        js_num_to_wire_i32(level),
        js_num_to_wire_i32(hit_time),
        js_num_to_wire_i32(reuse_time),
        js_num_to_wire_i32(x),
        js_num_to_wire_i32(y),
        js_num_to_wire_i32(z),
    ))
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn c4_encode_spawn_item(
    id: f64,
    self_id: f64,
    x: f64,
    y: f64,
    z: f64,
    stackable: f64,
    amount: f64,
) -> Buffer {
    Buffer::from(encode_spawn_item(
        js_num_to_wire_i32(id),
        js_num_to_wire_i32(self_id),
        js_num_to_wire_i32(x),
        js_num_to_wire_i32(y),
        js_num_to_wire_i32(z),
        js_num_to_wire_i32(stackable),
        js_num_to_wire_i32(amount),
    ))
}

#[napi]
pub fn c4_encode_speak(actor_id: f64, kind: f64, name: String, text: String) -> Buffer {
    Buffer::from(encode_speak(
        js_num_to_wire_i32(actor_id),
        js_num_to_wire_i32(kind),
        &name,
        &text,
    ))
}

#[napi]
pub fn c4_encode_ssq_status(fields: Float64Array) -> Result<Buffer> {
    if fields.len() != 16 {
        return Err(Error::from_reason(
            "ssq_status requires exactly 16 numeric fields",
        ));
    }
    let params = SsqStatusParams {
        period: js_num_to_wire_u8(fields[0]),
        cycle: js_num_to_wire_i32(fields[1]),
        period_message: js_num_to_wire_i32(fields[2]),
        remaining_message: js_num_to_wire_i32(fields[3]),
        player_cabal: js_num_to_wire_u8(fields[4]),
        player_seal: js_num_to_wire_u8(fields[5]),
        player_stone_contrib: js_num_to_wire_i32(fields[6]),
        player_adena_collect: js_num_to_wire_i32(fields[7]),
        dusk_stone_score: js_num_to_wire_i32(fields[8]),
        dusk_festival_score: js_num_to_wire_i32(fields[9]),
        dusk_total_score: js_num_to_wire_i32(fields[10]),
        dusk_percent: js_num_to_wire_u8(fields[11]),
        dawn_stone_score: js_num_to_wire_i32(fields[12]),
        dawn_festival_score: js_num_to_wire_i32(fields[13]),
        dawn_total_score: js_num_to_wire_i32(fields[14]),
        dawn_percent: js_num_to_wire_u8(fields[15]),
    };
    Ok(Buffer::from(encode_ssq_status(&params)))
}

#[napi]
pub fn c4_encode_status_update(
    id: f64,
    attr_ids: Int32Array,
    attr_values: Float64Array,
) -> Result<Buffer> {
    if attr_ids.len() != attr_values.len() {
        return Err(Error::from_reason(
            "status_update attr_ids and attr_values must have equal length",
        ));
    }
    Ok(Buffer::from(encode_status_update(
        js_num_to_wire_i32(id),
        attr_ids.as_ref(),
        attr_values.as_ref(),
    )))
}

#[napi]
pub fn c4_encode_stop_rotation(object_id: f64, heading: f64, speed: f64) -> Buffer {
    Buffer::from(encode_stop_rotation(
        js_num_to_wire_i32(object_id),
        js_num_to_wire_i32(heading),
        js_num_to_wire_i32(speed),
    ))
}

#[napi]
pub fn c4_encode_teleport_to_location(id: f64, x: f64, y: f64, z: f64, head: f64) -> Buffer {
    Buffer::from(encode_teleport_to_location(
        js_num_to_wire_i32(id),
        js_num_to_wire_i32(x),
        js_num_to_wire_i32(y),
        js_num_to_wire_i32(z),
        js_num_to_wire_i32(head),
    ))
}

#[napi]
pub fn c4_encode_trade_done(result: bool) -> Buffer {
    Buffer::from(encode_trade_done(result))
}
