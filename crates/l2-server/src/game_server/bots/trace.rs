//! Optional DecisionTrace v2. Calls take a closure: with tracing off
//! the world does not read a clock, build a record, or talk to the writer.
//! Only submit transitions after the owning world has accepted them.
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};
#[cfg(test)]
mod tests;
mod writer;

const MAX_ROW: usize = 1024;
const CAPACITY: usize = 2048;
const RATE: u32 = 256;

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Default)]
struct Totals {
    queued: AtomicU64,
    bytes_queued: AtomicU64,
    written: AtomicU64,
    writer: AtomicU64,
    batches: AtomicU64,
    rotations: AtomicU64,
    bytes_written: AtomicU64,
}
#[derive(Default)]
struct Session {
    tx: Option<SyncSender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
    totals: Arc<Totals>,
    second: u64,
    used: u32,
    details: u32,
    offered: u64,
    rate: u64,
    queue: u64,
    size: u64,
    transport: u64,
}
#[derive(Default)]
pub(super) struct Trace(Option<Box<Session>>);

impl Trace {
    pub(super) fn start(database: &Path) -> Self {
        let Some(parent) = database
            .parent()
            .filter(|_| database != Path::new(":memory:"))
        else {
            return Self::default();
        };
        let (tx, rx) = mpsc::sync_channel(CAPACITY);
        let mut s = Session {
            tx: Some(tx),
            ..Session::default()
        };
        let stats = std::sync::Arc::clone(&s.totals);
        let directory = parent.join("logs");
        match thread::Builder::new()
            .name("bot-decisions".into())
            .spawn(move || writer::Writer::new(directory, writer::MAX_FILE).run(rx, stats))
        {
            Ok(handle) => s.thread = Some(handle),
            Err(e) => eprintln!("[bots] failed to start decision trace: {e}"),
        }
        Trace(Some(Box::new(s)))
    }

    #[inline]
    pub(super) fn enabled(&self) -> bool {
        self.0.is_some()
    }
    #[inline]
    pub(super) fn detailed(&self, bot: i64) -> bool {
        self.enabled() && bot > 0 && (bot as u32).wrapping_mul(2654435761) % 64 == 0
    }

    #[inline]
    pub(super) fn record(&mut self, bot: i64, kind: &'static str, fields: impl FnOnce() -> Value) {
        if kind == "detail" && !self.detailed(bot) {
            return;
        }
        if let Some(s) = self.0.as_mut() {
            let now = timestamp();
            if s.admit(now, kind == "detail") {
                s.send(now, bot, kind, fields());
            }
        }
    }

    pub(super) fn stats(&self) -> Value {
        let Some(s) = &self.0 else {
            return json!({"enabled":false});
        };
        let t = &s.totals;
        let writer = t.writer.load(Relaxed);
        let refused = s.rate + s.queue + s.size + s.transport;
        json!({"enabled":true,"queued":t.queued.load(Relaxed),"bytes":t.bytes_queued.load(Relaxed),
                "offered":s.offered,"sent":s.offered-refused,"batches":t.batches.load(Relaxed),
                "written":t.written.load(Relaxed),"bytesWritten":t.bytes_written.load(Relaxed),
                "rotations":t.rotations.load(Relaxed),"dropped":refused+writer,
                "drops":{"rate":s.rate,"queue":s.queue,"size":s.size,"transport":s.transport,"writer":writer}})
    }
    pub(super) fn finish(&mut self) {
        if let Some(s) = self.0.as_mut() {
            drop(s.tx.take());
            if let Some(handle) = s.thread.take()
                && handle.join().is_err()
            {
                eprintln!("[bots] decision trace writer stopped unexpectedly");
            }
        }
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Session {
    fn admit(&mut self, at: u64, detail: bool) -> bool {
        self.offered += 1;
        if self.second != at / 1000 {
            self.second = at / 1000;
            self.used = 0;
            self.details = 0;
        }
        if self.used >= RATE || detail && self.details >= RATE / 4 {
            self.rate += 1;
            return false;
        }
        let reserved = if detail { CAPACITY / 4 } else { 0 };
        if self.totals.queued.load(Relaxed) >= (CAPACITY - reserved) as u64 {
            self.queue += 1;
            return false;
        }
        true
    }
    fn send(&mut self, at: u64, bot: i64, kind: &'static str, mut fields: Value) {
        let Some(tx) = &self.tx else {
            self.transport += 1;
            return;
        };
        let Some(row) = fields.as_object_mut() else {
            self.size += 1;
            return;
        };
        for (key, field) in row.iter_mut() {
            if let Value::String(text) = field {
                let limit = if matches!(key.as_str(), "site" | "wishKey" | "errandKey") {
                    96
                } else {
                    64
                };
                if let Some((cut, _)) = text.char_indices().nth(limit) {
                    text.truncate(cut);
                }
            }
        }
        row.insert("v".into(), 2.into());
        row.insert("at".into(), at.into());
        row.insert("thread".into(), "main".into());
        row.insert("kind".into(), kind.into());
        if bot > 0 {
            row.insert("bot".into(), bot.into());
        }
        let Ok(mut bytes) = serde_json::to_vec(row) else {
            self.size += 1;
            return;
        };
        bytes.push(b'\n');
        if bytes.len() > MAX_ROW {
            self.size += 1;
            return;
        }
        let len = bytes.len() as u64;
        self.totals.bytes_queued.fetch_add(len, Relaxed);
        self.totals.queued.fetch_add(1, Relaxed);
        if let Err(err) = tx.try_send(bytes) {
            self.totals.queued.fetch_sub(1, Relaxed);
            self.totals.bytes_queued.fetch_sub(len, Relaxed);
            match err {
                TrySendError::Full(_) => self.queue += 1,
                TrySendError::Disconnected(_) => self.transport += 1,
            }
        } else {
            self.used += 1;
            self.details += u32::from(kind == "detail");
        }
    }
}

impl Trace {
    pub(super) fn formed(&mut self, id: &str, members: &[i64], reason: &str) {
        if let Some(&bot) = members.first() {
            self.record(
                bot,
                "party",
                || json!({"party":id,"phase":"formed","members":members.len(),"reason":reason}),
            );
        }
    }
    pub(super) fn dissolved(&mut self, id: &str, bot: i64, reason: &str) {
        self.record(
            bot,
            "party",
            || json!({"party":id,"phase":"dissolved","outcome":"ended","reason":reason}),
        );
    }
}
