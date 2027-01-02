//! The HTTP thread never touches a live inventory or runs a game tick.
//! Consume at most one command per tick, and abandon disconnected requests
//! that are still queued behind a checkpoint.
use super::*;
use crate::persistence::bot_clans::tasks::Change;
use std::collections::VecDeque;
use tokio::sync::oneshot;

pub(crate) struct Request {
    pub clan: i64,
    pub id: Option<i64>,
    pub change: Option<Change>, // None is a read-only craft preview.
    pub body: Value,
}
pub(crate) struct Pending {
    pub request: Request,
    pub reply: oneshot::Sender<Value>,
}

#[derive(Default)]
pub(crate) struct Inbox {
    has_work: AtomicBool,
    pending: Mutex<VecDeque<Pending>>,
}
impl Inbox {
    pub fn submit(&self, request: Request) -> Option<oneshot::Receiver<Value>> {
        let mut queue = self.pending.lock().ok()?;
        if queue.len() >= 32 {
            return None;
        }
        let (reply, rx) = oneshot::channel();
        queue.push_back(Pending { request, reply });
        self.has_work.store(true, Ordering::Release);
        Some(rx)
    }
    pub fn take(&self) -> Option<Pending> {
        if !self.has_work.load(Ordering::Acquire) {
            return None;
        }
        let mut queue = self.pending.try_lock().ok()?;
        while let Some(next) = queue.pop_front() {
            if !next.reply.is_closed() {
                self.has_work.store(!queue.is_empty(), Ordering::Release);
                return Some(next);
            }
        }
        self.has_work.store(false, Ordering::Release);
        None
    }
}
