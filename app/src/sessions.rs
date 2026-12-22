//! Claude's config folder in, card rows out. Claude's files are undocumented and may
//! change in any update, so whatever does not parse is skipped.

use serde::{Deserialize, Serialize};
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
    /// At rest until a chat it started is done.
    Holding,
    /// At rest, and the person has not looked at it since.
    Finished,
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

/// Where the person talks to it.
#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Code,
    Terminal,
    Cowork,
    /// Claude Code on another computer of the person.
    Remote,
    Cloud,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub status: Status,
    pub need: Option<Need>,
    pub detail: String,
    pub active_at: u64,
    /// It waits, but finished something first that the person has not opened.
    pub unread: bool,
    /// The row of the chat it was started from.
    pub parent: Option<String>,
    /// The title of that chat, also when it is not listed.
    pub from: Option<String>,
    /// That chat goes on when this one is done.
    #[serde(skip)]
    pub awaited: bool,
    #[serde(skip)]
    pub pid: u32,
    /// The desktop app's own id for this chat.
    #[serde(skip)]
    pub chat: Option<String>,
}

/// Puts the rows in the order the person dragged them into; chats that are not in it yet come on top.
/// A chat the person took off the card, with its title to find it back by.
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
pub struct Removed {
    pub id: String,
    pub title: String,
}

impl Row {
    /// What a chat is remembered by: in the desktop app it keeps its id when Claude Code starts a new session in it.
    pub fn lasting_id(&self) -> &str {
        self.chat.as_deref().unwrap_or(&self.id)
    }
}

/// Marks the chats that wait for one they started, and drops those where nothing happens or that
/// the person took off the card.
pub fn settle(rows: &mut Vec<Row>, removed: impl Fn(&Row) -> bool) {
    // One step up the family each time round: the chat a chat waits for can be waiting itself.
    loop {
        let mut found = vec![];
        for (i, row) in rows.iter().enumerate().filter(|(_, row)| matches!(row.status, Status::Idle | Status::Finished)) {
            let busy = |r: &&Row| r.awaited && r.parent.as_ref() == Some(&row.id) && matches!(r.status, Status::Working | Status::Waiting | Status::Holding);
            let awaited: Vec<_> = rows.iter().filter(busy).collect();
            match awaited[..] {
                [] => {}
                [one] => found.push((i, format!("Waiting for {}", one.title))),
                _ => found.push((i, format!("Waiting for {} chats", awaited.len()))),
            }
        }
        if found.is_empty() {
            break;
        }
        for (i, detail) in found {
            rows[i].unread = rows[i].status == Status::Finished;
            (rows[i].status, rows[i].detail) = (Status::Holding, detail);
        }
    }
    rows.retain(|row| row.status != Status::Idle && !removed(row));
    let listed: Vec<String> = rows.iter().map(|row| row.id.clone()).collect();
    for row in rows {
        row.parent = row.parent.take().filter(|id| listed.contains(id));
    }
}

/// The order to keep when the person puts the listed chats in this one: a chat that is not listed
/// now stays behind the one it stood behind.
pub fn reordered(old: &[String], mut ids: Vec<String>) -> Vec<String> {
    for (i, id) in old.iter().enumerate() {
        if !ids.contains(id) {
            let before = i.checked_sub(1).and_then(|i| ids.iter().position(|id| *id == old[i]));
            ids.insert(before.map_or(0, |at| at + 1), id.clone());
        }
    }
    ids
}

/// Puts new chats last and remembers them in `order`; tells whether there were any. A subchat
/// always follows the chat it came from.
pub fn arrange(rows: &mut Vec<Row>, order: &mut Vec<String>) -> bool {
    let place = |row: &Row| order.iter().position(|id| *id == row.id).unwrap_or(usize::MAX);
    let mut rest: Vec<Option<Row>> = std::mem::take(rows).into_iter().map(Some).collect();
    // Every row with its first chat: a family stands where that one was put, or else its first member.
    let mut firsts: Vec<(usize, usize, usize)> = vec![];
    for i in 0..rest.len() {
        let mut first = i;
        for _ in 0..rest.len() {
            let parent = rest[first].as_ref().and_then(|row| row.parent.as_ref());
            let Some(up) = parent.and_then(|id| rest.iter().position(|r| r.as_ref().is_some_and(|r| r.id == *id))) else { break };
            first = up;
        }
        if !firsts.iter().any(|(_, _, f)| *f == first) {
            firsts.push((place(rest[first].as_ref().unwrap()), i, first));
        }
    }
    firsts.sort();
    let mut next: Vec<usize> = firsts.into_iter().rev().map(|(_, _, first)| first).collect();
    while let Some(i) = next.pop() {
        let Some(row) = rest[i].take() else { continue };
        let mut children: Vec<usize> = (0..rest.len()).filter(|c| rest[*c].as_ref().is_some_and(|r| r.parent.as_ref() == Some(&row.id))).collect();
        children.sort_by_key(|c| (place(rest[*c].as_ref().unwrap()), *c));
        next.extend(children.into_iter().rev());
        rows.push(row);
    }
    let known = order.len();
    for row in rows.iter() {
        if !order.contains(&row.id) {
            order.push(row.id.clone());
        }
    }
    let new = order.len() > known;
    // shortcut: a chat that is gone keeps its place until 500 are remembered.
    while order.len() > 500 {
        let Some(gone) = order.iter().position(|id| !rows.iter().any(|row| row.id == *id)) else { break };
        order.remove(gone);
    }
    new
}

/// `asks` tells whether the desktop app has a permission card open in a chat, `started` whether a
/// process has started another one since a moment.
pub fn list_sessions(
    config: &Path,
    now_ms: u64,
    is_alive: impl Fn(u32) -> bool,
    asks: impl Fn(&str) -> bool,
    started: impl Fn(u32, u64) -> bool,
) -> Listing {
    let Ok(files) = fs::read_dir(config.join("sessions")) else { return Listing::default() };
    let mut json_files = 0;
    let mut records: Vec<Value> = Vec::new();
    for path in files.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        json_files += 1;
        let record = fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        records.extend(record.filter(|r| r["pid"].is_u64() && r["sessionId"].is_string()));
    }

    let began = |r: &Value| r["startedAt"].as_u64().unwrap_or(0);
    records.sort_by_key(began);
    let mut newest: HashMap<&str, &Value> = HashMap::new();
    for r in &records {
        if u32::try_from(r["pid"].as_u64().unwrap()).is_ok_and(&is_alive) {
            newest.insert(r["sessionId"].as_str().unwrap(), r);
        }
    }

    let mut rows: Vec<Row> = newest.values().map(|r| row(config, r, now_ms, &asks, &started)).collect();
    rows.sort_by(|a, b| (a.status, b.active_at, &a.id).cmp(&(b.status, a.active_at, &b.id)));
    Listing {
        recognised: json_files == 0 || !records.is_empty(),
        version: records.last().and_then(|r| r["version"].as_str()).map(String::from),
        rows,
    }
}

/// The row of a chat that has no process now, from what a record of it would say.
pub fn asleep(config: &Path, record: &Value, now_ms: u64) -> Row {
    row(config, record, now_ms, &|_| false, &|_, _| true)
}

fn row(
    config: &Path,
    record: &Value,
    now_ms: u64,
    asks: &impl Fn(&str) -> bool,
    started: &impl Fn(u32, u64) -> bool,
) -> Row {
    let pid = record["pid"].as_u64().unwrap_or(0) as u32;
    let id = record["sessionId"].as_str().unwrap();
    let log = find_log(config, id);
    let changed = log.as_ref().and_then(|p| {
        let since = p.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(since.as_millis() as u64)
    });
    let lines = log.map_or(Vec::new(), |path| tail(&path));
    let chat = record["hostSessionId"].as_str();
    let status = match (record["status"].as_str(), turn_over(&lines)) {
        (Some("busy"), _) => Status::Working,
        (Some("waiting"), _) => Status::Waiting,
        (Some("idle" | "shell"), _) => Status::Idle,
        // Older versions record no status. A turn from before this process started died with the previous one.
        (_, Some(false)) if changed >= record["startedAt"].as_u64() => Status::Working,
        (_, None) if changed.is_some_and(|ms| ms + FRESH_MS >= now_ms) => Status::Working,
        _ => Status::Idle,
    };

    let name = record["name"].as_str().filter(|n| !n.trim().is_empty());
    let title = name.or_else(|| last_text(&lines, "custom-title", "customTitle")).unwrap_or_else(|| {
        base_name(record["cwd"].as_str().unwrap_or(""))
    });
    let (status, need, detail) = match status {
        Status::Working => {
            let quiet = changed.is_some_and(|ms| ms + FRESH_MS < now_ms);
            let unrecorded = chat.is_none() && record["status"].is_null() && quiet;
            let asks = || chat.is_some_and(asks) || unrecorded && not_started(&lines, |since| started(pid, since));
            let card = || asks().then(|| waiting_for("permission prompt", &lines));
            let asked = open_dialog(&lines, quiet).map(|(need, detail)| (Some(need), detail)).or_else(card);
            match asked.or_else(|| proposal(&lines, true).map(|(need, detail)| (Some(need), detail))) {
                Some((need, detail)) => (Status::Waiting, need, detail),
                None => (status, None, brief(&doing(&lines))),
            }
        }
        Status::Waiting => {
            let (need, detail) = waiting_for(record["waitingFor"].as_str().unwrap_or(""), &lines);
            (status, need, detail)
        }
        Status::Holding | Status::Finished | Status::Idle => match left_open(&lines).or_else(|| proposal(&lines, false)) {
            Some((need, detail)) => (Status::Waiting, Some(need), detail),
            // At rest itself, while a command it started still runs.
            None if record["status"] == "shell" => (Status::Working, None, brief(&doing(&lines))),
            None => (status, None, String::new()),
        },
    };
    Row {
        id: id.into(),
        title: one_line(title),
        kind: match record["entrypoint"].as_str() {
            Some("local-agent") => Kind::Cowork,
            Some("claude-vscode") => Kind::Code,
            // The name of the desktop app is passed on to whatever its chats start; the chat's id is not.
            _ if chat.is_some() => Kind::Code,
            _ => Kind::Terminal,
        },
        status,
        need,
        detail,
        active_at: record["updatedAt"].as_u64().or(changed).or(record["startedAt"].as_u64()).unwrap_or(0),
        unread: false,
        parent: None,
        from: None,
        awaited: false,
        pid,
        chat: chat.map(String::from),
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

/// Whether Claude has nothing left to do, going by the last thing said; `None` when nothing was.
fn turn_over(lines: &[Value]) -> Option<bool> {
    let said = |l: &&Value| (l["type"] == "user" || l["type"] == "assistant") && l["isMeta"] != true;
    let last = lines.iter().rev().find(said)?;
    if last["type"] == "assistant" {
        let stop = &last["message"]["stop_reason"];
        return Some(last["isApiErrorMessage"] == true || stop.is_string() && stop != "tool_use");
    }
    let own = ["<command-name", "<local-command", "[Request interrupted"];
    Some(prompt_text(last).any(|text| own.iter().any(|start| text.trim_start().starts_with(start))))
}

/// The lines since the last message Claude got, from the person or from Claude Code itself.
fn turn(lines: &[Value]) -> &[Value] {
    let prompted = |l: &Value| l["type"] == "user" && !blocks(l).any(|b| b["type"] == "tool_result");
    &lines[lines.iter().rposition(prompted).map_or(0, |i| i + 1)..]
}

/// The first call of this turn without a result: calls made together are dealt with in order.
fn pending(lines: &[Value]) -> Option<&Value> {
    let turn = turn(lines);
    let done = |call: &Value| turn.iter().flat_map(blocks).any(|b| b["tool_use_id"].is_string() && b["tool_use_id"] == call["id"]);
    calls(turn).into_iter().find(|call| !done(call))
}

/// The site a call of a browser goes to.
fn site(call: &Value) -> Option<String> {
    call["name"].as_str().filter(|name| name.starts_with("mcp__Claude_Browser__") || name.starts_with("mcp__claude-in-chrome__"))?;
    let steps = call["input"]["actions"].as_array().into_iter().flatten().map(|step| &step["input"]);
    let url = std::iter::once(&call["input"]).chain(steps).find_map(|input| input["url"].as_str())?;
    Some(format!("Open {}", url.split_once("://")?.1.split(['/', '?', '#']).next()?))
}

/// Is Claude at a call that should be done or running by now, but is not? Then it waits for a yes.
fn not_started(lines: &[Value], started: impl Fn(u64) -> bool) -> bool {
    let Some(call) = pending(lines) else { return false };
    match call["name"].as_str() {
        Some("Edit" | "Write" | "MultiEdit" | "NotebookEdit") => true,
        // A command runs as a process of its own.
        Some("Bash" | "PowerShell") => {
            let line = lines.iter().rev().find(|l| blocks(l).any(|b| b["id"] == call["id"]));
            line.and_then(|l| epoch_ms(l["timestamp"].as_str()?)).is_some_and(|asked| !started(asked))
        }
        // shortcut: other tools show no sign of running, so they count as work; add them if they ever do.
        _ => false,
    }
}

/// `2026-12-22T10:44:23.123Z` in milliseconds since 1970.
pub fn epoch_ms(iso: &str) -> Option<u64> {
    let n = |from: usize, to: usize| iso.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Counting years from March puts the leap day at the end.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year.checked_sub(1)?, month + 9) };
    let days = (y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + day).checked_sub(719_469)?;
    Some((((days * 24 + n(11, 13)?) * 60 + n(14, 16)?) * 60 + n(17, 19)?) * 1000 + n(20, 23)?)
}

fn what(call: &Value) -> String {
    let what = site(call).or_else(|| telling(call)).unwrap_or_else(|| tool_name(call));
    let what = brief(what.strip_prefix("Request ").unwrap_or(&what));
    let mut letters = what.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Questions Claude does not always report: it calls a session busy while a tool of the desktop app
/// has a dialog open.
fn open_dialog(lines: &[Value], quiet: bool) -> Option<(Need, String)> {
    let call = pending(lines)?;
    let name = call["name"].as_str()?;
    if name == START_SESSION && call["input"]["initiation"] == "offer" {
        let title = call["input"]["title"].as_str().unwrap_or("this");
        return Some((Need::Question, one_line(&format!("New session for \u{201c}{title}\u{201d}?"))));
    }
    if name == "AskUserQuestion" || name == "ExitPlanMode" {
        let (need, detail) = waiting_for(if name == "ExitPlanMode" { "permission prompt" } else { "input needed" }, lines);
        return need.map(|need| (need, detail));
    }
    let app = name.starts_with("mcp__ccd_") && !name.starts_with(TURN_TOOLS);
    let asks = name == "mcp__ccd_directory__change_directory"
        || (app || name.starts_with("mcp__computer-use__") || name.starts_with("mcp__Claude_Browser__"))
            && name.contains("__request_");
    // The app's own tools answer within seconds, unless they ask the person something.
    (asks || app && quiet).then(|| (Need::Approval, format!("Approve: {}", what(call))))
}

const START_SESSION: &str = "mcp__ccd_session__start_session";
/// The app's task list and closing recap.
const TURN_TOOLS: &str = "mcp__ccd_turn__";

/// A card that proposes a new session, until the person starts it, dismisses it or types something else.
/// While Claude is busy it only counts if Claude has nothing left to do but close its turn.
fn proposal(lines: &[Value], busy: bool) -> Option<(Need, String)> {
    lines.iter().enumerate().rev().find_map(|(i, line)| {
        let call = blocks(line).find(|b| b["name"] == START_SESSION && b["input"]["initiation"] == "own_initiative")?;
        let after = &lines[i + 1..];
        let result = after.iter().flat_map(blocks).find(|b| b["tool_use_id"].is_string() && b["tool_use_id"] == call["id"])?;
        let result = result["content"].to_string();
        let task = result.split_once("task_id: ")?.1.split(|c: char| !c.is_alphanumeric() && c != '_').next()?;
        let calls = calls(after);
        let answered = after.iter().any(|l| typed(l) || prompt_text(l).any(|text| text.contains(task)))
            || calls.iter().any(|c| c["input"]["task_id"] == task);
        let closing = |c: &&Value| c["name"].as_str().is_some_and(|n| n.starts_with(TURN_TOOLS) || n == START_SESSION);
        if answered || busy && !calls.iter().all(closing) {
            return None;
        }
        let title = call["input"]["title"].as_str()?;
        Some((Need::Question, one_line(&format!("Start \u{201c}{title}\u{201d}?"))))
    })
}

fn prompt_text(line: &Value) -> impl Iterator<Item = &str> {
    let own = line["type"] == "user" && line["isMeta"] != true;
    let texts = line["message"]["content"].as_str().into_iter().chain(blocks(line).filter_map(|b| b["text"].as_str()));
    texts.filter(move |_| own)
}

/// Did the person write this, or did Claude Code send it by itself?
fn typed(line: &Value) -> bool {
    prompt_text(line).any(|text| {
        let own = text.rsplit("</system-reminder>").next().unwrap_or("").trim();
        !own.is_empty() && !own.starts_with("<task-notification")
    })
}

/// For a session Claude itself marks as waiting.
fn waiting_for(reason: &str, lines: &[Value]) -> (Option<Need>, String) {
    let calls = calls(lines);
    let last = pending(lines).or(calls.last().copied());
    match reason {
        "input needed" => {
            let asked = last.and_then(|call| call["input"]["questions"][0]["question"].as_str());
            (Some(Need::Question), one_line(asked.unwrap_or("Has a question for you")))
        }
        "permission prompt" if last.is_some_and(|call| call["name"] == "ExitPlanMode") => {
            (Some(Need::Plan), "Plan ready for your approval".into())
        }
        "permission prompt" | "sandbox request" | "worker request" => {
            let call = last.filter(|_| reason == "permission prompt");
            (Some(Need::Approval), call.map_or("Needs your approval".into(), |call| format!("Approve: {}", what(call))))
        }
        _ => (None, "Waiting for you".into()),
    }
}

/// For a session at rest: did its last turn stop on an error, or end by asking the person something?
fn left_open(lines: &[Value]) -> Option<(Need, String)> {
    let turn = turn(lines);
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
    let question = boxed.or(sentence.ends_with('?').then_some(sentence)).or_else(|| question_in(text)).or_else(|| request_in(text))?;
    Some((Need::Question, one_line(&question.replace("**", ""))))
}

/// The paragraphs of a message, last one first, without code.
fn paragraphs(text: &str) -> Vec<&str> {
    let prose = text.split("```").step_by(2);
    let mut all: Vec<_> = prose.flat_map(|part| part.split("\n\n")).map(str::trim).filter(|p| !p.is_empty()).collect();
    all.reverse();
    all
}

/// A line without its list mark; `None` for tables, headings and quotes.
fn unlisted(line: &str) -> Option<(bool, &str)> {
    let line = line.trim();
    if line.starts_with(['|', '#', '>']) {
        return None;
    }
    let item = ["- ", "* ", "+ "].iter().find_map(|mark| line.strip_prefix(mark)).or_else(|| {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        (rest.len() < line.len()).then(|| rest.strip_prefix(". ").or(rest.strip_prefix(") "))).flatten()
    });
    Some((item.is_some(), item.unwrap_or(line)))
}

fn sentences(line: &str) -> Vec<&str> {
    let mut start = 0;
    let mut found = vec![];
    for (i, _) in line.match_indices(['.', '!', '?']) {
        let next = line[i + 1..].trim_start_matches(['*', '_']).chars().next();
        if next.is_none_or(char::is_whitespace) {
            found.push(line[start..=i].trim_start_matches(['*', '_', ' ']));
            start = i + 1;
        }
    }
    found
}

/// A question near the end of a message that goes on after it.
fn question_in(text: &str) -> Option<&str> {
    // "Why? Because…" answers itself.
    let asks = |s: &&str| s.ends_with('?') && s.split(' ').count() > 2;
    let paragraphs = paragraphs(text);
    let near = paragraphs.iter().take(2).find_map(|p| {
        let lines: Vec<_> = p.lines().filter_map(unlisted).collect();
        let plain = lines.iter().rev().filter(|l| !l.0).find_map(|l| sentences(l.1).into_iter().rfind(asks));
        // In a list, a question with more text behind it is a heading that text answers.
        plain.or_else(|| lines.iter().filter(|l| l.0).find_map(|l| sentences(l.1).pop().filter(asks).filter(|_| l.1.ends_with(['?', '*']))))
    });
    // Examples may follow, but a question all in bold is the point of the message.
    near.or_else(|| {
        paragraphs.iter().take(4).filter_map(|p| p.strip_prefix("**")?.split_once("**")).map(|(bold, _)| bold).find(asks)
    })
}

/// "Tell me when it is saved": nothing goes on until the person does.
// shortcut: English and Dutch only; add a language's words when someone needs them.
fn request_in(text: &str) -> Option<&str> {
    const ASKS: [&str; 5] = ["tell me", "let me know", "laat me weten", "laat het me weten", "laat het weten"];
    // An offer ("let me know if…"), or something else that will do the telling.
    const NOT: [&str; 7] = ["if", "als", "indien", "mocht", "will", "would", "can"];
    paragraphs(text).into_iter().take(2).flat_map(|p| p.lines().rev().filter_map(unlisted)).filter(|l| !l.0).find_map(|(_, line)| {
        sentences(line).into_iter().rfind(|s| {
            let s = s.to_lowercase();
            ASKS.iter().any(|ask| s.contains(ask)) && !s.split(|c: char| !c.is_alphabetic()).any(|word| NOT.contains(&word))
        })
    })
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
