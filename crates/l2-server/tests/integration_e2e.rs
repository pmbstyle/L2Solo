#![forbid(unsafe_code)]
//! Live subprocess end-to-end integration tests for the compiled `l2-server` binary.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use l2_c4_protocol::crypto::{BlowfishCipher, C4XorCipher};
use l2_c4_protocol::framing::frame_packet;
use l2_c4_protocol::wire::{PacketReader, PacketWriter};
use l2_server::data_loader::LoadedWorldData;
use l2_server::json::parse_json;
use l2_server::persistence::{AddItemSpec, BotLifeRow, EquipStateChange, WorldStore};
use l2_server::rsa_raw::{
    unscramble_modulus, AuthKeypair, BigUint, LOGIN_PASSWORD_LEN, LOGIN_PASSWORD_OFFSET,
    LOGIN_USERNAME_OFFSET, MAX_ACCOUNT_NAME_LEN, RSA_MODULUS_BYTES, RSA_PUBLIC_EXPONENT,
};

const DEFAULT_BLOWFISH_KEY_BYTES: &[u8] = b"_;5.]94-31==-%xT!^[$\0";
const GAME_PROTOCOL: i32 = 656;
const AUTH_PROTOCOL: i32 = 0x0000_C621;
const CHAT_TELL: i32 = 2;
const CHAT_ALL: i32 = 0;
const TEST_PASSWORD: &str = "secret123";
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const READY_TIMEOUT: Duration = Duration::from_secs(15);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "l2_server_e2e_{tag}_{}_{}_{nanos}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone)]
struct ReadyInfo {
    auth_port: u16,
    game_port: u16,
    accounts: u64,
    characters: u64,
}

struct ChildGuard {
    child: Option<Child>,
    ready: ReadyInfo,
}

impl ChildGuard {
    fn spawn(db_path: &Path, ready_file: &Path, extra_args: &[&str]) -> Self {
        Self::spawn_with_config_override(db_path, ready_file, None, extra_args)
    }

    fn spawn_with_config_override(
        db_path: &Path,
        ready_file: &Path,
        config_override: Option<&Path>,
        extra_args: &[&str],
    ) -> Self {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir
            .parent()
            .and_then(Path::parent)
            .expect("resolve repo root from CARGO_MANIFEST_DIR");
        let data_dir = repo_root.join("data");
        let default_ini = repo_root.join("config").join("default.ini");
        assert!(data_dir.is_dir(), "expected repo data dir at {}", data_dir.display());
        assert!(
            default_ini.is_file(),
            "expected default.ini at {}",
            default_ini.display()
        );

        let _ = fs::remove_file(ready_file);
        let config_env = config_override.unwrap_or(&default_ini);

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_l2-server"));
        cmd.env_remove("L2NODE_SHARED_CONFIG_FILE")
            .env("L2NODE_CONFIG_FILE", config_env)
            .arg("--config")
            .arg(&default_ini)
            .arg("--data-dir")
            .arg(&data_dir)
            .arg("--db-path")
            .arg(db_path)
            .arg("--bind")
            .arg("127.0.0.1")
            .arg("--auth-port")
            .arg("0")
            .arg("--game-port")
            .arg("0")
            .arg("--observer-port")
            .arg("0")
            .arg("--advertised-ip")
            .arg("127.0.0.1")
            .arg("--ready-file")
            .arg(ready_file)
            .arg("--exit-on-stdin-eof")
            .args(extra_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        let child = cmd.spawn().expect("spawn l2-server binary");
        let mut guard = Self {
            child: Some(child),
            ready: ReadyInfo {
                auth_port: 0,
                game_port: 0,
                accounts: 0,
                characters: 0,
            },
        };

        let ready = guard.wait_for_ready(ready_file);
        guard.ready = ready;
        guard
    }

    fn wait_for_ready(&mut self, ready_file: &Path) -> ReadyInfo {
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if let Ok(raw) = fs::read_to_string(ready_file) {
                if let Ok(json) = parse_json(&raw) {
                    let auth_port = json
                        .get("authPort")
                        .and_then(|v| v.as_u32())
                        .and_then(|v| u16::try_from(v).ok())
                        .filter(|&p| p > 0);
                    let game_port = json
                        .get("gamePort")
                        .and_then(|v| v.as_u32())
                        .and_then(|v| u16::try_from(v).ok())
                        .filter(|&p| p > 0);
                    let accounts = json
                        .get("accounts")
                        .and_then(|v| v.as_i64())
                        .and_then(|v| u64::try_from(v).ok());
                    let characters = json
                        .get("characters")
                        .and_then(|v| v.as_i64())
                        .and_then(|v| u64::try_from(v).ok());
                    if let (
                        Some(auth_port),
                        Some(game_port),
                        Some(accounts),
                        Some(characters),
                    ) = (auth_port, game_port, accounts, characters)
                    {
                        return ReadyInfo {
                            auth_port,
                            game_port,
                            accounts,
                            characters,
                        };
                    }
                }
            }

            if let Some(child) = self.child.as_mut() {
                if let Some(status) = child.try_wait().expect("poll l2-server child status") {
                    let mut stderr_buf = String::new();
                    if let Some(mut stderr) = child.stderr.take() {
                        let _ = stderr.read_to_string(&mut stderr_buf);
                    }
                    self.child = None;
                    panic!(
                        "l2-server exited early with status {status} before writing ready-file {}: {stderr_buf}",
                        ready_file.display()
                    );
                }
            }

            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for ready-file {}",
                    ready_file.display()
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ready(&self) -> &ReadyInfo {
        &self.ready
    }

    fn shutdown_via_quit(&mut self) -> ExitStatus {
        let mut child = self.child.take().expect("child already consumed");
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(b"quit\n")
                .expect("write quit command to l2-server stdin");
            stdin.flush().expect("flush l2-server stdin");
        }
        Self::wait_child_exit(child)
    }

    fn shutdown_via_stdin_eof(&mut self) -> ExitStatus {
        let mut child = self.child.take().expect("child already consumed");
        drop(child.stdin.take());
        Self::wait_child_exit(child)
    }

    fn hard_kill(&mut self) {
        let mut child = self.child.take().expect("child already consumed");
        child.kill().expect("kill l2-server child");
        let _ = child.wait().expect("wait killed l2-server child");
    }

    fn wait_child_exit(mut child: Child) -> ExitStatus {
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        loop {
            if let Some(status) = child.try_wait().expect("try_wait l2-server") {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("l2-server did not exit cleanly within {:?}", SHUTDOWN_TIMEOUT);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn read_l2_frame(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 2];
    stream.read_exact(&mut len_buf)?;
    let total = usize::from(u16::from_le_bytes(len_buf));
    assert!(total >= 2, "invalid L2 frame length {total}");
    let mut body = vec![0u8; total - 2];
    stream.read_exact(&mut body)?;
    Ok(body)
}

fn encrypt_login_credentials(
    unscrambled_modulus: &[u8; RSA_MODULUS_BYTES],
    username: &str,
    password: &str,
) -> [u8; RSA_MODULUS_BYTES] {
    let mut block = [0u8; RSA_MODULUS_BYTES];
    let user_bytes = username.as_bytes();
    let pass_bytes = password.as_bytes();
    let ulen = user_bytes.len().min(MAX_ACCOUNT_NAME_LEN);
    let plen = pass_bytes.len().min(LOGIN_PASSWORD_LEN);
    block[LOGIN_USERNAME_OFFSET..LOGIN_USERNAME_OFFSET + ulen].copy_from_slice(&user_bytes[..ulen]);
    block[LOGIN_PASSWORD_OFFSET..LOGIN_PASSWORD_OFFSET + plen].copy_from_slice(&pass_bytes[..plen]);

    let m = BigUint::from_be_bytes(&block);
    let e = BigUint::from_u32(RSA_PUBLIC_EXPONENT);
    let n = BigUint::from_be_bytes(unscrambled_modulus);
    let encrypted = BigUint::mod_pow(&m, &e, &n)
        .expect("RSA mod_pow with non-zero modulus")
        .to_be_bytes_padded(RSA_MODULUS_BYTES);

    let mut out = [0u8; RSA_MODULUS_BYTES];
    out.copy_from_slice(&encrypted);
    out
}

struct AuthClient {
    stream: TcpStream,
    blowfish: BlowfishCipher,
    session_id: i32,
    unscrambled_modulus: [u8; RSA_MODULUS_BYTES],
}

impl AuthClient {
    fn connect(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect AuthServer");
        stream.set_nodelay(true).expect("set_nodelay AuthServer");
        stream
            .set_read_timeout(Some(IO_TIMEOUT))
            .expect("set_read_timeout AuthServer");
        stream
            .set_write_timeout(Some(IO_TIMEOUT))
            .expect("set_write_timeout AuthServer");

        let blowfish = BlowfishCipher::new(DEFAULT_BLOWFISH_KEY_BYTES).expect("init Blowfish");
        let mut client = Self {
            stream,
            blowfish,
            session_id: 0,
            unscrambled_modulus: [0u8; RSA_MODULUS_BYTES],
        };

        let init_body = read_l2_frame(&mut client.stream).expect("read InitLS");
        assert_eq!(init_body.first().copied(), Some(0x00), "expected InitLS (0x00)");
        let mut r = PacketReader::new(&init_body);
        client.session_id = r.read_d().expect("InitLS session_id");
        let protocol = r.read_d().expect("InitLS protocol");
        assert_eq!(protocol, AUTH_PROTOCOL, "unexpected AuthServer protocol");
        let scrambled_slice = r.read_b(RSA_MODULUS_BYTES).expect("InitLS RSA modulus");
        let mut scrambled = [0u8; RSA_MODULUS_BYTES];
        scrambled.copy_from_slice(scrambled_slice);
        client.unscrambled_modulus = unscramble_modulus(&scrambled);
        assert_eq!(
            client.unscrambled_modulus,
            AuthKeypair::default_c4_keypair().modulus,
            "unscrambled RSA modulus mismatch"
        );
        client
    }

    fn send_encrypted(&mut self, mut body: Vec<u8>) {
        self.blowfish
            .encipher_l2_in_place(&mut body)
            .expect("Blowfish encipher");
        let framed = frame_packet(&body).expect("frame auth packet");
        self.stream.write_all(&framed).expect("write auth packet");
    }

    fn recv_decrypted(&mut self) -> Vec<u8> {
        let mut body = read_l2_frame(&mut self.stream).expect("read auth frame");
        self.blowfish
            .decipher_l2_in_place(&mut body)
            .expect("Blowfish decipher");
        body
    }

    fn send_auth_gg(&mut self) {
        let mut gg = PacketWriter::new(0x07);
        gg.write_d(self.session_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        self.send_encrypted(gg.finish(true));

        let resp = self.recv_decrypted();
        assert_eq!(resp.first().copied(), Some(0x0b), "expected AuthGG (0x0b)");
        let mut r = PacketReader::new(&resp);
        assert_eq!(r.read_d().expect("AuthGG session_id"), self.session_id);
    }

    fn send_auth_login(&mut self, username: &str, password: &str) -> Result<(i32, i32), i32> {
        let encrypted_block =
            encrypt_login_credentials(&self.unscrambled_modulus, username, password);
        let mut login = PacketWriter::with_capacity(0x00, 144);
        login.write_b(&encrypted_block).write_d(self.session_id);
        self.send_encrypted(login.finish(true));

        let resp = self.recv_decrypted();
        match resp.first().copied() {
            Some(0x03) => {
                let mut r = PacketReader::new(&resp);
                let key1 = r.read_d().expect("LoginOk key1");
                let key2 = r.read_d().expect("LoginOk key2");
                assert_ne!(key1, 0);
                assert_ne!(key2, 0);
                Ok((key1, key2))
            }
            Some(0x01) => {
                let mut r = PacketReader::new(&resp);
                Err(r.read_d().expect("LoginFail code"))
            }
            other => panic!("unexpected AuthLogin response opcode: {other:?}"),
        }
    }

    fn request_server_list(&mut self, key1: i32, key2: i32, expected_game_port: u16) -> u8 {
        let mut sl_req = PacketWriter::new(0x05);
        sl_req.write_d(key1).write_d(key2);
        self.send_encrypted(sl_req.finish(true));

        let resp = self.recv_decrypted();
        assert_eq!(
            resp.first().copied(),
            Some(0x04),
            "expected ServerList (0x04)"
        );
        let mut r = PacketReader::new(&resp);
        let count = r.read_c().expect("ServerList count");
        assert_eq!(count, 1, "expected 1 server in ServerList");
        let _last_server = r.read_c().expect("ServerList last_server");
        let server_id = r.read_c().expect("ServerList server_id");
        let ip = r.read_b(4).expect("ServerList ip");
        assert_eq!(ip, &[127, 0, 0, 1], "expected advertised IP 127.0.0.1");
        let port = r.read_d().expect("ServerList port");
        assert_eq!(
            port,
            i32::from(expected_game_port),
            "ServerList gamePort mismatch"
        );
        server_id
    }

    fn game_login(&mut self, key1: i32, key2: i32, server_id: u8) -> (i32, i32) {
        let mut gl_req = PacketWriter::new(0x02);
        gl_req.write_d(key1).write_d(key2).write_c(server_id);
        self.send_encrypted(gl_req.finish(true));

        let resp = self.recv_decrypted();
        assert_eq!(
            resp.first().copied(),
            Some(0x07),
            "expected GameSuccess (0x07)"
        );
        let mut r = PacketReader::new(&resp);
        let g_key1 = r.read_d().expect("GameSuccess key1");
        let g_key2 = r.read_d().expect("GameSuccess key2");
        assert_eq!(g_key1, key1);
        assert_eq!(g_key2, key2);
        (g_key1, g_key2)
    }

    fn full_login(&mut self, username: &str, password: &str, expected_game_port: u16) -> (i32, i32) {
        self.send_auth_gg();
        let (k1, k2) = self
            .send_auth_login(username, password)
            .expect("LoginServer authentication failed");
        let server_id = self.request_server_list(k1, k2, expected_game_port);
        self.game_login(k1, k2, server_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ItemEntry {
    id: i32,
    self_id: i32,
    amount: i32,
    equipped: i16,
}

#[derive(Debug, Clone)]
struct UserInfoSnapshot {
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    actor_id: i32,
    name: String,
}

struct GameClient {
    stream: TcpStream,
    cipher: C4XorCipher,
}

impl GameClient {
    fn connect_and_protocol(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("connect GameServer");
        stream.set_nodelay(true).expect("set_nodelay GameServer");
        stream
            .set_read_timeout(Some(IO_TIMEOUT))
            .expect("set_read_timeout GameServer");
        stream
            .set_write_timeout(Some(IO_TIMEOUT))
            .expect("set_write_timeout GameServer");

        let mut client = Self {
            stream,
            cipher: C4XorCipher::new([0u8; 8]),
        };

        client.send_protocol_version(GAME_PROTOCOL);
        let init = client.recv_packet();
        assert_eq!(
            init.first().copied(),
            Some(0x00),
            "expected CipherInit (0x00)"
        );
        assert!(init.len() >= 10, "CipherInit packet too short");
        if init[2..10] != [0u8; 8] {
            let mut key = [0u8; 8];
            key.copy_from_slice(&init[2..10]);
            client.cipher = C4XorCipher::new(key);
            client.cipher.enable();
        }
        client
    }

    fn send_packet(&mut self, mut body: Vec<u8>) {
        if self.cipher.is_enabled() {
            self.cipher.encrypt_in_place(&mut body);
        }
        let framed = frame_packet(&body).expect("frame game packet");
        self.stream.write_all(&framed).expect("write game packet");
    }

    fn try_recv_packet(&mut self) -> std::io::Result<Vec<u8>> {
        let mut body = read_l2_frame(&mut self.stream)?;
        if self.cipher.is_enabled() {
            self.cipher.decrypt_in_place(&mut body);
        }
        Ok(body)
    }

    fn recv_packet(&mut self) -> Vec<u8> {
        self.try_recv_packet().expect("recv game packet")
    }

    fn recv_until_opcode(&mut self, target_opcode: u8) -> Vec<u8> {
        for _ in 0..64 {
            let pkt = self.recv_packet();
            if pkt.first().copied() == Some(target_opcode) {
                return pkt;
            }
        }
        panic!("did not receive opcode 0x{target_opcode:02x}");
    }

    /// Reads until `target_opcode` carries `actor_id` at `actor_offset`,
    /// skipping visible living-world bot broadcasts (CharInfo/movement/DeleteOb).
    fn recv_until_actor_opcode(
        &mut self,
        target_opcode: u8,
        actor_offset: usize,
        actor_id: i32,
    ) -> Vec<u8> {
        for _ in 0..256 {
            let pkt = self.recv_packet();
            if pkt.first().copied() != Some(target_opcode) || pkt.len() < actor_offset + 4 {
                continue;
            }
            let mut r = PacketReader::new_from_offset(&pkt, actor_offset);
            if r.read_d().ok() == Some(actor_id) {
                return pkt;
            }
        }
        panic!("did not receive opcode 0x{target_opcode:02x} for actor {actor_id}");
    }

    fn send_protocol_version(&mut self, protocol: i32) {
        let mut w = PacketWriter::new(0x00);
        w.write_d(protocol);
        self.send_packet(w.finish(false));
    }

    fn send_auth_login(&mut self, account: &str, key1: i32, key2: i32) {
        let mut w = PacketWriter::new(0x08);
        w.write_s(account).write_d(key2).write_d(key1);
        self.send_packet(w.finish(false));
    }

    fn recv_char_select_info(&mut self) -> (i32, Option<(String, i32)>) {
        let pkt = self.recv_until_opcode(0x13);
        let mut r = PacketReader::new(&pkt);
        let count = r.read_d().expect("CharSelectInfo count");
        let first = if count > 0 {
            let name = r.read_s().expect("CharSelectInfo char name");
            let char_id = r.read_d().expect("CharSelectInfo char id");
            Some((name, char_id))
        } else {
            None
        };
        (count, first)
    }

    fn create_char(&mut self, name: &str, race: i32, sex: i32, class_id: i32) -> (String, i32) {
        let mut w = PacketWriter::new(0x0b);
        w.write_s(name)
            .write_d(race)
            .write_d(sex)
            .write_d(class_id)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0)
            .write_d(0);
        self.send_packet(w.finish(false));

        let create_ok = self.recv_packet();
        assert_eq!(
            create_ok.first().copied(),
            Some(0x19),
            "expected CharCreateSuccess (0x19)"
        );
        let (count, first) = self.recv_char_select_info();
        assert_eq!(count, 1, "expected 1 character after creation");
        let (created_name, char_id) = first.expect("first created character");
        assert_eq!(created_name, name);
        (created_name, char_id)
    }

    fn select_char_and_enter_world(&mut self, slot: i32) -> (UserInfoSnapshot, Vec<ItemEntry>) {
        let mut sel = PacketWriter::new(0x0d);
        sel.write_d(slot);
        self.send_packet(sel.finish(false));
        let selected = self.recv_packet();
        assert_eq!(
            selected.first().copied(),
            Some(0x15),
            "expected CharSelected (0x15)"
        );

        let enter = PacketWriter::new(0x03);
        self.send_packet(enter.finish(false));

        let ui_pkt = self.recv_until_opcode(0x04);
        let user_info = parse_user_info(&ui_pkt);

        let il_pkt = self.recv_until_opcode(0x1b);
        let items = parse_items_list(&il_pkt);
        (user_info, items)
    }

    fn send_move_to_location(
        &mut self,
        dst_x: i32,
        dst_y: i32,
        dst_z: i32,
        src_x: i32,
        src_y: i32,
        src_z: i32,
    ) {
        let mut w = PacketWriter::new(0x01);
        w.write_d(dst_x)
            .write_d(dst_y)
            .write_d(dst_z)
            .write_d(src_x)
            .write_d(src_y)
            .write_d(src_z);
        self.send_packet(w.finish(false));
    }

    fn send_stop_move(&mut self, loc_x: i32, loc_y: i32, loc_z: i32, head: i32) {
        let mut w = PacketWriter::new(0x36);
        w.write_d(loc_x).write_d(loc_y).write_d(loc_z).write_d(head);
        self.send_packet(w.finish(false));
    }

    fn send_validate_position(&mut self, loc_x: i32, loc_y: i32, loc_z: i32, head: i32) {
        let mut w = PacketWriter::new(0x48);
        w.write_d(loc_x)
            .write_d(loc_y)
            .write_d(loc_z)
            .write_d(head)
            .write_d(0);
        self.send_packet(w.finish(false));
    }

    fn wait_until_at(&mut self, target_x: i32, target_y: i32, target_z: i32, timeout: Duration) {
        let probe_x = if target_x >= 0 {
            target_x - 5000
        } else {
            target_x + 5000
        };
        let deadline = Instant::now() + timeout;
        loop {
            self.send_validate_position(probe_x, target_y, target_z, 0);
            let pkt = self.recv_until_opcode(0x61);
            let mut r = PacketReader::new(&pkt);
            let _actor_id = r.read_d().expect("ValidateLocation actor_id");
            let cur_x = r.read_d().expect("ValidateLocation x");
            let cur_y = r.read_d().expect("ValidateLocation y");
            let cur_z = r.read_d().expect("ValidateLocation z");
            if cur_x == target_x && cur_y == target_y && cur_z == target_z {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for server pos ({target_x}, {target_y}, {target_z}); last was ({cur_x}, {cur_y}, {cur_z})"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn send_speak(&mut self, kind: i32, text: &str, target: Option<&str>) {
        let mut w = PacketWriter::new(0x38);
        w.write_s(text).write_d(kind);
        if kind == CHAT_TELL {
            w.write_s(target.unwrap_or(""));
        }
        self.send_packet(w.finish(false));
    }

    fn send_action(&mut self, target_id: i32, x: i32, y: i32, z: i32) {
        let mut w = PacketWriter::new(0x04);
        w.write_d(target_id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(0);
        self.send_packet(w.finish(false));
    }

    fn send_attack_request(&mut self, target_id: i32, x: i32, y: i32, z: i32, action_id: u8) {
        let mut w = PacketWriter::new(0x0a);
        w.write_d(target_id)
            .write_d(x)
            .write_d(y)
            .write_d(z)
            .write_c(action_id);
        self.send_packet(w.finish(false));
    }

    fn send_html_link(&mut self, link: &str) {
        let mut w = PacketWriter::new(0x21);
        w.write_s(link);
        self.send_packet(w.finish(false));
    }

    fn send_private_store_buy(&mut self, merchant_id: i32, rows: &[(i32, i32, i32)]) {
        let mut w = PacketWriter::new(0x79);
        w.write_d(merchant_id).write_d(rows.len() as i32);
        for &(object_id, amount, price) in rows {
            w.write_d(object_id).write_d(amount).write_d(price);
        }
        self.send_packet(w.finish(false));
    }

    /// Reads whole packets until `duration` elapses; short per-read timeout lets
    /// negative-control assertions wait without blocking on an idle stream.
    fn collect_packets_for(&mut self, duration: Duration) -> Vec<Vec<u8>> {
        let previous = self.stream.read_timeout().ok().flatten();
        self.stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .expect("set short read timeout");
        let deadline = Instant::now() + duration;
        let mut packets = Vec::new();
        while Instant::now() < deadline {
            match self.try_recv_packet() {
                Ok(pkt) => packets.push(pkt),
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        if let Some(previous) = previous {
            let _ = self.stream.set_read_timeout(Some(previous));
        }
        packets
    }

    fn send_logout_and_expect_success(&mut self) {
        let w = PacketWriter::new(0x09);
        self.send_packet(w.finish(false));
        let resp = self.recv_until_opcode(0x7e);
        assert_eq!(resp.first().copied(), Some(0x7e));
    }
}

fn parse_user_info(pkt: &[u8]) -> UserInfoSnapshot {
    assert_eq!(pkt.first().copied(), Some(0x04), "expected UserInfo (0x04)");
    let mut r = PacketReader::new(pkt);
    let loc_x = r.read_d().expect("UserInfo loc_x");
    let loc_y = r.read_d().expect("UserInfo loc_y");
    let loc_z = r.read_d().expect("UserInfo loc_z");
    let _boat_id = r.read_d().expect("UserInfo boat_id");
    let actor_id = r.read_d().expect("UserInfo actor_id");
    let name = r.read_s().expect("UserInfo name");
    UserInfoSnapshot {
        loc_x,
        loc_y,
        loc_z,
        actor_id,
        name,
    }
}

fn parse_char_info_actor_and_name(pkt: &[u8]) -> (i32, String) {
    assert_eq!(pkt.first().copied(), Some(0x03), "expected CharInfo (0x03)");
    let mut r = PacketReader::new(pkt);
    let _x = r.read_d().expect("CharInfo x");
    let _y = r.read_d().expect("CharInfo y");
    let _z = r.read_d().expect("CharInfo z");
    let _boat = r.read_d().expect("CharInfo boat");
    let actor_id = r.read_d().expect("CharInfo actor_id");
    let name = r.read_s().expect("CharInfo name");
    (actor_id, name)
}

#[derive(Clone, Copy, Debug)]
struct PrivateStoreSellRow {
    object_id: i32,
    self_id: i32,
    count: i32,
    price: i32,
}

fn parse_private_store_list_sell(pkt: &[u8]) -> (i32, i64, Vec<PrivateStoreSellRow>) {
    assert_eq!(
        pkt.first().copied(),
        Some(0x9b),
        "expected PrivateStoreListSell (0x9b)"
    );
    let mut r = PacketReader::new(pkt);
    let seller_id = r.read_d().expect("list seller id");
    let _package_sale = r.read_d().expect("list package sale");
    let adena = i64::from(r.read_d().expect("list adena"));
    let count = usize::try_from(r.read_d().expect("list count")).expect("list count");
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let _class2 = r.read_d().expect("row class2");
        let object_id = r.read_d().expect("row object id");
        let self_id = r.read_d().expect("row self id");
        let row_count = r.read_d().expect("row count");
        let _pad0 = r.read_h().expect("row pad0");
        let _enchant = r.read_h().expect("row enchant");
        let _pad1 = r.read_h().expect("row pad1");
        let _body_part = r.read_d().expect("row body part");
        let price = r.read_d().expect("row price");
        let _ref_price = r.read_d().expect("row ref price");
        rows.push(PrivateStoreSellRow {
            object_id,
            self_id,
            count: row_count,
            price,
        });
    }
    (seller_id, adena, rows)
}

fn packet_contains_utf16(pkt: &[u8], needle: &str) -> bool {
    let bytes: Vec<u8> = needle
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    !bytes.is_empty() && pkt.windows(bytes.len()).any(|w| w == bytes.as_slice())
}

fn parse_items_list(pkt: &[u8]) -> Vec<ItemEntry> {
    assert_eq!(
        pkt.first().copied(),
        Some(0x1b),
        "expected ItemsList (0x1b)"
    );
    let mut r = PacketReader::new(pkt);
    let _popup = r.read_h().expect("ItemsList popup");
    let count = usize::try_from(r.read_h().expect("ItemsList count")).expect("non-negative count");
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let _class1 = r.read_h().expect("item class1");
        let id = r.read_d().expect("item id");
        let self_id = r.read_d().expect("item self_id");
        let amount = r.read_d().expect("item amount");
        let _class2 = r.read_h().expect("item class2");
        let _pad0 = r.read_h().expect("item pad0");
        let equipped = r.read_h().expect("item equipped");
        let _body_part = r.read_d().expect("item body_part");
        let _enchant = r.read_h().expect("item enchant");
        let _pad1 = r.read_h().expect("item pad1");
        items.push(ItemEntry {
            id,
            self_id,
            amount,
            equipped,
        });
    }
    items
}

fn login_and_enter_world_via_auth(
    auth_port: u16,
    game_port: u16,
    account: &str,
    password: &str,
    char_name: &str,
) -> (GameClient, UserInfoSnapshot, Vec<ItemEntry>) {
    let mut auth = AuthClient::connect(auth_port);
    let (key1, key2) = auth.full_login(account, password, game_port);

    let mut game = GameClient::connect_and_protocol(game_port);
    game.send_auth_login(account, key1, key2);
    let (count, _) = game.recv_char_select_info();
    assert_eq!(count, 0, "expected 0 chars on fresh account {account}");

    let (_created_name, char_id) = game.create_char(char_name, 0, 0, 0);
    let (user_info, items) = game.select_char_and_enter_world(0);
    assert_eq!(user_info.actor_id, char_id);
    assert_eq!(user_info.name, char_name);
    assert!(
        items.len() >= 4,
        "expected >= 4 starter items for class 0, got {}",
        items.len()
    );
    (game, user_info, items)
}

#[test]
fn auth_to_game_handoff_and_two_client_aoi_over_live_subprocess() {
    let temp = TempDirGuard::new("aoi_handoff");
    let db_path = temp.path().join("world.sqlite");
    let ready_file = temp.path().join("ready.json");
    let mut server = ChildGuard::spawn(&db_path, &ready_file, &["--allow-direct-zero-auth"]);
    let auth_port = server.ready().auth_port;
    let game_port = server.ready().game_port;

    // 1. Client 1 authenticates through LoginServer -> RSA -> Blowfish -> ServerList -> GameLogin.
    let mut auth1 = AuthClient::connect(auth_port);
    let (key1, key2) = auth1.full_login("headless_1", TEST_PASSWORD, game_port);
    drop(auth1);

    // 2. Wrong admission key must be rejected cleanly by GameServer without consuming the valid ticket.
    let mut bad_game = GameClient::connect_and_protocol(game_port);
    bad_game.send_auth_login("headless_1", key1 ^ 1, key2);
    match bad_game.try_recv_packet() {
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("expected clean disconnect on wrong admission key, got {other:?}"),
    }
    drop(bad_game);

    // 3. Client 1 connects to GameServer with valid (key1, key2), creates headless_char1, enters world.
    let mut c1 = GameClient::connect_and_protocol(game_port);
    c1.send_auth_login("headless_1", key1, key2);
    let (count0, _) = c1.recv_char_select_info();
    assert_eq!(count0, 0);
    let (_, c1_char_id) = c1.create_char("HeadlessChar1", 0, 0, 0);
    let (c1_ui, c1_items) = c1.select_char_and_enter_world(0);
    assert_eq!(c1_ui.actor_id, c1_char_id);
    assert_eq!(c1_ui.name, "HeadlessChar1");
    assert!(
        c1_items.len() >= 4,
        "expected >= 4 starter items, got {}",
        c1_items.len()
    );

    // 4. Client 2 connects directly to GameServer with (0, 0), creates HeadlessChar2 (class 0), enters world.
    let mut c2 = GameClient::connect_and_protocol(game_port);
    c2.send_auth_login("headless_2", 0, 0);
    let (c2_count0, _) = c2.recv_char_select_info();
    assert_eq!(c2_count0, 0);
    let (_, c2_char_id) = c2.create_char("HeadlessChar2", 0, 0, 0);
    let (c2_ui, c2_items) = c2.select_char_and_enter_world(0);
    assert_eq!(c2_ui.actor_id, c2_char_id);
    assert_eq!(c2_ui.name, "HeadlessChar2");
    assert!(c2_items.len() >= 4);

    // Both clients must observe each other via AOI CharInfo (0x03). Living-world
    // bots may emit their own CharInfo first, so match on the actor id.
    let c1_sees_c2 = c1.recv_until_actor_opcode(0x03, 17, c2_char_id);
    assert_eq!(
        parse_char_info_actor_and_name(&c1_sees_c2),
        (c2_char_id, "HeadlessChar2".to_string())
    );
    let c2_sees_c1 = c2.recv_until_actor_opcode(0x03, 17, c1_char_id);
    assert_eq!(
        parse_char_info_actor_and_name(&c2_sees_c1),
        (c1_char_id, "HeadlessChar1".to_string())
    );

    // 5. Client 1 moves (+60, +40, 0) -> both clients receive MoveToLocation (0x01).
    let dst_x = c1_ui.loc_x + 60;
    let dst_y = c1_ui.loc_y + 40;
    let dst_z = c1_ui.loc_z;
    c1.send_move_to_location(dst_x, dst_y, dst_z, c1_ui.loc_x, c1_ui.loc_y, c1_ui.loc_z);

    for (label, pkt) in [
        ("c1", c1.recv_until_actor_opcode(0x01, 1, c1_char_id)),
        ("c2", c2.recv_until_actor_opcode(0x01, 1, c1_char_id)),
    ] {
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.read_d().expect("move actor"), c1_char_id, "{label} move actor");
        assert_eq!(r.read_d().expect("move dst_x"), dst_x, "{label} move dst_x");
        assert_eq!(r.read_d().expect("move dst_y"), dst_y, "{label} move dst_y");
        assert_eq!(r.read_d().expect("move dst_z"), dst_z, "{label} move dst_z");
    }

    // 6. Client 1 speaks (kind = 0) -> both receive Speak (0x4a).
    c1.send_speak(0, "hello aoi", None);
    for (label, pkt) in [
        ("c1", c1.recv_until_opcode(0x4a)),
        ("c2", c2.recv_until_opcode(0x4a)),
    ] {
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.read_d().expect("speak actor"), c1_char_id, "{label}");
        assert_eq!(r.read_d().expect("speak kind"), 0, "{label}");
        assert_eq!(r.read_s().expect("speak name"), "HeadlessChar1", "{label}");
        assert_eq!(r.read_s().expect("speak text"), "hello aoi", "{label}");
    }

    // 7. Client 1 whispers Client 2 (kind = 2) -> target receives the speaker
    // name and the sender receives the JS-style `->Target` echo.
    c1.send_speak(CHAT_TELL, "secret whisper", Some("HeadlessChar2"));
    for (label, pkt, expected_name) in [
        ("c1", c1.recv_until_opcode(0x4a), "->HeadlessChar2"),
        ("c2", c2.recv_until_opcode(0x4a), "HeadlessChar1"),
    ] {
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.read_d().expect("whisper actor"), c1_char_id, "{label}");
        assert_eq!(r.read_d().expect("whisper kind"), CHAT_TELL, "{label}");
        assert_eq!(r.read_s().expect("whisper name"), expected_name, "{label}");
        assert_eq!(
            r.read_s().expect("whisper text"),
            "secret whisper",
            "{label}"
        );
    }

    // 8. Client 1 targets Client 2 via Action -> receives DestSelected (0xa6) matching c2_char_id.
    c1.send_action(c2_char_id, c2_ui.loc_x, c2_ui.loc_y, c2_ui.loc_z);
    let dest_sel = c1.recv_until_opcode(0xa6);
    let mut dsr = PacketReader::new(&dest_sel);
    assert_eq!(dsr.read_d().expect("DestSelected target"), c2_char_id);

    // 9. Client 2 logs out -> Client 2 gets LogoutSuccess (0x7e) and Client 1 gets DeleteOb (0x12).
    c2.send_logout_and_expect_success();
    let del_pkt = c1.recv_until_actor_opcode(0x12, 1, c2_char_id);
    let mut dr = PacketReader::new(&del_pkt);
    assert_eq!(dr.read_d().expect("DeleteOb actor_id"), c2_char_id);

    // 10. Client 1 logs out and server shuts down cleanly via "quit\n".
    c1.send_logout_and_expect_success();
    let status = server.shutdown_via_quit();
    assert!(status.success(), "expected clean exit status 0, got {status}");
}

#[test]
fn clean_shutdown_and_restart_persists_characters_items_and_moved_position() {
    let temp = TempDirGuard::new("clean_restart");
    let db_path = temp.path().join("world.sqlite");
    let ready_file_1 = temp.path().join("ready_1.json");
    let ready_file_2 = temp.path().join("ready_2.json");

    let (x0, y0, z0, char_id, starter_items);
    {
        let mut server1 = ChildGuard::spawn(&db_path, &ready_file_1, &[]);
        let auth_port = server1.ready().auth_port;
        let game_port = server1.ready().game_port;

        let (mut c1, ui, items) = login_and_enter_world_via_auth(
            auth_port,
            game_port,
            "headless_1",
            TEST_PASSWORD,
            "HeadlessChar1",
        );
        x0 = ui.loc_x;
        y0 = ui.loc_y;
        z0 = ui.loc_z;
        char_id = ui.actor_id;
        starter_items = items;

        c1.send_move_to_location(x0 + 80, y0 + 60, z0, x0, y0, z0);
        assert_eq!(c1.recv_until_opcode(0x01)[0], 0x01);

        c1.wait_until_at(x0 + 80, y0 + 60, z0, Duration::from_secs(5));

        c1.send_logout_and_expect_success();
        let status = server1.shutdown_via_quit();
        assert!(status.success(), "server1 clean shutdown failed: {status}");
    }

    // Restart brand new l2-server subprocess on the same db_path.
    let mut server2 = ChildGuard::spawn(&db_path, &ready_file_2, &[]);
    assert!(server2.ready().accounts >= 1);
    assert!(server2.ready().characters >= 1);

    let mut auth2 = AuthClient::connect(server2.ready().auth_port);
    let (k1, k2) = auth2.full_login("headless_1", TEST_PASSWORD, server2.ready().game_port);
    drop(auth2);

    let mut c2 = GameClient::connect_and_protocol(server2.ready().game_port);
    c2.send_auth_login("headless_1", k1, k2);
    let (count, first) = c2.recv_char_select_info();
    assert_eq!(count, 1, "expected persisted character count == 1");
    assert_eq!(first, Some(("HeadlessChar1".to_string(), char_id)));

    let (restored_ui, restored_items) = c2.select_char_and_enter_world(0);
    assert_eq!(restored_ui.name, "HeadlessChar1");
    assert_eq!(restored_ui.actor_id, char_id);
    assert_eq!(restored_ui.loc_x, x0 + 80);
    assert_eq!(restored_ui.loc_y, y0 + 60);
    assert_eq!(restored_ui.loc_z, z0);
    assert_eq!(restored_items, starter_items);

    c2.send_logout_and_expect_success();
    let status2 = server2.shutdown_via_quit();
    assert!(status2.success(), "server2 clean shutdown failed: {status2}");
}

#[test]
fn sigkill_crash_recovery_preserves_confirmed_character_and_moved_location() {
    let temp = TempDirGuard::new("sigkill_recovery");
    let db_path = temp.path().join("world.sqlite");
    let ready_file_1 = temp.path().join("ready_1.json");
    let ready_file_2 = temp.path().join("ready_2.json");
    let override_ini = temp.path().join("checkpoint_override.ini");
    fs::write(&override_ini, "[Database]\ncheckpointIntervalMs = 60000\n")
        .expect("write checkpoint override ini");

    let (x0, y0, z0, char_id, starter_items);
    {
        let mut server1 = ChildGuard::spawn_with_config_override(
            &db_path,
            &ready_file_1,
            Some(&override_ini),
            &[],
        );
        let auth_port = server1.ready().auth_port;
        let game_port = server1.ready().game_port;

        let (mut c1, ui, items) = login_and_enter_world_via_auth(
            auth_port,
            game_port,
            "headless_1",
            TEST_PASSWORD,
            "HeadlessChar1",
        );
        x0 = ui.loc_x;
        y0 = ui.loc_y;
        z0 = ui.loc_z;
        char_id = ui.actor_id;
        starter_items = items;

        let target_x = x0 + 50;
        let target_y = y0 - 40;
        c1.send_move_to_location(target_x, target_y, z0, x0, y0, z0);
        assert_eq!(c1.recv_until_opcode(0x01)[0], 0x01);

        c1.wait_until_at(target_x, target_y, z0, Duration::from_secs(5));
        c1.send_stop_move(target_x, target_y, z0, 0);
        let stop_reply = c1.recv_until_opcode(0x47);
        let mut sr = PacketReader::new(&stop_reply);
        assert_eq!(sr.read_d().expect("StopMove actor"), char_id);
        assert_eq!(sr.read_d().expect("StopMove x"), target_x);
        assert_eq!(sr.read_d().expect("StopMove y"), target_y);
        assert_eq!(sr.read_d().expect("StopMove z"), z0);

        // Hard-kill without logout or graceful shutdown!
        server1.hard_kill();
    }

    // Positive control: the confirmed rows are durable in the SQLite file after SIGKILL,
    // and an untouched column keeps its creation-time value.
    {
        let conn = rusqlite::Connection::open(&db_path).expect("open sqlite after SIGKILL");
        let (db_x, db_y, db_z, db_class): (i64, i64, i64, i64) = conn
            .query_row(
                "SELECT locX, locY, locZ, classId FROM characters WHERE id = ?1",
                [i64::from(char_id)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .expect("character row must exist after SIGKILL");
        assert_eq!(
            (db_x, db_y, db_z),
            (i64::from(x0 + 50), i64::from(y0 - 40), i64::from(z0)),
            "flushed StopMove location must be durable after SIGKILL"
        );
        assert_eq!(db_class, 0, "unrelated column must keep its original value");
        let items: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM items WHERE characterId = ?1",
                [i64::from(char_id)],
                |r| r.get(0),
            )
            .expect("count items");
        assert!(items >= 1, "starter items must be durable after SIGKILL");
    }

    // Restart on the same db_path and assert recovery counters in ready-file.
    let mut server2 = ChildGuard::spawn(&db_path, &ready_file_2, &[]);
    assert!(
        server2.ready().accounts >= 1,
        "expected recovered accounts >= 1"
    );
    assert!(
        server2.ready().characters >= 1,
        "expected recovered characters >= 1"
    );

    let mut auth2 = AuthClient::connect(server2.ready().auth_port);
    let (k1, k2) = auth2.full_login("headless_1", TEST_PASSWORD, server2.ready().game_port);
    drop(auth2);

    let mut c2 = GameClient::connect_and_protocol(server2.ready().game_port);
    c2.send_auth_login("headless_1", k1, k2);
    let (count, first) = c2.recv_char_select_info();
    assert_eq!(count, 1, "expected recovered CharSelectInfo count == 1");
    assert_eq!(first, Some(("HeadlessChar1".to_string(), char_id)));

    let (recovered_ui, recovered_items) = c2.select_char_and_enter_world(0);
    assert_eq!(recovered_ui.name, "HeadlessChar1");
    assert_eq!(recovered_ui.actor_id, char_id);
    assert_eq!(recovered_ui.loc_x, x0 + 50);
    assert_eq!(recovered_ui.loc_y, y0 - 40);
    assert_eq!(recovered_ui.loc_z, z0);
    assert_eq!(recovered_items, starter_items);

    c2.send_logout_and_expect_success();
    let status2 = server2.shutdown_via_quit();
    assert!(status2.success(), "recovered server shutdown failed: {status2}");
}

#[test]
fn stdin_eof_clean_shutdown_and_wrong_password_rejected_over_live_subprocess() {
    let temp = TempDirGuard::new("eof_and_auth_fail");
    let db_path = temp.path().join("world.sqlite");
    let ready_file = temp.path().join("ready.json");
    let mut server = ChildGuard::spawn(&db_path, &ready_file, &[]);

    // Auto-create headless_1 with TEST_PASSWORD via LoginServer.
    let mut auth_ok = AuthClient::connect(server.ready().auth_port);
    auth_ok.send_auth_gg();
    let (k1, k2) = auth_ok
        .send_auth_login("headless_1", TEST_PASSWORD)
        .expect("initial login succeeds");
    assert_ne!(k1, 0);
    assert_ne!(k2, 0);
    drop(auth_ok);

    // Second login with wrong password must fail with WRONG_PASSWORD (0x03).
    let mut auth_bad = AuthClient::connect(server.ready().auth_port);
    auth_bad.send_auth_gg();
    let fail_code = auth_bad
        .send_auth_login("headless_1", "wrong_pw")
        .expect_err("wrong password must be rejected");
    assert_eq!(fail_code, 0x03);
    drop(auth_bad);

    // Without --allow-direct-zero-auth, direct (0, 0) GameServer login must be rejected cleanly.
    let mut direct_zero_game = GameClient::connect_and_protocol(server.ready().game_port);
    direct_zero_game.send_auth_login("headless_1", 0, 0);
    match direct_zero_game.try_recv_packet() {
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!(
            "expected clean disconnect on direct (0, 0) login without --allow-direct-zero-auth, got {other:?}"
        ),
    }
    drop(direct_zero_game);

    // Closing stdin with --exit-on-stdin-eof must cleanly shut down with exit code 0.
    let status = server.shutdown_via_stdin_eof();
    assert!(
        status.success(),
        "expected clean exit status 0 on stdin EOF, got {status}"
    );
}


#[derive(Debug, Clone)]
struct BotCharInfo {
    x: i32,
    y: i32,
    z: i32,
    actor_id: i32,
    name: String,
    weapon: i32,
    chest: i32,
    title: String,
    clan_id: i64,
    standing: u8,
    dead: u8,
    private_store_type: u8,
}

fn parse_bot_char_info(pkt: &[u8]) -> BotCharInfo {
    assert_eq!(pkt.first().copied(), Some(0x03), "expected CharInfo (0x03)");
    let mut r = PacketReader::new(pkt);
    let x = r.read_d().expect("CharInfo x");
    let y = r.read_d().expect("CharInfo y");
    let z = r.read_d().expect("CharInfo z");
    let _boat = r.read_d().expect("CharInfo boat");
    let actor_id = r.read_d().expect("CharInfo actor_id");
    let name = r.read_s().expect("CharInfo name");
    let _race = r.read_d().expect("CharInfo race");
    let _sex = r.read_d().expect("CharInfo sex");
    let _class = r.read_d().expect("CharInfo class");
    let _hair_all = r.read_d().expect("CharInfo hair all");
    let _head = r.read_d().expect("CharInfo head");
    let weapon = r.read_d().expect("CharInfo weapon");
    let _shield = r.read_d().expect("CharInfo shield");
    let _hands = r.read_d().expect("CharInfo hands");
    let chest = r.read_d().expect("CharInfo chest");
    let _pants = r.read_d().expect("CharInfo pants");
    let _feet = r.read_d().expect("CharInfo feet");
    let _back = r.read_d().expect("CharInfo back");
    let _two_hand = r.read_d().expect("CharInfo two-hand");
    let _hair_slot = r.read_d().expect("CharInfo hair slot");
    let _pvp = r.read_d().expect("CharInfo pvp");
    let _karma = r.read_d().expect("CharInfo karma");
    let _cast = r.read_d().expect("CharInfo cast spd");
    let _atk = r.read_d().expect("CharInfo atk spd");
    let _pvp2 = r.read_d().expect("CharInfo pvp2");
    let _karma2 = r.read_d().expect("CharInfo karma2");
    for _ in 0..8 {
        let _speed = r.read_d().expect("CharInfo speed");
    }
    for _ in 0..4 {
        let _float = r.read_f().expect("CharInfo float");
    }
    let _hair = r.read_d().expect("CharInfo hair");
    let _hair_color = r.read_d().expect("CharInfo hair color");
    let _face = r.read_d().expect("CharInfo face");
    let title = r.read_s().expect("CharInfo title");
    let clan_id = i64::from(r.read_d().expect("CharInfo clan id"));
    let _crest = r.read_d().expect("CharInfo crest");
    let _ally = r.read_d().expect("CharInfo ally");
    let _ally_crest = r.read_d().expect("CharInfo ally crest");
    let _pad = r.read_d().expect("CharInfo pad");
    let standing = r.read_c().expect("CharInfo standing");
    let _running = r.read_c().expect("CharInfo running");
    let _combat = r.read_c().expect("CharInfo combat");
    let dead = r.read_c().expect("CharInfo dead");
    let _invisible = r.read_c().expect("CharInfo invisible");
    let _mount = r.read_c().expect("CharInfo mount");
    let private_store_type = r.read_c().expect("CharInfo private store type");
    BotCharInfo {
        x,
        y,
        z,
        actor_id,
        name,
        weapon,
        chest,
        title,
        clan_id,
        standing,
        dead,
        private_store_type,
    }
}

fn parse_move_to_location(pkt: &[u8]) -> (i32, (i32, i32, i32), (i32, i32, i32)) {
    assert_eq!(pkt.first().copied(), Some(0x01), "expected MoveToLocation (0x01)");
    let mut r = PacketReader::new(pkt);
    let actor = r.read_d().expect("move actor");
    let to = (
        r.read_d().expect("move to x"),
        r.read_d().expect("move to y"),
        r.read_d().expect("move to z"),
    );
    let from = (
        r.read_d().expect("move from x"),
        r.read_d().expect("move from y"),
        r.read_d().expect("move from z"),
    );
    (actor, to, from)
}

#[derive(Clone, Copy, Debug)]
struct BotMove {
    actor_id: i32,
    to: (i32, i32, i32),
    from: (i32, i32, i32),
}

fn parse_relation_changed(pkt: &[u8]) -> (i32, i32) {
    assert_eq!(pkt.first().copied(), Some(0xce), "expected RelationChanged (0xce)");
    let mut r = PacketReader::new(pkt);
    let actor = r.read_d().expect("relation actor");
    let relation = r.read_d().expect("relation bits");
    (actor, relation)
}

/// Seeds one bot account/character with persisted starter gear and a
/// `bot_life_state` row so the native living world restores it on boot.
#[allow(clippy::too_many_arguments)]
fn seed_bot(
    store: &mut WorldStore,
    world: &LoadedWorldData,
    account: &str,
    name: &str,
    class_id: u32,
    level: i32,
    loc: (i32, i32, i32),
    activity: &str,
) -> i64 {
    let (max_hp, max_mp, _) = world.vitals_for(class_id, level.max(1) as u32);
    let id = store
        .create_bot_character(
            account,
            name,
            0,
            0,
            class_id as i32,
            level,
            loc,
            max_hp,
            max_hp,
            max_mp,
            max_mp,
        )
        .expect("create bot character");
    let specs = world.starter_items_for_class(class_id);
    let has_two_handed = specs.iter().any(|spec| {
        spec.equipped
            && world
                .item_wire
                .get(&spec.self_id)
                .is_some_and(|w| w.slot == 14)
            && world
                .static_world
                .get_item_meta(spec.self_id)
                .is_some_and(|m| m.kind.starts_with("Weapon."))
    });
    let mut equip = Vec::new();
    for spec in specs {
        let wire = world.item_wire.get(&spec.self_id);
        let slot = wire.map(|w| w.slot as i32).unwrap_or(0);
        let stackable = wire.map(|w| w.stackable).unwrap_or(false);
        let item_name = wire
            .map(|w| w.name.clone())
            .unwrap_or_else(|| spec.name.clone());
        let created = store
            .add_item(
                id,
                AddItemSpec {
                    self_id: spec.self_id,
                    name: item_name,
                    amount: spec.amount,
                    enchant: 0,
                    slot: 0,
                    stackable,
                },
            )
            .expect("add bot starter item");
        if spec.equipped && !(has_two_handed && slot == 8) {
            if let Some(item) = created.first() {
                equip.push(EquipStateChange {
                    item_id: item.id,
                    equipped: true,
                    slot,
                });
            }
        }
    }
    if !equip.is_empty() {
        store
            .apply_equip_changes(id, &equip)
            .expect("equip bot starter gear");
    }
    store
        .upsert_bot_life_states(&[BotLifeRow {
            character_id: id,
            account_name: account.to_string(),
            character_name: name.to_string(),
            level,
            class_id: 0,
            exp: 0,
            sp: 0,
            adena: 0,
            home_region: Some("human".to_string()),
            current_region: Some("Talking Island".to_string()),
            spot_id: Some(String::new()),
            activity: activity.to_string(),
            phase: "cold".to_string(),
            loc_x: loc.0,
            loc_y: loc.1,
            loc_z: loc.2,
            hp: max_hp,
            max_hp,
            mp: max_mp,
            max_mp,
            party_id: None,
            stats_json: "{}".to_string(),
            updated_at: 0,
        }])
        .expect("persist bot life row");
    id
}

#[test]
fn living_world_bots_visible_in_aoi_and_targetable_over_live_subprocess() {
    let temp = TempDirGuard::new("bots_aoi");
    let db_path = temp.path().join("world.sqlite");
    let ready_file = temp.path().join("ready.json");
    let override_ini = temp.path().join("bots_override.ini");
    fs::write(
        &override_ini,
        "[Database]\ncheckpointIntervalMs = 60000\n\n[BotPopulation]\nenabled = true\nstarterBotsPerRace = 0\nmaxBots = 8\nmaxPlayingPopulation = 8\ngeneratedColdSeedDelayMs = 600000\ngeneratedColdBatchSize = 1\nactivationRadius = 7600\n\n[ClanSimulation]\nenabled = false\n\n[WorldObserver]\nenabled = false\n\n[SevenSigns]\nenabled = false\n\n[Sieges]\nenabled = false\n\n[ClanWars]\nenabled = false\n",
    )
    .expect("write bot population override ini");

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("resolve repo root");
    let world_data =
        LoadedWorldData::load_from_dir(&repo_root.join("data")).expect("load C4 world data");
    let spawn = world_data.default_spawn_for_class(0);
    let starter = world_data.starter_items_for_class(0);
    let expected_weapon = starter
        .iter()
        .filter(|spec| spec.equipped)
        .filter_map(|spec| {
            let wire = world_data.item_wire.get(&spec.self_id)?;
            (wire.slot == 7 || wire.slot == 14).then_some(wire.self_id)
        })
        .next_back()
        .expect("human fighter starter weapon");
    let expected_chest = starter
        .iter()
        .filter(|spec| spec.equipped)
        .filter_map(|spec| {
            let wire = world_data.item_wire.get(&spec.self_id)?;
            (wire.slot == 10 || wire.slot == 15).then_some(wire.self_id)
        })
        .next_back()
        .expect("human fighter starter chest");
    let hunter_loc = (spawn.loc_x + 150, spawn.loc_y + 40, spawn.loc_z);
    let merchant_loc = (spawn.loc_x + 25, spawn.loc_y, spawn.loc_z);
    let far_loc = (spawn.loc_x + 3600, spawn.loc_y, spawn.loc_z);

    let (hunter_id, merchant_id, far_id, clan_id) = {
        let (mut store, _) = WorldStore::open(&db_path).expect("open seeded store");
        store
            .ensure_account("headless_1", TEST_PASSWORD)
            .expect("seed player account");
        let hunter_id = seed_bot(
            &mut store,
            &world_data,
            "bot_pop_hunter",
            "NearbyBot",
            0,
            5,
            hunter_loc,
            "hunting",
        );
        let merchant_id = seed_bot(
            &mut store,
            &world_data,
            "bot_pop_merchant",
            "MerchantBot",
            0,
            5,
            merchant_loc,
            "merchant",
        );
        let far_id = seed_bot(
            &mut store,
            &world_data,
            "bot_pop_far",
            "FarBot",
            0,
            5,
            far_loc,
            "hunting",
        );
        let clan = store
            .create_clan("Wave3Clan", hunter_id)
            .expect("create bot clan");
        drop(store);
        let conn = rusqlite::Connection::open(&db_path).expect("open raw store for titles");
        conn.execute(
            "UPDATE characters SET title = ?1 WHERE id = ?2 OR id = ?3",
            rusqlite::params!["Vanguard", hunter_id, merchant_id],
        )
        .expect("seed bot character titles");
        drop(conn);
        (hunter_id, merchant_id, far_id, clan.id)
    };
    let mut server =
        ChildGuard::spawn_with_config_override(&db_path, &ready_file, Some(&override_ini), &[]);
    let auth_port = server.ready().auth_port;
    let game_port = server.ready().game_port;
    let (mut c1, ui, _items) = login_and_enter_world_via_auth(
        auth_port,
        game_port,
        "headless_1",
        TEST_PASSWORD,
        "HeadlessChar1",
    );
    assert_eq!(ui.loc_x, spawn.loc_x);
    assert_eq!(ui.loc_y, spawn.loc_y);

    // Phase 1: EnterWorld must emit already-hot bots immediately.
    let phase1 = c1.collect_packets_for(Duration::from_secs(3));
    let mut char_infos = Vec::new();
    let mut relations = Vec::new();
    let mut store_messages: Vec<(i32, String, u8)> = Vec::new();
    let mut bot_moves: Vec<BotMove> = Vec::new();
    for pkt in &phase1 {
        match pkt.first().copied() {
            Some(0x03) => char_infos.push(parse_bot_char_info(pkt)),
            Some(0xce) => relations.push(parse_relation_changed(pkt)),
            Some(0x9c) => {
                let mut r = PacketReader::new(pkt);
                let actor = r.read_d().expect("store msg actor");
                let title = r.read_s().expect("store msg title");
                store_messages.push((actor, title, 0x9c));
            }
            Some(0xb9) => {
                let mut r = PacketReader::new(pkt);
                let actor = r.read_d().expect("store buy msg actor");
                let title = r.read_s().expect("store buy msg title");
                store_messages.push((actor, title, 0xb9));
            }
            Some(0x01) => {
                let (actor_id, to, from) = parse_move_to_location(pkt);
                bot_moves.push(BotMove { actor_id, to, from });
            }
            _ => {}
        }
    }

    let hunter_infos: Vec<&BotCharInfo> = char_infos
        .iter()
        .filter(|ci| ci.actor_id == hunter_id as i32)
        .collect();
    assert_eq!(
        hunter_infos.len(),
        1,
        "expected exactly one NearbyBot CharInfo (no duplicates): {char_infos:?}"
    );
    let hunter_ci = hunter_infos[0];
    assert_eq!(hunter_ci.name, "NearbyBot");
    assert_eq!(hunter_ci.title, "Vanguard", "bot CharInfo title from DB");
    assert_eq!(hunter_ci.clan_id, clan_id, "bot CharInfo clan id");
    assert_eq!(hunter_ci.weapon, expected_weapon as i32, "real bot weapon");
    assert_eq!(
        hunter_ci.chest, expected_chest as i32,
        "real bot chest armor"
    );
    assert_eq!((hunter_ci.x, hunter_ci.y, hunter_ci.z), hunter_loc);
    assert_eq!(hunter_ci.standing, 1);
    assert_eq!(hunter_ci.dead, 0);
    assert_eq!(hunter_ci.private_store_type, 0);

    let merchant_infos: Vec<&BotCharInfo> = char_infos
        .iter()
        .filter(|ci| ci.actor_id == merchant_id as i32)
        .collect();
    assert_eq!(
        merchant_infos.len(),
        1,
        "expected exactly one MerchantBot CharInfo (no duplicates)"
    );
    let merchant_ci = merchant_infos[0];
    assert_eq!(merchant_ci.name, "MerchantBot");
    assert_eq!(merchant_ci.title, "Vanguard");
    assert_eq!(merchant_ci.weapon, expected_weapon as i32);
    assert_eq!(merchant_ci.chest, expected_chest as i32);
    assert_eq!((merchant_ci.x, merchant_ci.y, merchant_ci.z), merchant_loc);
    assert_eq!(merchant_ci.standing, 0, "merchant bot is seated");
    assert_eq!(
        merchant_ci.private_store_type, 1,
        "bot merchants are sell stores"
    );

    // Out-of-AoI negative control: FarBot (3600 units away) is never sent.
    assert!(
        char_infos.iter().all(|ci| ci.actor_id != far_id as i32),
        "out-of-AoI FarBot must not receive a CharInfo"
    );
    // Bot clan-leader relation bits arrive alongside CharInfo.
    assert!(
        relations
            .iter()
            .any(|&(actor, bits)| actor == hunter_id as i32 && (bits & 0xC0) == 0xC0),
        "expected clan-leader RelationChanged for NearbyBot: {relations:?}"
    );
    // Merchant bots advertise their private sell store immediately.
    let expected_msg_op: u8 = 0x9c;
    assert!(
        store_messages.iter().any(|(actor, title, op)| {
            *actor == merchant_id as i32 && title == "WTS" && *op == expected_msg_op
        }),
        "expected PrivateStoreMsg for MerchantBot: {store_messages:?}"
    );
    // NearbyBot walks toward its hunting spot: MoveToLocation (0x01) reaches the player.
    assert!(
        bot_moves
            .iter()
            .any(|mv| { mv.actor_id == hunter_id as i32 && mv.to != mv.from }),
        "expected NearbyBot MoveToLocation (0x01): {bot_moves:?}"
    );

    // Give the player Adena for the bot-store purchase (admin bypass).
    c1.send_html_link("admin-give-adena HeadlessChar1 100000");
    let _ = c1.collect_packets_for(Duration::from_millis(900));

    // Phase 2a: Action first click selects the moving hunter bot.
    c1.send_action(hunter_id as i32, hunter_ci.x, hunter_ci.y, hunter_ci.z);
    let hunter_action = c1.collect_packets_for(Duration::from_millis(900));
    let hunter_sel = hunter_action
        .iter()
        .find(|pkt| pkt.first().copied() == Some(0xa6))
        .expect("expected DestSelected (0xa6) for hunter bot");
    let mut hsr = PacketReader::new(hunter_sel);
    assert_eq!(
        hsr.read_d().expect("DestSelected hunter id"),
        hunter_id as i32
    );

    // Phase 2b: Action first click selects the merchant bot (DestSelected + StatusUpdate + RelationChanged).
    c1.send_action(
        merchant_id as i32,
        merchant_loc.0,
        merchant_loc.1,
        merchant_loc.2,
    );
    let action1 = c1.collect_packets_for(Duration::from_millis(900));
    let dest_sel = action1
        .iter()
        .find(|pkt| pkt.first().copied() == Some(0xa6))
        .expect("expected DestSelected (0xa6) for bot target");
    let mut dsr = PacketReader::new(dest_sel);
    assert_eq!(dsr.read_d().expect("DestSelected id"), merchant_id as i32);
    assert!(
        action1.iter().any(|pkt| pkt.first().copied() == Some(0x0e)),
        "expected bot StatusUpdate (0x0e) on selection"
    );
    assert!(
        action1.iter().any(|pkt| pkt.first().copied() == Some(0xce)),
        "expected bot RelationChanged (0xce) on selection"
    );

    // Phase 3: second Action click opens the bot merchant sell store window.
    c1.send_action(
        merchant_id as i32,
        merchant_loc.0,
        merchant_loc.1,
        merchant_loc.2,
    );
    let action2 = c1.collect_packets_for(Duration::from_millis(900));
    let expected_list_op: u8 = 0x9b;
    assert!(
        action2
            .iter()
            .any(|pkt| pkt.first().copied() == Some(expected_msg_op)),
        "expected store message on second click: {:?}",
        action2
            .iter()
            .map(|p| p.first().copied())
            .collect::<Vec<_>>()
    );
    assert!(
        action2
            .iter()
            .any(|pkt| pkt.first().copied() == Some(expected_list_op)),
        "expected bot store list (0x{expected_list_op:02x}) on second click"
    );
    assert!(
        action2.iter().any(|pkt| pkt.first().copied() == Some(0x25)),
        "expected ActionFailed closing the store interaction"
    );
    let list_pkt = action2
        .iter()
        .rev()
        .find(|pkt| pkt.first().copied() == Some(expected_list_op))
        .expect("bot store list packet");
    let (seller_id, list_adena, rows) = parse_private_store_list_sell(list_pkt);
    assert_eq!(seller_id, merchant_id as i32);
    assert_eq!(list_adena, 100_000, "store list reports buyer Adena");
    let row = *rows.first().expect("bot store listing row");
    assert_eq!(row.object_id, merchant_id as i32);
    assert!(row.count >= 1, "bot store has stock: {row:?}");
    assert!(row.price > 0, "bot store row has price: {row:?}");

    // Phase 3b: buy one item from the bot store; verify ItemList/UserInfo/SystemMessage
    // and that the buyer's Adena dropped while the bought item appeared.
    let buy_amount = 1i32;
    let total_price = i64::from(buy_amount) * i64::from(row.price);
    c1.send_private_store_buy(
        merchant_id as i32,
        &[(row.object_id, buy_amount, row.price)],
    );
    let buy_packets = c1.collect_packets_for(Duration::from_millis(1400));
    assert!(
        buy_packets
            .iter()
            .any(|pkt| pkt.first().copied() == Some(0x1b)),
        "expected ItemsList (0x1b) after bot store purchase: {:?}",
        buy_packets
            .iter()
            .map(|p| p.first().copied())
            .collect::<Vec<_>>()
    );
    assert!(
        buy_packets
            .iter()
            .any(|pkt| pkt.first().copied() == Some(0x04)),
        "expected UserInfo (0x04) after bot store purchase"
    );
    assert!(
        buy_packets
            .iter()
            .any(|pkt| pkt.first().copied() == Some(0x64)),
        "expected SystemMessage (0x64) after bot store purchase"
    );
    let items_pkt = buy_packets
        .iter()
        .rev()
        .find(|pkt| pkt.first().copied() == Some(0x1b))
        .expect("post-purchase ItemsList");
    let after_items = parse_items_list(items_pkt);
    let adena_after: i64 = after_items
        .iter()
        .filter(|it| it.self_id == 57)
        .map(|it| i64::from(it.amount))
        .sum();
    assert_eq!(
        adena_after,
        100_000 - total_price,
        "buyer Adena debited by purchase: {after_items:?}"
    );
    let bought_qty: i64 = after_items
        .iter()
        .filter(|it| it.self_id == row.self_id)
        .map(|it| i64::from(it.amount))
        .sum();
    assert!(
        bought_qty >= i64::from(buy_amount),
        "bought item added to buyer inventory: {after_items:?}"
    );

    // Re-open the bot store: the bot's remaining stock is reduced by the purchase.
    c1.send_action(
        merchant_id as i32,
        merchant_loc.0,
        merchant_loc.1,
        merchant_loc.2,
    );
    let reopen = c1.collect_packets_for(Duration::from_millis(900));
    let reopen_list = reopen
        .iter()
        .rev()
        .find(|pkt| pkt.first().copied() == Some(0x9b))
        .expect("reopened bot store list (0x9b)");
    let (_seller, _adena, reopened_rows) = parse_private_store_list_sell(reopen_list);
    let reopened_row = *reopened_rows.first().expect("reopened bot store row");
    assert_eq!(
        reopened_row.count,
        row.count - buy_amount,
        "bot store stock decremented after purchase"
    );
    assert_eq!(reopened_row.price, row.price);

    // Phase 4: an open bot trade makes the class-change busy guard fire.
    c1.send_speak(CHAT_ALL, ".admin", None);
    let admin_html = c1.collect_packets_for(Duration::from_millis(700));
    assert!(
        admin_html
            .iter()
            .any(|pkt| pkt.first().copied() == Some(0x0f)),
        "expected .admin NpcHtml (0x0f)"
    );
    let busy_msg = "You cannot change your class while in combat, trading, or busy.";
    c1.send_html_link("change-class 1");
    let busy_html = c1.collect_packets_for(Duration::from_millis(700));
    assert!(
        busy_html
            .iter()
            .any(|pkt| packet_contains_utf16(pkt, busy_msg)),
        "open bot trade should block class change: {:?}",
        busy_html
            .iter()
            .map(|p| p.first().copied())
            .collect::<Vec<_>>()
    );

    // Phase 4b: player attacks the stationary bot (Attack request 0x0a): Attack 0x05
    // from the player plus a bot StatusUpdate (0x0e) after the hit lands.
    c1.send_attack_request(
        merchant_id as i32,
        merchant_loc.0,
        merchant_loc.1,
        merchant_loc.2,
        0,
    );
    let attack_packets = c1.collect_packets_for(Duration::from_millis(1500));
    let atk = attack_packets
        .iter()
        .find(|pkt| pkt.first().copied() == Some(0x05))
        .expect("expected player Attack (0x05) on bot target");
    let mut ar = PacketReader::new(atk);
    assert_eq!(ar.read_d().expect("Attack src"), ui.actor_id);
    assert_eq!(ar.read_d().expect("Attack dest"), merchant_id as i32);
    assert!(
        attack_packets.iter().any(|pkt| {
            pkt.first().copied() == Some(0x0e)
                && PacketReader::new(pkt).read_d() == Ok(merchant_id as i32)
        }),
        "expected bot StatusUpdate (0x0e) after player hit"
    );

    // Phase 5: leaving AoI (admin teleport) clears the stale bot trade and emits
    // DeleteObject (0x12) for the bots.
    let away_x = spawn.loc_x + 9000;
    let away_y = spawn.loc_y + 9000;
    c1.send_html_link(&format!("admin-teleport {away_x} {away_y} {}", spawn.loc_z));
    let leave = c1.collect_packets_for(Duration::from_millis(1500));
    assert!(
        leave.iter().any(|pkt| pkt.first().copied() == Some(0x28)),
        "expected TeleportToLocation (0x28) after admin teleport"
    );
    let mut deleted: Vec<i32> = leave
        .iter()
        .filter(|pkt| pkt.first().copied() == Some(0x12))
        .filter_map(|pkt| PacketReader::new(pkt).read_d().ok())
        .collect();
    deleted.sort_unstable();
    assert!(
        deleted.contains(&(hunter_id as i32)),
        "expected DeleteObject (0x12) for NearbyBot leaving AoI: {deleted:?}"
    );
    assert!(
        deleted.contains(&(merchant_id as i32)),
        "expected DeleteObject (0x12) for MerchantBot leaving AoI: {deleted:?}"
    );
    assert!(
        leave.iter().all(|pkt| pkt.first().copied() != Some(0x03)),
        "no bot CharInfo should be sent at the empty destination"
    );

    // The stale bot trade must no longer be usable after teleporting away.
    c1.send_private_store_buy(
        merchant_id as i32,
        &[(row.object_id, buy_amount, row.price)],
    );
    let stale_buy = c1.collect_packets_for(Duration::from_millis(700));
    assert!(
        stale_buy
            .iter()
            .any(|pkt| pkt.first().copied() == Some(0x25)),
        "stale bot store purchase after teleport must fail: {:?}",
        stale_buy
            .iter()
            .map(|p| p.first().copied())
            .collect::<Vec<_>>()
    );

    // Stale trade cleared on teleport must no longer block class change.
    c1.send_speak(CHAT_ALL, ".admin", None);
    let _ = c1.collect_packets_for(Duration::from_millis(700));
    c1.send_html_link("change-class 1");
    let after_tp = c1.collect_packets_for(Duration::from_millis(700));
    assert!(
        after_tp
            .iter()
            .all(|pkt| !packet_contains_utf16(pkt, busy_msg)),
        "stale bot trade must not block class change after teleport: {:?}",
        after_tp
            .iter()
            .map(|p| p.first().copied())
            .collect::<Vec<_>>()
    );

    c1.send_logout_and_expect_success();
    let status = server.shutdown_via_quit();
    assert!(
        status.success(),
        "expected clean exit status 0, got {status}"
    );
}
