//! Chats that run elsewhere: on the person's other computers, and in the cloud. The card never goes
//! online; the desktop app keeps the list it shows in its browser storage, and that copy is read here.

use crate::sessions::{Kind, Need, Row, Status};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where the browser engine puts values that are too big for its database.
// shortcut: a list under 64 KB sits in the database itself and is not found; read that too if someone's rows stay away.
const STORE: &str = "IndexedDB/https_claude.ai_0.indexeddb.blob";
const MAX_BYTES: usize = 32 << 20;
/// Older news than this says nothing about what runs now.
const MAX_AGE_MS: u64 = 12 * 3_600_000;

#[derive(Default)]
pub struct Remote {
    /// Folders the desktop app may keep its data in.
    apps: Vec<PathBuf>,
    /// This computer, whose chats the card lists already.
    machine: Option<String>,
    /// Everything stored up to here has been read.
    read: Option<SystemTime>,
    queries: Vec<Value>,
}

impl Remote {
    pub fn new(apps: Vec<PathBuf>, machine: Option<String>) -> Self {
        Self { apps, machine, ..Self::default() }
    }

    /// Takes in the list when the desktop app has stored a new one.
    pub fn read(&mut self) {
        let mut files = Vec::new();
        for app in &self.apps {
            stored(&app.join(STORE), 3, &mut files);
        }
        files.retain(|(changed, _)| self.read.is_none_or(|read| *changed > read));
        files.sort();
        for (changed, file) in files {
            self.read = Some(changed);
            // Other things are stored there too: only the list has queries.
            let mut stored = fs::read(file).ok().and_then(|bytes| decode(&bytes));
            if let Some(Value::Array(queries)) = stored.as_mut().and_then(|v| v.pointer_mut("/clientState/queries")).map(Value::take) {
                self.queries = queries.into_iter().filter(|q| matches!(name(q), Some(CHATS | TASKS))).collect();
            }
        }
    }

    pub fn rows(&self, now_ms: u64) -> Vec<Row> {
        let mut queries: Vec<_> = self.queries.iter().map(|q| (q["state"]["dataUpdatedAt"].as_f64().unwrap_or(0.0) as u64, q)).collect();
        queries.sort_by_key(|(at, _)| *at);
        let mut rows = BTreeMap::new();
        let mut chats = HashMap::new();
        for (at, query) in queries.into_iter().filter(|(at, _)| at + MAX_AGE_MS > now_ms) {
            let data = &query["state"]["data"];
            let age = now_ms.saturating_sub(at) / 60_000;
            let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
            // The same chat can be in several lists: the newest news counts, also that it stopped.
            if name(query) == Some(CHATS) {
                for chat in list(&data["pages"]).iter().flat_map(|page| list(&page["data"])) {
                    let id = chat["id"].as_str().unwrap_or("").to_string();
                    rows.insert(id.clone(), self.chat(&chat, age));
                    chats.insert(id, chat);
                }
            } else {
                for task in list(data) {
                    rows.insert(task["sessionId"].as_str().unwrap_or("").to_string(), cowork(&task, age));
                }
            }
        }
        // A subchat names its parent, also one that is not listed itself.
        let mut rows: Vec<Row> = rows.into_values().flatten().collect();
        for row in &mut rows {
            let Some(chat) = chats.get(&row.id) else { continue };
            row.parent = chat["metadata"]["displayParentSessionId"].as_str().map(String::from);
            let parent = row.parent.as_ref().and_then(|id| chats.get(id));
            row.from = parent.and_then(|chat| chat["title"].as_str()).map(String::from);
        }
        rows
    }

    fn chat(&self, chat: &Value, age: u64) -> Option<Row> {
        let computer = chat["environment_kind"] == "bridge";
        let worker = chat["worker_status"].as_str();
        let archived = chat["session_status"] == "archived" || chat["lifecycle_status"] == "archived";
        let mine = self.machine.as_ref().is_some_and(|machine| {
            chat["tags"].as_array().into_iter().flatten().any(|tag| tag.as_str().and_then(|t| t.strip_prefix("machine-id:")) == Some(machine))
        });
        let runs = chat["connection_status"] == "connected" || !computer && worker.is_some_and(|w| w != "idle");
        if archived || mine || !runs {
            return None;
        }
        let place = if computer { "on another computer" } else { "in the cloud" };
        let (status, need, detail) = match worker {
            Some("running") => (Status::Working, None, format!("{}{}", place[..1].to_uppercase(), &place[1..])),
            Some("requires_action") => (Status::Waiting, None, format!("Waiting for you, {place}")),
            _ if chat["post_turn_summary"]["status_category"] == "need_input" => {
                (Status::Waiting, Some(Need::Question), format!("Has a question for you, {place}"))
            }
            _ if chat["unread"] == true => (Status::Finished, None, "Finished, not opened yet".into()),
            _ => (Status::Idle, None, format!("{}{}", place[..1].to_uppercase(), &place[1..])),
        };
        let kind = if computer { Kind::Remote } else { Kind::Cloud };
        let at = chat["updated_at"].as_str().and_then(crate::sessions::epoch_ms);
        row(&chat["id"], &chat["title"], kind, status, need, dated(detail, status, age), at)
    }
}

const CHATS: &str = "sessions_api_list_sessions";
const TASKS: &str = "cowork-remote-sessions";

fn name(query: &Value) -> Option<&str> {
    query["queryKey"][0].as_str()
}

/// Cowork keeps every task it ever did in this list, so only those at work are shown.
fn cowork(task: &Value, age: u64) -> Option<Row> {
    let (status, detail) = match task["liveStatus"].as_str() {
        _ if task["isArchived"] == true => return None,
        Some("requires_action") => (Status::Waiting, "Waiting for you, in the cloud"),
        _ if task["isRunning"] == true => (Status::Working, "In the cloud"),
        _ => return None,
    };
    let at = task["lastActivityAt"].as_f64().map(|at| at as u64);
    row(&task["sessionId"], &task["title"], Kind::Cowork, status, None, dated(detail.into(), status, age), at)
}

/// The app does not refresh its list all the time, so news that can be old says so.
fn dated(detail: String, status: Status, age: u64) -> String {
    match age {
        _ if !matches!(status, Status::Working | Status::Waiting) => detail,
        0..=1 => detail,
        2..=59 => format!("{detail}, {age} min ago"),
        _ => format!("{detail}, {} h ago", age / 60),
    }
}

fn row(id: &Value, title: &Value, kind: Kind, status: Status, need: Option<Need>, detail: String, at: Option<u64>) -> Option<Row> {
    let id = id.as_str()?.to_string();
    let title = title.as_str().filter(|t| !t.is_empty()).unwrap_or("Claude session").to_string();
    Some(Row { chat: Some(id.clone()), id, title, kind, status, need, detail, active_at: at.unwrap_or(0), parent: None, from: None, awaited: true, pid: 0 })
}

/// The files in a folder and the folders in it, with when they changed.
fn stored(folder: &Path, depth: u8, files: &mut Vec<(SystemTime, PathBuf)>) {
    for path in fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        match fs::metadata(&path) {
            Ok(meta) if meta.is_dir() && depth > 0 => stored(&path, depth - 1, files),
            Ok(meta) if meta.is_file() && meta.len() < MAX_BYTES as u64 => files.extend(meta.modified().ok().map(|at| (at, path))),
            _ => {}
        }
    }
}

/// A value as Chromium stores it: its own mark, compressed, around what V8 wrote.
fn decode(bytes: &[u8]) -> Option<Value> {
    let unpacked;
    let mut bytes = bytes;
    if let [0xff, 17, 2, packed @ ..] = bytes {
        unpacked = unpack(packed)?;
        bytes = &unpacked;
    }
    if let [0xff, _, 0xfe, rest @ ..] = bytes {
        bytes = rest.get(12..)?;
    }
    Reader::new(bytes).value(0)
}

/// Snappy: pieces of plain bytes, and repeats of what came before.
fn unpack(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut from = Reader { bytes, at: 0, objects: vec![] };
    let size = from.number()? as usize;
    if size > MAX_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let tag = from.byte()? as usize;
        let mut little = |count: usize| from.take(count).map(|b| b.iter().rev().fold(0, |n, b| n << 8 | *b as usize));
        let (length, back) = match tag & 3 {
            0 => {
                let length = if tag >> 2 < 60 { tag >> 2 } else { little((tag >> 2) - 59)? };
                out.extend_from_slice(from.take(length + 1)?);
                continue;
            }
            1 => ((tag >> 2 & 7) + 4, tag >> 5 << 8 | little(1)?),
            2 => ((tag >> 2) + 1, little(2)?),
            _ => ((tag >> 2) + 1, little(4)?),
        };
        if back == 0 || back > out.len() {
            return None;
        }
        // Byte by byte: a repeat may run into itself.
        for i in out.len() - back..out.len() - back + length {
            out.push(out[i]);
        }
    }
    (out.len() == size).then_some(out)
}

/// Reads what V8's structured clone writes, as far as JSON can hold it.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// Every object so far: a later one can point back to it.
    objects: Vec<Value>,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes: bytes.strip_prefix(&[0xff]).and_then(|b| b.get(1..)).unwrap_or(&[]), at: 0, objects: vec![] }
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(bytes)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn number(&mut self) -> Option<u32> {
        let mut number = 0u64;
        for shift in (0..35).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return u32::try_from(number).ok();
            }
        }
        None
    }

    fn double(&mut self) -> Option<Value> {
        Some(json!(f64::from_le_bytes(self.take(8)?.try_into().ok()?)))
    }

    fn text(&mut self, tag: u8) -> Option<String> {
        let length = self.number()? as usize;
        let bytes = self.take(length)?;
        Some(match tag {
            b'"' => bytes.iter().map(|b| char::from(*b)).collect(),
            b'c' => String::from_utf16_lossy(&bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()),
            _ => String::from_utf8_lossy(bytes).into(),
        })
    }

    /// The next tag, unless the object ends here.
    fn until(&mut self, end: u8) -> Option<bool> {
        while self.bytes.get(self.at) == Some(&0) {
            self.at += 1;
        }
        let ends = *self.bytes.get(self.at)? == end;
        self.at += usize::from(ends);
        Some(!ends)
    }

    fn properties(&mut self, end: u8, depth: u8) -> Option<Map<String, Value>> {
        let mut map = Map::new();
        while self.until(end)? {
            let key = match self.value(depth)? {
                Value::String(key) => key,
                key => key.to_string(),
            };
            map.insert(key, self.value(depth)?);
        }
        self.number()?;
        Some(map)
    }

    fn value(&mut self, depth: u8) -> Option<Value> {
        // Far deeper than the list goes, and well within the stack.
        if depth > 100 {
            return None;
        }
        let depth = depth + 1;
        let tag = loop {
            match self.byte()? {
                0 => {}
                tag => break tag,
            }
        };
        let simple = match tag {
            b'_' | b'0' | b'-' => Value::Null,
            b'T' => json!(true),
            b'F' => json!(false),
            b'I' => {
                let n = self.number()?;
                json!((n >> 1) as i32 ^ -((n & 1) as i32))
            }
            b'U' => json!(self.number()?),
            b'N' => self.double()?,
            b'Z' => {
                let size = self.number()? as usize >> 1;
                self.take(size)?;
                Value::Null
            }
            b'"' | b'c' | b'S' => json!(self.text(tag)?),
            b'^' => {
                let id = self.number()? as usize;
                self.objects.get(id)?.clone()
            }
            _ => {
                let id = self.objects.len();
                self.objects.push(Value::Null);
                let object = self.object(tag, depth)?;
                self.objects[id] = object.clone();
                object
            }
        };
        Some(simple)
    }

    fn object(&mut self, tag: u8, depth: u8) -> Option<Value> {
        Some(match tag {
            b'o' => Value::Object(self.properties(b'{', depth)?),
            b'A' => {
                let count = self.number()?;
                let items = (0..count).map(|_| self.value(depth)).collect::<Option<_>>()?;
                self.properties(b'$', depth)?;
                self.number()?;
                Value::Array(items)
            }
            b'a' => {
                self.number()?;
                // With gaps: only the items that are there, by number.
                let mut items: Vec<(u32, Value)> =
                    self.properties(b'@', depth)?.into_iter().filter_map(|(key, item)| Some((key.parse().ok()?, item))).collect();
                self.number()?;
                items.sort_by_key(|(at, _)| *at);
                Value::Array(items.into_iter().map(|(_, item)| item).collect())
            }
            b';' => Value::Object(self.properties(b':', depth)?),
            b'\'' => {
                let mut items = vec![];
                while self.until(b',')? {
                    items.push(self.value(depth)?);
                }
                self.number()?;
                Value::Array(items)
            }
            b'D' => self.double()?,
            _ => return None,
        })
    }
}

#[cfg(test)]
#[path = "remote_test.rs"]
mod tests;
