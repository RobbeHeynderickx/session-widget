//! What Claude's session records leave out: which finished chats the person has not looked at yet,
//! and which ones wait on a card of the desktop app. The app writes both in its own log, line by line.

use crate::sessions::{Row, Status};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

#[derive(Default)]
pub struct Watch {
    log: PathBuf,
    /// How far the log has been read; nothing yet, or no log, is `None`.
    read: Option<u64>,
    /// The chat the desktop app has open.
    open: Option<String>,
    /// Permission cards nobody answered yet: request id to chat.
    asks: HashMap<String, String>,
    working: HashSet<String>,
    unseen: HashSet<String>,
    /// Remote chats opened here while the card is there, and how new they were.
    opened: HashMap<String, Option<u64>>,
}

impl Watch {
    pub fn new(log: PathBuf) -> Self {
        Self { log, ..Self::default() }
    }

    /// Takes in what the desktop app has logged since the last time.
    // shortcut: lines written just before the app starts a new log (every 10 MB) are missed; read the old file too if that shows.
    pub fn read_log(&mut self) {
        let Ok(mut file) = File::open(&self.log) else { return };
        let len = file.metadata().map_or(0, |m| m.len());
        let from = self.read.filter(|at| *at <= len).unwrap_or(0);
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(from)).and_then(|_| file.read_to_end(&mut bytes)).is_err() {
            return;
        }
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let first = self.read.replace(from + whole as u64).is_none();
        String::from_utf8_lossy(&bytes[..whole]).lines().for_each(|line| self.line(line.trim_end()));
        if first {
            // Opened some time ago: such a chat can have finished again since.
            self.opened.clear();
        }
    }

    fn line(&mut self, line: &str) {
        let after = |marker: &str| line.split_once(marker).map(|(_, rest)| rest);
        if let Some(chat) = after("Query completed for session ") {
            self.asks.retain(|_, asking| asking != chat);
            self.unseen.insert(chat.into());
        } else if let Some(chat) = after("Sending message to session ") {
            self.asks.retain(|_, asking| asking != chat);
        } else if let Some(chat) = after("setFocusedSession: sessionId=") {
            // Whoever leaves a chat had it in view.
            if let Some(left) = self.open.take() {
                self.unseen.remove(&left);
            }
            self.unseen.remove(chat);
            if chat.starts_with("session_") {
                self.opened.insert(chat.into(), None);
            }
            self.open = (chat != "null").then(|| chat.into());
        } else if let Some(ask) = after("Emitted tool permission request ") {
            if let (Some((id, _)), Some((_, chat))) = (ask.split_once(' '), ask.rsplit_once(" in session ")) {
                self.asks.insert(id.into(), chat.into());
            }
        } else if let Some((id, _)) = after("Received permission response for ").and_then(|rest| rest.split_once(':')) {
            self.asks.remove(id);
        } else if let Some((id, _)) = after("Permission request ").filter(|r| r.ends_with(" aborted")).and_then(|r| r.split_once(' ')) {
            self.asks.remove(id);
        }
    }

    pub fn asks(&self, chat: &str) -> bool {
        self.asks.values().any(|asking| asking == chat)
    }

    /// The app's list of remote chats can lag behind: one opened here since is seen.
    pub fn mark_remote(&mut self, rows: &mut [Row]) {
        for row in rows.iter_mut().filter(|row| row.status == Status::Finished) {
            let Some(seen) = row.chat.as_ref().and_then(|chat| self.opened.get_mut(chat)) else { continue };
            if *seen.get_or_insert(row.active_at) >= row.active_at {
                row.status = Status::Idle;
            }
        }
    }

    /// Whoever clicks a chat on the card goes to look at it, also where no window can be seen to come forward.
    pub fn clicked(&mut self, id: &str) {
        self.unseen.remove(id);
    }

    /// Marks the chats at rest that the person has not seen since they finished.
    pub fn mark(&mut self, rows: &mut [Row], in_front: impl Fn(u32) -> Option<bool>) {
        for row in rows {
            let logged = row.chat.as_ref().filter(|_| self.read.is_some());
            let key = logged.unwrap_or(&row.id);
            if row.status != Status::Idle {
                self.working.insert(row.id.clone());
                continue;
            }
            // No log says when a chat in a terminal finished, so the card has to see it happen.
            if self.working.remove(&row.id) && logged.is_none() {
                self.unseen.insert(key.clone());
            }
            if !self.unseen.contains(key) {
                continue;
            }
            // Where no one can say what is in front, the app's log says at least which chat is open.
            let seen = || in_front(row.pid).unwrap_or(logged.is_some());
            if logged.is_none_or(|chat| self.open.as_ref() == Some(chat)) && seen() {
                self.unseen.remove(key);
            } else {
                row.status = Status::Finished;
                row.detail = "Finished, not opened yet".into();
            }
        }
    }
}

#[cfg(test)]
#[path = "watch_test.rs"]
mod tests;
