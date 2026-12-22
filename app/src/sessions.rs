//! Claude's config folder in, card rows out. Claude's files are undocumented and may
//! change in any update, so whatever does not parse is skipped.

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const TAIL: u64 = 65536;
const FRESH_MS: u64 = 10_000;
const MAX_CHARS: usize = 120;

#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Listing {
    pub recognised: bool,
    pub version: Option<String>,
    pub rows: Vec<Row>,
}

#[derive(Serialize, Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Working,
    Waiting,
    Idle,
}

/// What a waiting session needs from the person.
#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Need {
    Question,
    Approval,
    Plan,
    Error,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub status: Status,
    pub need: Option<Need>,
    pub detail: String,
    pub active_at: u64,
    #[serde(skip)]
    pub pid: u32,
    /// The desktop app's own id for this chat.
    #[serde(skip)]
    pub chat: Option<String>,
}

/// Puts the rows in the order the person dragged them into; chats that are not in it yet come on top.
pub fn arrange(rows: &mut [Row], order: &[String]) {
    rows.sort_by_key(|row| order.iter().position(|id| *id == row.id).map_or(0, |i| i + 1));
}

pub fn list_sessions(config: &Path, now_ms: u64, is_alive: impl Fn(u32) -> bool) -> Listing {
    let Ok(files) = fs::read_dir(config.join("sessions")) else { return Listing::default() };
    let mut json_files = 0;
    let mut records: Vec<Value> = Vec::new();
    for path in files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        json_files += 1;
        let record = fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        records.extend(record.filter(|r| r["pid"].is_u64() && r["sessionId"].is_string()));
    }

    let started = |r: &Value| r["startedAt"].as_u64().unwrap_or(0);
    records.sort_by_key(started);
    let mut newest: HashMap<&str, &Value> = HashMap::new();
    for r in &records {
        if u32::try_from(r["pid"].as_u64().unwrap()).is_ok_and(&is_alive) {
            newest.insert(r["sessionId"].as_str().unwrap(), r);
        }
    }

    let mut rows: Vec<Row> = newest.values().map(|r| row(config, r, now_ms)).collect();
    rows.sort_by(|a, b| (a.status, b.active_at, &a.id).cmp(&(b.status, a.active_at, &b.id)));
    Listing {
        recognised: json_files == 0 || !records.is_empty(),
        version: records.last().and_then(|r| r["version"].as_str()).map(String::from),
        rows,
    }
}

fn row(config: &Path, record: &Value, now_ms: u64) -> Row {
    let id = record["sessionId"].as_str().unwrap();
    let log = find_log(config, id);
    let changed = log.as_ref().and_then(|p| {
        let since = p.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(since.as_millis() as u64)
    });
    let status = match record["status"].as_str() {
        Some("busy") => Status::Working,
        Some("waiting") => Status::Waiting,
        Some("idle") => Status::Idle,
        _ if changed.is_some_and(|ms| ms + FRESH_MS >= now_ms) => Status::Working,
        _ => Status::Idle,
    };

    let name = record["name"].as_str().filter(|n| !n.trim().is_empty());
    let lines = log.map_or(Vec::new(), |path| tail(&path));
    let title = name.or_else(|| last_text(&lines, "custom-title", "customTitle")).unwrap_or_else(|| {
        base_name(record["cwd"].as_str().unwrap_or(""))
    });
    let (status, need, detail) = match status {
        Status::Working => (status, None, brief(&doing(&lines))),
        Status::Waiting => {
            let (need, detail) = waiting_for(record["waitingFor"].as_str().unwrap_or(""), &lines);
            (status, need, detail)
        }
        Status::Idle => match left_open(&lines) {
            Some((need, detail)) => (Status::Waiting, Some(need), detail),
            None => (status, None, String::new()),
        },
    };
    Row {
        id: id.into(),
        title: one_line(title),
        status,
        need,
        detail,
        active_at: record["updatedAt"].as_u64().or(changed).or(record["startedAt"].as_u64()).unwrap_or(0),
        pid: record["pid"].as_u64().unwrap_or(0) as u32,
        chat: record["hostSessionId"].as_str().map(String::from),
    }
}

fn find_log(config: &Path, id: &str) -> Option<PathBuf> {
    // The id becomes part of a path.
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return None;
    }
    let file = format!("{id}.jsonl");
    fs::read_dir(config.join("projects")).ok()?.flatten().map(|p| p.path().join(&file)).find(|p| p.is_file())
}

/// The parsed lines in the last 64 KB; a line cut at either end does not count.
fn tail(path: &Path) -> Vec<Value> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(TAIL);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(TAIL).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().unwrap_or_default();
    bytes.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect()
}

fn last_text<'a>(lines: &'a [Value], kind: &str, field: &str) -> Option<&'a str> {
    lines.iter().rev().find(|l| l["type"] == kind)?[field].as_str()
}

fn blocks(line: &Value) -> impl Iterator<Item = &Value> {
    line["message"]["content"].as_array().into_iter().flatten()
}

fn calls(lines: &[Value]) -> Vec<&Value> {
    lines.iter().filter(|l| l["type"] == "assistant").flat_map(blocks).filter(|b| b["type"] == "tool_use").collect()
}

/// `mcp__browser__read_page` as "Read page".
fn tool_name(call: &Value) -> String {
    let name = call["name"].as_str().unwrap_or("").rsplit("__").next().unwrap_or("").replace('_', " ");
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// What a tool call does, when it says so itself.
fn telling(call: &Value) -> Option<String> {
    let input = &call["input"];
    if let Some(description) = input["description"].as_str() {
        return Some(description.into());
    }
    let file = input["file_path"].as_str().or(input["path"].as_str())?;
    Some(format!("{} {}", tool_name(call), base_name(file)))
}

fn doing(lines: &[Value]) -> String {
    let calls = calls(lines);
    if let Some(task) = task_in_progress(&calls) {
        return task.into();
    }
    calls
        .iter()
        .rev()
        .find_map(|call| telling(call))
        .or_else(|| calls.last().map(|call| tool_name(call)))
        .unwrap_or_else(|| last_text(lines, "last-prompt", "lastPrompt").unwrap_or("").into())
}

/// For a session Claude itself marks as waiting; the call it waits on is the last one in the log.
fn waiting_for(reason: &str, lines: &[Value]) -> (Option<Need>, String) {
    let calls = calls(lines);
    let last = calls.last();
    match reason {
        "input needed" => {
            let asked = last.and_then(|call| call["input"]["questions"][0]["question"].as_str());
            (Some(Need::Question), one_line(asked.unwrap_or("Has a question for you")))
        }
        "permission prompt" if last.is_some_and(|call| call["name"] == "ExitPlanMode") => {
            (Some(Need::Plan), "Plan ready for your approval".into())
        }
        "permission prompt" if last.is_some() => {
            let what = last.map(|call| telling(call).unwrap_or_else(|| tool_name(call))).unwrap_or_default();
            (Some(Need::Approval), format!("Approve: {}", brief(&what)))
        }
        "permission prompt" | "sandbox request" | "worker request" => {
            (Some(Need::Approval), "Needs your approval".into())
        }
        _ => (None, "Waiting for you".into()),
    }
}

/// For a session at rest: did its last turn stop on an error, or end by asking the person something?
fn left_open(lines: &[Value]) -> Option<(Need, String)> {
    let prompted = |l: &Value| l["type"] == "user" && !blocks(l).any(|b| b["type"] == "tool_result");
    let turn = &lines[lines.iter().rposition(prompted).map_or(0, |i| i + 1)..];
    let last = turn.iter().rev().find(|l| l["type"] == "assistant")?;
    if last["isApiErrorMessage"] == true {
        let why = if last["error"] == "rate_limit" { "Stopped: usage limit reached" } else { "Stopped by an error" };
        return Some((Need::Error, why.into()));
    }
    // The desktop app shows this question in a box of its own, so the message may not repeat it.
    let boxed = calls(turn).into_iter().rev().find(|c| tool_name(c) == "Wrap up").and_then(|c| c["input"]["ask"].as_str());
    let text = blocks(last).filter_map(|b| b["text"].as_str()).last().unwrap_or("");
    let line = text.trim_end().lines().last().unwrap_or("").trim_matches(['*', '_', ' ']);
    let sentence = [". ", "! ", "? "].iter().filter_map(|end| line.rfind(end)).max().map_or(line, |i| &line[i + 2..]);
    let question = boxed.or(sentence.ends_with('?').then_some(sentence))?;
    Some((Need::Question, one_line(question)))
}

/// The step a session's task list is on. The desktop app's list moves on with
/// `{"advance": true}` or `{"start": n}`, without sending its items again.
fn task_in_progress<'a>(calls: &[&'a Value]) -> Option<&'a str> {
    let items_of = |call: &'a Value| {
        let input = &call["input"];
        let items = input["items"].as_array().or(input["todos"].as_array())?;
        items.iter().any(|i| i["status"].is_string()).then_some(items)
    };
    let (at, items) = calls.iter().enumerate().rev().find_map(|(i, c)| Some((i, items_of(c)?)))?;
    let mut step = items.iter().position(|i| i["status"] == "in_progress");
    for call in calls[at + 1..].iter().filter(|c| c["name"] == calls[at]["name"]) {
        if call["input"]["advance"] == true {
            step = step.map(|s| s + 1);
        } else if let Some(n) = call["input"]["start"].as_u64() {
            step = (n as usize).checked_sub(1);
        }
    }
    items.get(step?)?["content"].as_str()
}

fn base_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_CHARS).collect()
}

/// Long text down to its first part, so it fits the card: up to the first pause, else to whole words.
fn brief(text: &str) -> String {
    const FITS: usize = 40;
    const JOINS: [&str; 10] = ["and", "then", "so", "while", "before", "after", "because", "-", "–", "—"];
    const LOOSE: [&str; 17] = [
        "a", "an", "the", "of", "to", "in", "on", "at", "by", "for", "from", "with", "and", "or", "as", "its", "this",
    ];
    let line = one_line(text);
    if line.chars().count() <= FITS {
        return line;
    }
    let words: Vec<&str> = line.split(' ').collect();
    // Two words or fewer say too little: "Fix and test the login" is not "Fix".
    let end = (3..words.len())
        .find(|&i| JOINS.contains(&words[i]) || words[i].starts_with('(') || words[i - 1].ends_with([',', ';', ':', '.']))
        .unwrap_or(words.len());
    let first = words[..end].join(" ");
    let first = first.trim_end_matches([',', ';', ':', '.']);
    if first.chars().count() <= FITS {
        return first.into();
    }
    let start: String = first.chars().take(FITS - 1).collect();
    // The last word may be half a word, unless a space follows it.
    let whole = if first.chars().nth(FITS - 1) == Some(' ') { &start } else { start.rsplit_once(' ').map_or(&*start, |s| s.0) };
    let mut kept: Vec<&str> = whole.split(' ').collect();
    while kept.len() > 1 && kept.last().is_some_and(|word| LOOSE.contains(word)) {
        kept.pop();
    }
    kept.join(" ") + "…"
}

#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    // SAFETY: plain Win32 calls; the handle is checked before use and closed once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        // An ended process can still be opened while someone holds a handle to it.
        let alive = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        CloseHandle(process);
        alive
    }
}

#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    // 0 and negative numbers address process groups, not a process.
    let Some(pid) = i32::try_from(pid).ok().filter(|p| *p > 0) else { return false };
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH) }
}

#[cfg(test)]
#[path = "sessions_test.rs"]
mod tests;
