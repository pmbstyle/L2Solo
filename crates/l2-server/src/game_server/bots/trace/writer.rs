//! Single owner of the eight files read by scripts/trace.js. Nothing in
//! this module runs on the world thread.
use super::*;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

const FILES: usize = 8;
pub(super) const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_AGE: Duration = Duration::from_secs(48 * 3600);
const CHECK: Duration = Duration::from_secs(60 * 15);
const BATCH: usize = 64;

pub(super) struct Writer {
    directory: PathBuf,
    started: Instant,
    max: u64,
    size: u64,
    header_needed: bool,
}
impl Writer {
    pub(super) fn new(directory: PathBuf, max: u64) -> Self {
        Self {
            directory,
            started: Instant::now(),
            max,
            size: 0,
            header_needed: true,
        }
    }

    fn path(&self, index: usize) -> PathBuf {
        if index == 0 {
            self.directory.join("decision-trace.jsonl")
        } else {
            self.directory.join(format!("decision-trace.jsonl.{index}"))
        }
    }
    fn remove(path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    pub(super) fn cleanup(&mut self, now: SystemTime) -> io::Result<()> {
        for i in 0..FILES {
            let path = self.path(i);
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if i == 0 {
                        self.size = 0;
                        self.header_needed = true;
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            if !meta.file_type().is_file() {
                return Err(io::Error::other("unexpected decision trace file type"));
            }
            if now.duration_since(meta.modified()?).unwrap_or_default() > MAX_AGE {
                Self::remove(&path)?;
                if i == 0 {
                    self.size = 0;
                    self.header_needed = true;
                }
            } else if i == 0 {
                self.size = meta.len();
                if self.size == 0 {
                    self.header_needed = true;
                }
            }
        }
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        Self::remove(&self.path(FILES - 1))?;
        for i in (0..FILES - 1).rev() {
            match fs::rename(self.path(i), self.path(i + 1)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                other => other?,
            }
        }
        self.size = 0;
        self.header_needed = true;
        Ok(())
    }

    // A batch may straddle the cap. A whole newline-terminated JSON
    // record is always written together with its file header.
    pub(super) fn append(
        &mut self,
        rows: &[Vec<u8>],
        totals: &Totals,
        done: &mut usize,
    ) -> io::Result<()> {
        let path = self.path(0);
        let mut payload = Vec::with_capacity(rows.iter().map(Vec::len).sum::<usize>() + MAX_ROW);
        while *done < rows.len() {
            if self.size
                + rows[*done].len() as u64
                + if self.header_needed {
                    MAX_ROW as u64
                } else {
                    0
                }
                > self.max
                && self.size > 0
            {
                self.rotate()?;
                totals.rotations.fetch_add(1, Relaxed);
            }
            payload.clear();
            if self.header_needed {
                serde_json::to_writer(
                    &mut payload,
                    &json!({"type":"decision_trace_header","v":2,
                    "at":timestamp(),"uptimeMs":self.started.elapsed().as_millis() as u64,"native":true}),
                )?;
                payload.push(b'\n');
            }
            let mut end = *done;
            while end < rows.len()
                && self.size + (payload.len() + rows[end].len()) as u64 <= self.max
            {
                payload.extend_from_slice(&rows[end]);
                end += 1;
            }
            if end == *done {
                return Err(io::Error::other("decision trace record too large"));
            }
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)?
                .write_all(&payload)?;
            self.header_needed = false;
            self.size += payload.len() as u64;
            totals
                .bytes_written
                .fetch_add(payload.len() as u64, Relaxed);
            totals.written.fetch_add((end - *done) as u64, Relaxed);
            *done = end;
        }
        Ok(())
    }
    pub(super) fn run(mut self, rx: Receiver<Vec<u8>>, totals: Arc<Totals>) {
        let mut check = Instant::now();
        let mut rows = Vec::with_capacity(BATCH);
        let mut failed = false;
        loop {
            if check <= Instant::now() {
                if let Err(err) = self.cleanup(SystemTime::now()) {
                    if !failed {
                        eprintln!("[bots] decision trace cleanup failed: {err}");
                    }
                    failed = true;
                }
                check = Instant::now() + CHECK;
            }
            rows.clear();
            match rx.recv_timeout(check.saturating_duration_since(Instant::now())) {
                Ok(row) => rows.push(row),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
            // A busy world publishes bursts across several ticks. Coalesce
            // them off-thread. A disconnected sender flushes immediately.
            let until = Instant::now() + Duration::from_millis(50);
            while rows.len() < BATCH {
                let wait = until.saturating_duration_since(Instant::now());
                if wait.is_zero() {
                    break;
                }
                let Ok(row) = rx.recv_timeout(wait) else {
                    break;
                };
                rows.push(row);
            }
            let mut done = 0;
            let result = (|| {
                if failed {
                    self.cleanup(SystemTime::now())?;
                }
                if self.header_needed {
                    fs::create_dir_all(&self.directory)?;
                }
                self.append(&rows, &totals, &mut done)
            })();
            if let Err(err) = result {
                if !failed {
                    eprintln!("[bots] decision trace write failed: {err}");
                }
                failed = true;
                totals.writer.fetch_add((rows.len() - done) as u64, Relaxed);
            } else {
                failed = false;
            }
            totals.batches.fetch_add(1, Relaxed);
            totals
                .bytes_queued
                .fetch_sub(rows.iter().map(Vec::len).sum::<usize>() as u64, Relaxed);
            totals.queued.fetch_sub(rows.len() as u64, Relaxed);
        }
    }
}
