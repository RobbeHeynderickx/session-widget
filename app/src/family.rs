//! Which chat a chat was started from. The desktop app keeps that in a file of its own for every chat.

use crate::sessions::Row;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const STORE: &str = "claude-code-sessions";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chat {
    session_id: String,
    cli_session_id: Option<String>,
    title: Option<String>,
    #[serde(default)]
    is_archived: bool,
    spawned_from: Option<Origin>,
    forked_from_session_id: Option<String>,
    /// The person moved it to the top level.
    #[serde(default)]
    lineage_detached: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Origin {
    session_id: Option<String>,
    deleted_parent: Option<Deleted>,
    #[serde(default)]
    side_session: bool,
    #[serde(default)]
    user_fork: bool,
    #[serde(default)]
    hand_off: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Deleted {
    session_id: Option<String>,
    title: Option<String>,
}

impl Chat {
    fn parent(&self) -> Option<&str> {
        let spawned = self.spawned_from.as_ref().and_then(|from| from.session_id.as_deref());
        // The app hangs the subchats of a deleted chat under the next one up.
        let deleted = self.deleted().and_then(|chat| chat.session_id.as_deref());
        let forked = self.forked_from_session_id.as_deref().filter(|id| Some(*id) != deleted);
        forked.or(spawned).filter(|id| !self.lineage_detached && *id != self.session_id)
    }

    fn deleted(&self) -> Option<&Deleted> {
        self.spawned_from.as_ref()?.deleted_parent.as_ref()
    }
}

#[derive(Default)]
pub struct Families {
    /// Folders the desktop app may keep its data in.
    apps: Vec<PathBuf>,
    files: HashMap<PathBuf, (SystemTime, Option<Chat>)>,
}

impl Families {
    pub fn new(apps: Vec<PathBuf>) -> Self {
        Self { apps, ..Self::default() }
    }

    /// Takes in the chats that changed; these files can be big.
    pub fn read(&mut self) {
        let mut found = Vec::new();
        for app in &self.apps {
            chat_files(&app.join(STORE), 2, &mut found);
        }
        let mut files = HashMap::new();
        for (file, changed) in found {
            let known = self.files.remove(&file).filter(|(at, _)| *at == changed);
            let read = || (changed, fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()));
            let chat = known.unwrap_or_else(read);
            files.insert(file, chat);
        }
        self.files = files;
    }

    fn chats(&self) -> HashMap<&str, &Chat> {
        self.files.values().filter_map(|(_, chat)| chat.as_ref()).map(|chat| (chat.session_id.as_str(), chat)).collect()
    }

    /// Records for the chats that do not run themselves, but have family on the card that does.
    pub fn asleep(&self, rows: &[Row]) -> Vec<Value> {
        let chats = self.chats();
        let first = |id: &str| {
            let mut id = id.to_string();
            let mut seen = HashSet::new();
            // Two chats that point at each other would go on forever.
            while let Some(parent) = chats.get(id.as_str()).and_then(|c| c.parent()).filter(|p| chats.contains_key(p)) {
                if !seen.insert(id.clone()) {
                    // The same one for everyone in the circle.
                    return seen.into_iter().min().unwrap();
                }
                id = parent.to_string();
            }
            id
        };
        let running: HashSet<&str> = rows.iter().filter_map(|row| row.chat.as_deref()).collect();
        let families: HashSet<String> = running.iter().map(|id| first(id)).collect();
        let asleep = chats.values().filter(|chat| {
            !chat.is_archived && !running.contains(chat.session_id.as_str()) && families.contains(&first(&chat.session_id))
        });
        asleep
            .filter_map(|chat| {
                let id = chat.cli_session_id.as_ref()?;
                Some(json!({ "sessionId": id, "hostSessionId": chat.session_id, "name": chat.title, "status": "idle" }))
            })
            .collect()
    }

    /// Tells every row which chat it came from: the row itself when it is on the card, always its title.
    pub fn link(&self, rows: &mut [Row]) {
        let chats = self.chats();
        let ids: HashMap<String, String> = rows.iter().filter_map(|r| Some((r.chat.clone()?, r.id.clone()))).collect();
        for row in rows {
            if let Some((chat, parent)) = row.chat.as_deref().and_then(|id| chats.get(id)).and_then(|chat| Some((chat, chat.parent()?))) {
                row.parent = ids.get(parent).cloned();
                // The app reports back to the first chat only from these.
                row.awaited = chat.spawned_from.as_ref().is_some_and(|from| from.side_session && !from.user_fork && !from.hand_off);
                row.from = match chats.get(parent) {
                    Some(parent) => parent.title.clone(),
                    None => chat.deleted().and_then(|deleted| deleted.title.clone()),
                };
            }
            row.parent = row.parent.take().filter(|id| ids.values().any(|listed| listed == id));
        }
    }
}

fn chat_files(folder: &Path, depth: u8, files: &mut Vec<(PathBuf, SystemTime)>) {
    for path in fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        let Ok(meta) = fs::metadata(&path) else { continue };
        if meta.is_dir() && depth > 0 {
            chat_files(&path, depth - 1, files);
        } else if path.extension().is_some_and(|e| e == "json") && path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("local_")) {
            files.extend(meta.modified().ok().map(|at| (path, at)));
        }
    }
}

#[cfg(test)]
#[path = "family_test.rs"]
mod tests;
