use super::*;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, UNIX_EPOCH};

const NOW: u64 = 1_800_000_000_000;

fn temp() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("session-widget-test-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct Config(PathBuf);

impl Drop for Config {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn config(records: &[Value]) -> Config {
    let dir = temp();
    fs::create_dir_all(dir.join("sessions")).unwrap();
    fs::create_dir_all(dir.join("projects/p")).unwrap();
    for (i, r) in records.iter().enumerate() {
        fs::write(dir.join(format!("sessions/{i}.json")), r.to_string()).unwrap();
    }
    Config(dir)
}

impl Config {
    fn log(self, id: &str, text: &str) -> Self {
        fs::write(self.0.join(format!("projects/p/{id}.jsonl")), text).unwrap();
        self
    }
    fn log_changed_at(self, id: &str, ms: u64) -> Self {
        let f = fs::File::options().write(true).open(self.0.join(format!("projects/p/{id}.jsonl"))).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_millis(ms)).unwrap();
        self
    }
    fn list(&self) -> Listing {
        list_sessions(&self.0, NOW, |_| true)
    }
    fn row(&self) -> Row {
        let mut rows = self.list().rows;
        assert_eq!(rows.len(), 1);
        rows.remove(0)
    }
}

fn busy(id: &str) -> Value {
    json!({ "pid": 1, "sessionId": id, "cwd": "/w/folder", "name": "Title", "status": "busy", "startedAt": 5, "updatedAt": 9 })
}

fn tool(name: &str, input: Value) -> String {
    json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": name, "input": input }] } }).to_string() + "\n"
}

fn detail(log: &str) -> String {
    config(&[busy("a")]).log("a", log).row().detail
}

#[test]
fn missing_sessions_folder_is_not_recognised() {
    let dir = temp();
    assert_eq!(list_sessions(&dir, NOW, |_| true), Listing { recognised: false, version: None, rows: vec![] });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn empty_sessions_folder_is_recognised_with_no_rows() {
    assert_eq!(config(&[]).list(), Listing { recognised: true, version: None, rows: vec![] });
}

#[test]
fn records_without_pid_and_session_id_are_not_recognised() {
    assert!(!config(&[json!({ "foo": 1 })]).list().recognised);
}

#[test]
fn a_broken_record_hides_only_itself() {
    let c = config(&[busy("a")]);
    fs::write(c.0.join("sessions/broken.json"), "{\"pid\": 4").unwrap();
    fs::write(c.0.join("sessions/notes.txt"), "x").unwrap();
    assert_eq!(c.list().rows.len(), 1);
}

#[test]
fn version_is_that_of_the_newest_record() {
    let c = config(&[
        json!({ "pid": 1, "sessionId": "a", "version": "2.0.0", "startedAt": 1 }),
        json!({ "pid": 2, "sessionId": "b", "version": "2.1.0", "startedAt": 2 }),
    ]);
    assert_eq!(c.list().version.as_deref(), Some("2.1.0"));
}

#[test]
fn dead_process_is_dropped() {
    let c = config(&[json!({ "pid": 1, "sessionId": "a" }), json!({ "pid": 2, "sessionId": "b" })]);
    let rows = list_sessions(&c.0, NOW, |pid| pid != 2).rows;
    assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["a"]);
}

#[test]
fn detail_is_the_task_in_progress() {
    let items = json!({ "items": [{ "content": "Read", "status": "completed" }, { "content": "Write tests", "status": "in_progress" }] });
    let log = tool("update_plan", items) + &tool("Bash", json!({ "description": "List files" }));
    assert_eq!(detail(&log), "Write tests");
    let todos = json!({ "todos": [{ "content": "Fix bug", "status": "in_progress" }] });
    assert_eq!(detail(&tool("TodoWrite", todos)), "Fix bug");
}

#[test]
fn detail_follows_a_task_list_that_advances_without_resending_items() {
    let items = json!({ "items": [{ "content": "One", "status": "in_progress" }, { "content": "Two", "status": "pending" }, { "content": "Three", "status": "pending" }] });
    let base = tool("mcp__t__update_plan", items);
    let advance = tool("mcp__t__update_plan", json!({ "advance": true }));
    assert_eq!(detail(&(base.clone() + &advance)), "Two");
    assert_eq!(detail(&(base.clone() + &tool("mcp__t__update_plan", json!({ "done": [1], "start": 3 })))), "Three");
    let done = base + &advance + &advance + &advance + &tool("Bash", json!({ "description": "Wrap up" }));
    assert_eq!(detail(&done), "Wrap up");
}

#[test]
fn detail_falls_back_to_the_last_tool_description() {
    let log = tool("Bash", json!({ "description": "Old" })) + &tool("Bash", json!({ "description": "Run the tests" }));
    assert_eq!(detail(&log), "Run the tests");
}

#[test]
fn detail_falls_back_to_tool_and_file_name() {
    assert_eq!(detail(&tool("Edit", json!({ "file_path": "/a/b/hero.tsx" }))), "Edit hero.tsx");
    assert_eq!(detail(&tool("Read", json!({ "file_path": "C:\\a\\b\\hero.tsx" }))), "Read hero.tsx");
    assert_eq!(detail(&tool("mcp__x__read_page", json!({}))), "Read page");
}

#[test]
fn a_tool_that_says_nothing_does_not_hide_the_last_one_that_did() {
    let log = tool("Bash", json!({ "description": "Run the tests" })) + &tool("mcp__t__wrap_up", json!({ "recap": "x" }));
    assert_eq!(detail(&log), "Run the tests");
}

#[test]
fn a_long_detail_is_cut_to_its_first_part() {
    for (long, short) in [
        ("Check resize edges, second start and close, and update the README", "Check resize edges"),
        ("Read the description code and the resize support per system", "Read the description code"),
        ("Search and replace the old name, then run every test again", "Search and replace the old name"),
        ("Compile-check the Mac code with the new window settings", "Compile-check the Mac code with the new…"),
        ("Look for the finished build of the application on disk", "Look for the finished build…"),
        ("Fix the total. It is wrong on small screens and in print", "Fix the total"),
        ("Drag and drop a file", "Drag and drop a file"),
        ("Averyveryverylongwordwithoutanyspacesinitatallreally", "Averyveryverylongwordwithoutanyspacesin…"),
    ] {
        assert_eq!(detail(&tool("Bash", json!({ "description": long }))), short);
    }
}

#[test]
fn detail_falls_back_to_the_last_prompt() {
    assert_eq!(detail("{\"type\":\"last-prompt\",\"lastPrompt\":\"fix the bug\"}\n"), "fix the bug");
    assert_eq!(detail(""), "");
}

fn say(text: &str) -> String {
    json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": text }] } }).to_string() + "\n"
}

fn prompt(text: &str) -> String {
    json!({ "type": "user", "message": { "content": text } }).to_string() + "\n"
}

/// What the card shows for a session in this state with this log: need and second line.
fn need(status: &str, waiting_for: &str, log: &str) -> (Status, Option<Need>, String) {
    let mut record = busy("a");
    record["status"] = json!(status);
    record["waitingFor"] = json!(waiting_for);
    let row = config(&[record]).log("a", log).row();
    (row.status, row.need, row.detail)
}

#[test]
fn a_question_shows_itself() {
    let ask = tool("AskUserQuestion", json!({ "questions": [{ "question": "Tea or coffee?" }] }));
    let shown = (Status::Waiting, Some(Need::Question), "Tea or coffee?".to_string());
    assert_eq!(need("waiting", "input needed", &ask), shown);
    let shown = (Status::Waiting, Some(Need::Question), "Has a question for you".to_string());
    assert_eq!(need("waiting", "input needed", &tool("Bash", json!({ "description": "Run" }))), shown);
}

#[test]
fn an_approval_names_what_it_is_for() {
    let old = tool("Bash", json!({ "description": "Old" }));
    for (call, text) in [
        (tool("Bash", json!({ "description": "Run the tests" })), "Approve: Run the tests"),
        (tool("Edit", json!({ "file_path": "/a/hero.tsx" })), "Approve: Edit hero.tsx"),
        (tool("mcp__x__send_mail", json!({})), "Approve: Send mail"),
    ] {
        let shown = (Status::Waiting, Some(Need::Approval), text.to_string());
        assert_eq!(need("waiting", "permission prompt", &(old.clone() + &call)), shown);
    }
    for other in ["sandbox request", "worker request"] {
        let shown = (Status::Waiting, Some(Need::Approval), "Needs your approval".to_string());
        assert_eq!(need("waiting", other, &old), shown);
    }
    let shown = (Status::Waiting, Some(Need::Plan), "Plan ready for your approval".to_string());
    assert_eq!(need("waiting", "permission prompt", &tool("ExitPlanMode", json!({}))), shown);
}

#[test]
fn a_finished_turn_that_asked_something_is_a_question() {
    let boxed = tool("mcp__ccd_turn__wrap_up", json!({ "ask": "Which fix first?", "recap": "x" })) + &say("Done.");
    let question = |text: &str| (Status::Waiting, Some(Need::Question), text.to_string());
    assert_eq!(need("idle", "", &(prompt("go") + &boxed)), question("Which fix first?"));
    assert_eq!(need("idle", "", &(prompt("go") + &say("All done.\n\nShall I push it?"))), question("Shall I push it?"));
    let one_paragraph = say("The tests pass. Shall I push it?");
    assert_eq!(need("idle", "", &one_paragraph), question("Shall I push it?"));

    let idle = (Status::Idle, None, String::new());
    assert_eq!(need("idle", "", &(boxed.clone() + &prompt("the first") + &say("Fixed."))), idle);
    assert_eq!(need("idle", "", &say("Why? Because it was late.")), idle);
    assert_eq!(need("idle", "", &tool("mcp__ccd_turn__wrap_up", json!({ "recap": "x" }))), idle);
}

#[test]
fn a_tool_result_does_not_answer_the_question() {
    let result = json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "content": "ok" }] } });
    let log = tool("mcp__ccd_turn__wrap_up", json!({ "ask": "Which first?" })) + &result.to_string() + "\n" + &say("Done.");
    assert_eq!(need("idle", "", &log).2, "Which first?");
}

#[test]
fn a_session_stopped_by_an_error_says_so() {
    let error = |kind: &str| {
        json!({ "type": "assistant", "isApiErrorMessage": true, "error": kind, "message": { "content": [{ "type": "text", "text": "?" }] } }).to_string() + "\n"
    };
    let stopped = |text: &str| (Status::Waiting, Some(Need::Error), text.to_string());
    assert_eq!(need("idle", "", &error("rate_limit")), stopped("Stopped: usage limit reached"));
    assert_eq!(need("idle", "", &error("invalid_request")), stopped("Stopped by an error"));
    assert_eq!(need("idle", "", &(error("rate_limit") + &prompt("again") + &say("Done."))).1, None);
}

#[test]
fn waiting_and_idle_details_are_fixed() {
    let mut r = busy("a");
    r["status"] = json!("waiting");
    let row = config(&[r.clone()]).row();
    assert_eq!((row.status, row.detail.as_str()), (Status::Waiting, "Waiting for you"));
    r["status"] = json!("idle");
    let row = config(&[r]).log("a", &tool("Bash", json!({ "description": "x" }))).row();
    assert_eq!((row.status, row.detail.as_str()), (Status::Idle, ""));
}

#[test]
fn without_status_a_session_works_only_if_its_log_just_changed() {
    let r = json!({ "pid": 1, "sessionId": "a", "name": "T" });
    let at = |ms| config(&[r.clone()]).log("a", "").log_changed_at("a", ms).row();
    assert_eq!(at(NOW - 5_000).status, Status::Working);
    assert_eq!(at(NOW - 60_000).status, Status::Idle);
    assert_eq!(at(NOW - 60_000).active_at, NOW - 60_000);
    assert_eq!(config(&[r.clone()]).row().status, Status::Idle);
}

#[test]
fn title_falls_back_to_custom_title_then_folder_name() {
    let mut r = busy("a");
    r["name"] = json!("");
    let log = "{\"type\":\"custom-title\",\"customTitle\":\"My title\"}\n";
    assert_eq!(config(&[r.clone()]).log("a", log).row().title, "My title");
    assert_eq!(config(&[r.clone()]).row().title, "folder");
    r["cwd"] = json!("C:\\Users\\me\\site");
    assert_eq!(config(&[r]).row().title, "site");
}

#[test]
fn half_written_last_line_is_skipped() {
    assert_eq!(detail(&(tool("Bash", json!({ "description": "Good" })) + "{\"type\":\"assis")), "Good");
}

#[test]
fn a_tail_that_starts_inside_a_line_or_character_drops_that_line() {
    let good = tool("Bash", json!({ "description": "Good" }));
    for pad in 0..3 {
        // three-byte characters: one of the paddings puts the cut inside one
        let log = "x".repeat(pad) + &"€".repeat(24_000) + "\n" + &good;
        assert_eq!(detail(&log), "Good");
    }
}

#[test]
fn text_is_flattened_and_cut() {
    let mut r = busy("a");
    r["name"] = json!(format!("a\n  <b>é</b>{}", "y".repeat(300)));
    let title = config(&[r]).row().title;
    assert!(title.starts_with("a <b>é</b>yyy"));
    assert_eq!(title.chars().count(), 120);
}

#[test]
fn a_repeated_session_id_keeps_the_newest_record() {
    let c = config(&[
        json!({ "pid": 1, "sessionId": "a", "name": "New", "startedAt": 2 }),
        json!({ "pid": 2, "sessionId": "a", "name": "Old", "startedAt": 1 }),
    ]);
    assert_eq!(c.row().title, "New");
}

#[test]
fn rows_sort_by_status_then_newest_first() {
    let r = |id: &str, status: &str, at: u64| json!({ "pid": 1, "sessionId": id, "name": id, "status": status, "updatedAt": at });
    let c = config(&[r("i", "idle", 9), r("w1", "busy", 1), r("q", "waiting", 5), r("w2", "busy", 2)]);
    assert_eq!(c.list().rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["w2", "w1", "q", "i"]);
}

#[test]
fn a_session_id_that_is_a_path_reads_no_log() {
    let c = config(&[busy("../../secret")]);
    fs::write(c.0.join("secret.jsonl"), tool("Bash", json!({ "description": "leak" }))).unwrap();
    assert_eq!(c.row().detail, "");
}

#[test]
fn own_process_is_alive_and_an_ended_one_is_not() {
    assert!(pid_alive(std::process::id()));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap()).arg("--list").stdout(std::process::Stdio::null()).spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    drop(child);
    assert!(!pid_alive(pid));
}

#[test]
fn a_chosen_order_holds_and_new_chats_come_on_top() {
    let mut idle = busy("idle");
    idle["status"] = json!("idle");
    let shown = |order: &[&str]| -> Vec<String> {
        let mut rows = config(&[busy("a"), busy("b"), idle.clone()]).list().rows;
        arrange(&mut rows, &order.iter().map(|id| id.to_string()).collect::<Vec<_>>());
        rows.into_iter().map(|r| r.id).collect()
    };
    assert_eq!(shown(&[]), ["a", "b", "idle"]);
    assert_eq!(shown(&["idle", "gone", "b", "a"]), ["idle", "b", "a"]);
    assert_eq!(shown(&["idle", "a"]), ["b", "idle", "a"]);
}

#[test]
fn a_row_knows_its_process_and_its_chat_in_the_desktop_app() {
    let mut r = busy("a");
    assert_eq!((config(&[r.clone()]).row().pid, config(&[r.clone()]).row().chat), (1, None));
    r["hostSessionId"] = json!("local_1-a");
    assert_eq!(config(&[r]).row().chat.as_deref(), Some("local_1-a"));
}
