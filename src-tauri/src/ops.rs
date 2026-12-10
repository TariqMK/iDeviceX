// Tracks long-running operations: progress events to the UI and Cancel buttons.

use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Ops {
    tokens: Mutex<HashMap<String, CancellationToken>>,
}

impl Ops {
    pub fn start(&self, id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        self.tokens
            .lock()
            .unwrap()
            .insert(id.to_string(), token.clone());
        token
    }
    pub fn finish(&self, id: &str) {
        self.tokens.lock().unwrap().remove(id);
    }
    pub fn cancel(&self, id: &str) {
        if let Some(t) = self.tokens.lock().unwrap().get(id) {
            t.cancel();
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Progress {
    pub op_id: String,
    /// Amount done. Bytes when `total_bytes` is true, otherwise items or percent.
    pub done: u64,
    /// Total amount, or 0 when unknown.
    pub total: u64,
    pub bytes: bool,
    /// What is happening now, for example "Copying IMG_0001.HEIC".
    pub message: String,
}

/// Sends progress events to the UI, at most 10 a second.
pub struct Reporter {
    app: AppHandle,
    op_id: String,
    last: Mutex<Option<Instant>>,
}

impl Clone for Reporter {
    /// A reporter for the same operation, for use on another thread.
    fn clone(&self) -> Self {
        Self::new(&self.app, &self.op_id)
    }
}

impl Reporter {
    pub fn new(app: &AppHandle, op_id: &str) -> Self {
        Self {
            app: app.clone(),
            op_id: op_id.to_string(),
            last: Mutex::new(None),
        }
    }

    pub fn report(&self, done: u64, total: u64, bytes: bool, message: impl Into<String>) {
        {
            let mut last = self.last.lock().unwrap();
            let now = Instant::now();
            if let Some(t) = *last
                && now.duration_since(t) < Duration::from_millis(100)
                && done < total
            {
                return;
            }
            *last = Some(now);
        }
        self.force(done, total, bytes, message);
    }

    /// Sends an event even if one was sent a moment ago (for step changes).
    pub fn force(&self, done: u64, total: u64, bytes: bool, message: impl Into<String>) {
        let p = Progress {
            op_id: self.op_id.clone(),
            done,
            total,
            bytes,
            message: message.into(),
        };
        let _ = self.app.emit("op-progress", p);
    }
}

pub const CANCELLED: &str = "Cancelled.";
