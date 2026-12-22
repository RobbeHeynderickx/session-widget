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
        list_sessions(&self.0, NOW, |_| true, |_| false, |_, _| true)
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
    assert_eq!(list_sessions(&dir, NOW, |_| true, |_| false, |_, _| true), Listing { recognised: false, version: None, rows: vec![] });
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
    let rows = list_sessions(&c.0, NOW, |pid| pid != 2, |_| false, |_, _| true).rows;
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
    let old = call("old", "Bash", json!({ "description": "Old" })) + &result("old", "ok");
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
fn a_chosen_order_holds_and_new_chats_come_last() {
    let mut idle = busy("idle");
    idle["status"] = json!("idle");
    let shown = |order: &[&str]| -> Vec<String> {
        let mut rows = config(&[busy("a"), busy("b"), idle.clone()]).list().rows;
        arrange(&mut rows, &mut order.iter().map(|id| id.to_string()).collect());
        rows.into_iter().map(|r| r.id).collect()
    };
    assert_eq!(shown(&[]), ["a", "b", "idle"]);
    assert_eq!(shown(&["idle", "gone", "b", "a"]), ["idle", "b", "a"]);
    assert_eq!(shown(&["idle", "a"]), ["idle", "a", "b"]);
}

#[test]
fn chats_keep_the_order_they_came_in() {
    let c = config(&[busy("a"), busy("b"), busy("c")]);
    let mut order = vec![];
    let mut shown = |ids: &[&str]| {
        let mut all = c.list().rows;
        let mut rows: Vec<Row> = ids.iter().map(|id| all.remove(all.iter().position(|r| r.id == *id).unwrap())).collect();
        let new = arrange(&mut rows, &mut order);
        (rows.into_iter().map(|r| r.id).collect::<Vec<_>>().join(" "), new)
    };
    assert_eq!(shown(&["b"]), ("b".into(), true));
    assert_eq!(shown(&["a", "b"]), ("b a".into(), true));
    assert_eq!(shown(&["c", "a"]), ("a c".into(), true));
    assert_eq!(shown(&["a", "b", "c"]), ("b a c".into(), false), "one that comes back takes its own place");
}

#[test]
fn the_remembered_order_forgets_chats_that_are_gone_before_listed_ones() {
    let mut rows = config(&[busy("a"), busy("new")]).list().rows;
    let mut order: Vec<String> = ["a".into()].into_iter().chain((0..499).map(|i| format!("gone{i}"))).collect();
    assert!(arrange(&mut rows, &mut order));
    assert_eq!((order.len(), order[0].as_str(), order[1].as_str(), order[499].as_str()), (500, "a", "gone1", "new"));
}

#[test]
fn a_row_knows_its_process_and_its_chat_in_the_desktop_app() {
    let mut r = busy("a");
    assert_eq!((config(&[r.clone()]).row().pid, config(&[r.clone()]).row().chat), (1, None));
    r["hostSessionId"] = json!("local_1-a");
    assert_eq!(config(&[r]).row().chat.as_deref(), Some("local_1-a"));
}

fn call(id: &str, name: &str, input: Value) -> String {
    json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] } }).to_string() + "\n"
}

fn result(id: &str, text: &str) -> String {
    json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": id, "content": [{ "type": "text", "text": text }] }] } }).to_string() + "\n"
}

fn working(need: (Status, Option<Need>, String)) -> bool {
    need.0 == Status::Working
}

#[test]
fn an_approval_names_the_call_that_waits_not_the_last_one() {
    let log = call("1", "Bash", json!({ "description": "Run it" })) + &call("2", "Grep", json!({})) + &result("2", "ok");
    assert_eq!(need("waiting", "permission prompt", &log).2, "Approve: Run it");
    // A call that never got an answer, because the person stopped it, is not what waits now.
    let log = call("0", "Bash", json!({ "description": "Stopped" })) + &prompt("go on") + &log;
    assert_eq!(need("waiting", "permission prompt", &log).2, "Approve: Run it");
}

const PROPOSED: &str = "Proposed \"Publish it\" (task_id: task_92a). The user sees a card.";

fn proposed() -> String {
    let input = json!({ "initiation": "own_initiative", "title": "Publish it" });
    prompt("go") + &call("p", "mcp__ccd_session__start_session", input) + &result("p", PROPOSED)
}

#[test]
fn a_proposed_session_is_a_question_from_the_moment_its_card_is_up() {
    let shown = (Status::Waiting, Some(Need::Question), "Start \u{201c}Publish it\u{201d}?".to_string());
    let ended = proposed() + &call("w", "mcp__ccd_turn__wrap_up", json!({ "recap": "x" })) + &result("w", "ok") + &say("Your call.");
    assert_eq!(need("busy", "", &proposed()), shown);
    assert_eq!(need("busy", "", &ended), shown);
    assert_eq!(need("idle", "", &ended), shown);
    // A message Claude Code sent itself does not answer it.
    let note = "<task-notification>done</task-notification>";
    assert_eq!(need("idle", "", &(ended.clone() + &prompt(note) + &say("Noted."))), shown);
    // Claude went on with something else meanwhile.
    assert!(working(need("busy", "", &(proposed() + &call("b", "Bash", json!({}))))));
}

#[test]
fn an_answered_proposal_is_no_question() {
    let started = "<system-reminder>\nThe user started your proposal task_92a\n</system-reminder>";
    let dismissed = call("d", "mcp__ccd_session__dismiss_task", json!({ "task_id": "task_92a" })) + &result("d", "ok");
    for after in [prompt(started), prompt("no thanks"), prompt("<system-reminder>x</system-reminder>\nno thanks"), dismissed] {
        assert_eq!(need("idle", "", &(proposed() + &after + &say("Done."))).0, Status::Idle, "{after}");
        assert!(working(need("busy", "", &(proposed() + &after))), "{after}");
    }
    let refused = call("p", "mcp__ccd_session__start_session", json!({ "initiation": "own_initiative", "title": "x" })) + &result("p", "Refused");
    assert!(working(need("busy", "", &refused)));
}

#[test]
fn a_dialog_of_the_desktop_app_waits_though_claude_says_busy() {
    let asks = |name: &str, input: Value| need("busy", "", &call("1", name, input));
    let approve = |text: &str| (Status::Waiting, Some(Need::Approval), text.to_string());
    assert_eq!(asks("mcp__computer-use__request_access", json!({})), approve("Approve: Access"));
    assert_eq!(asks("mcp__ccd_directory__change_directory", json!({ "path": "/w/shop" })), approve("Approve: Change directory shop"));
    let offer = asks("mcp__ccd_session__start_session", json!({ "initiation": "offer", "title": "Publish it" }));
    assert_eq!(offer, (Status::Waiting, Some(Need::Question), "New session for \u{201c}Publish it\u{201d}?".to_string()));

    let ask = json!({ "questions": [{ "question": "Tea or coffee?" }] });
    assert_eq!(asks("AskUserQuestion", ask), (Status::Waiting, Some(Need::Question), "Tea or coffee?".to_string()));
    assert_eq!(asks("ExitPlanMode", json!({})).1, Some(Need::Plan));

    let answered = call("1", "mcp__computer-use__request_access", json!({})) + &result("1", "ok");
    assert!(working(need("busy", "", &answered)));
    assert!(working(asks("mcp__shop__request_refund", json!({}))));
}

#[test]
fn any_other_app_tool_waits_for_the_person_once_it_takes_long() {
    let row = |name: &str, age: u64| config(&[busy("a")]).log("a", &call("1", name, json!({}))).log_changed_at("a", NOW - age).row();
    let slow = row("mcp__ccd_session_mgmt__set_session_effort", 11_000);
    assert_eq!((slow.need, slow.detail.as_str()), (Some(Need::Approval), "Approve: Set session effort"));
    assert_eq!(row("mcp__ccd_session_mgmt__set_session_effort", 2_000).status, Status::Working);
    assert_eq!(row("Bash", 11_000).status, Status::Working);
    // The app's task list never asks anything.
    assert_eq!(row("mcp__ccd_turn__update_plan", 11_000).status, Status::Working);
}

#[test]
fn a_card_of_the_desktop_app_is_an_approval() {
    let mut record = busy("a");
    record["hostSessionId"] = json!("local_a");
    let shown = |asks: bool, log: &str| {
        let c = config(&[record.clone()]).log("a", log);
        let row = list_sessions(&c.0, NOW, |_| true, |chat| asks && chat == "local_a", |_, _| true).rows.remove(0);
        (row.status, row.need, row.detail)
    };
    let approve = |text: &str| (Status::Waiting, Some(Need::Approval), text.to_string());
    let batch = json!({ "actions": [{ "name": "resize", "input": {} }, { "name": "navigate", "input": { "url": "https://www.example.com/a?b" } }] });
    for (name, input, text) in [
        ("mcp__Claude_Browser__navigate", json!({ "url": "https://www.example.com/a?b" }), "Approve: Open www.example.com"),
        ("mcp__Claude_Browser__browser_batch", batch, "Approve: Open www.example.com"),
        ("mcp__claude-in-chrome__navigate", json!({ "url": "https://www.example.com/" }), "Approve: Open www.example.com"),
        ("mcp__Claude_Browser__find", json!({ "query": "x" }), "Approve: Find"),
        ("Bash", json!({ "description": "Run it" }), "Approve: Run it"),
    ] {
        assert_eq!(shown(true, &call("1", name, input.clone())), approve(text));
        assert!(working(shown(false, &call("1", name, input))), "{name}");
    }
    let ask = call("1", "AskUserQuestion", json!({ "questions": [{ "question": "Tea?" }] }));
    assert_eq!(shown(true, &ask).1, Some(Need::Question));
}

#[test]
fn a_question_with_more_text_after_it_is_still_a_question() {
    let asked = |text: &str| need("idle", "", &say(text)).2;
    assert_eq!(asked("Done.\n\nWhere are the two files? You can also drag them in again."), "Where are the two files?");
    assert_eq!(asked("**Shall I push it now?**\n\nI would wait for the review."), "Shall I push it now?");
    assert_eq!(asked("Do you want A or B?\n\n- A is fast.\n- B is cheap."), "Do you want A or B?");
    for no_question in [
        "Shall I push it now?\n\nI did, as you asked.\n\nAll tests pass.",
        "The name is the question it answers.\n\n- **Is it left to build?** The last list says so.",
        "It shows \"Shall I push it now?\" in orange.",
        "It asks (shall I push it now?) and waits.",
        "```\nshall I push it now? yes\n```",
        "| a | is it done yet? | b |",
        "See https://example.com/a?b=1 for more.",
    ] {
        assert_eq!(asked(no_question), "", "{no_question}");
    }
}

#[test]
fn without_status_the_log_tells_whether_the_turn_is_over() {
    let said = |stop: Value| {
        json!({ "type": "assistant", "message": { "stop_reason": stop, "content": [{ "type": "text", "text": "Ok." }] } }).to_string() + "\n"
    };
    let shown = |log: &str, started: u64| {
        let r = json!({ "pid": 1, "sessionId": "a", "name": "T", "startedAt": started });
        let row = config(&[r]).log("a", log).log_changed_at("a", NOW - 60_000).row();
        (row.status, row.need)
    };
    let run = prompt("go") + &call("1", "Bash", json!({}));
    let ask = prompt("go") + &call("1", "AskUserQuestion", json!({ "questions": [{ "question": "Tea?" }] }));
    let plan = prompt("go") + &call("1", "ExitPlanMode", json!({}));
    assert_eq!(shown(&run, 1), (Status::Working, None));
    assert_eq!(shown(&(run.clone() + &result("1", "ok")), 1), (Status::Working, None));
    assert_eq!(shown(&prompt("go"), 1), (Status::Working, None));
    assert_eq!(shown(&ask, 1), (Status::Waiting, Some(Need::Question)));
    assert_eq!(shown(&plan, 1), (Status::Waiting, Some(Need::Plan)));
    assert_eq!(shown(&(run.clone() + &said(json!("end_turn"))), 1), (Status::Idle, None));
    assert_eq!(shown(&(run.clone() + &said(Value::Null)), 1), (Status::Working, None));
    for own in ["<command-name>/clear</command-name>", "<local-command-stdout>x", "[Request interrupted by user]"] {
        assert_eq!(shown(&(run.clone() + &prompt(own)), 1), (Status::Idle, None), "{own}");
    }
    assert_eq!(shown(&run, NOW - 30_000), (Status::Idle, None), "reopened: that turn died with its process");
}

#[test]
fn a_row_says_where_its_chat_is() {
    let kind = |entrypoint: &str, host: Option<&str>| {
        let mut r = busy("a");
        r["entrypoint"] = json!(entrypoint);
        r["hostSessionId"] = json!(host);
        config(&[r]).row().kind
    };
    assert_eq!(kind("claude-desktop", Some("local_a")), Kind::Code);
    assert_eq!(kind("claude-vscode", None), Kind::Code);
    assert_eq!(kind("cli", None), Kind::Terminal);
    assert_eq!(kind("claude-desktop", None), Kind::Terminal, "started by a command in a desktop chat, which passes its name on");
    assert_eq!(kind("local-agent", Some("local_a")), Kind::Cowork);
}

#[test]
fn a_question_before_a_list_of_examples_or_among_them_counts() {
    let asked = |text: &str| need("idle", "", &say(text)).2;
    let listed = "In short:\n\n- **What it is for** \u{2014} what does it solve?\n- **The stack**, if you have one.\n\nOnce I have that, I'll start.";
    assert_eq!(asked(listed), "What it is for \u{2014} what does it solve?");
    assert_eq!(asked("1. Which colour do you want?\n2. Which size do you want?\n\nThen I'll start."), "Which colour do you want?");
    let bold = "I need one thing:\n\n**What should it do?** A sentence or two.\n\nFor example: a list.\n\nThen I'll start.";
    assert_eq!(asked(bold), "What should it do?");
    assert_eq!(asked("**Is it fast?** Yes.\n\nOne.\n\nTwo.\n\nThree.\n\nFour."), "");
    assert_eq!(asked("Sell only now and then? Then a note will do.\n\nOne.\n\nTwo."), "");
}

#[test]
fn a_request_to_report_back_waits_for_the_person() {
    let asked = |text: &str| need("idle", "", &say(text));
    let shown = |text: &str| (Status::Waiting, Some(Need::Question), text.to_string());
    assert_eq!(asked("Fill in the key.\n\nWhen that's saved, tell me. I'll go on then."), shown("When that's saved, tell me."));
    assert_eq!(asked("Put it in `.env`, save it, and let me know."), shown("Put it in `.env`, save it, and let me know."));
    assert_eq!(asked("Laat me weten welke je kiest."), shown("Laat me weten welke je kiest."));
    for no_request in [
        "Let me know if you want it shorter.",
        "If you meant the other one, tell me and I'll stop.",
        "Laat het me weten als er iets niet klopt.",
        "The build runs; a watch will tell me when it's done.",
        "Tell me when it is saved.\n\nDone since.\n\nAll good.",
    ] {
        assert_eq!(asked(no_request).0, Status::Idle, "{no_request}");
    }
}

#[test]
fn without_status_a_call_that_never_started_waits_for_approval() {
    // 2027-01-15T08:00:00Z is NOW.
    let called = |name: &str| {
        let mut line: Value = serde_json::from_str(&call("1", name, json!({ "description": "Run it", "file_path": "/a/b.rs" }))).unwrap();
        line["timestamp"] = json!("2027-01-15T07:59:00.500Z");
        prompt("go") + &line.to_string() + "\n"
    };
    let shown = |name: &str, host: Option<&str>, child_from: Option<u64>, changed: u64| {
        let r = json!({ "pid": 7, "sessionId": "a", "name": "T", "startedAt": 1, "hostSessionId": host });
        let c = config(&[r]).log("a", &called(name)).log_changed_at("a", changed);
        let started = |pid: u32, since: u64| pid == 7 && child_from.is_some_and(|at| at >= since);
        let row = list_sessions(&c.0, NOW, |_| true, |_| false, started).rows.remove(0);
        (row.status, row.need)
    };
    let approval = (Status::Waiting, Some(Need::Approval));
    let working = (Status::Working, None);
    let quiet = NOW - 59_000;
    assert_eq!(shown("Bash", None, None, quiet), approval);
    assert_eq!(shown("Bash", None, Some(NOW - 600_000), quiet), approval, "a helper from long before is not the command");
    assert_eq!(shown("Bash", None, Some(NOW - 59_400), quiet), working);
    assert_eq!(shown("Edit", None, Some(NOW - 59_400), quiet), approval, "an edit takes no time");
    assert_eq!(shown("Bash", None, None, NOW - 2_000), working, "too early to tell");
    assert_eq!(shown("mcp__x__send", None, None, quiet), working, "nothing shows whether this one runs");
    assert_eq!(shown("Bash", Some("local_a"), None, quiet), working, "the app's log is surer");
}

#[test]
fn subchats_follow_the_chat_they_came_from() {
    let mut idle = busy("p");
    idle["status"] = json!("idle");
    let records = [busy("a"), busy("b"), idle, busy("c1"), busy("c2"), busy("cc")];
    let shown = |order: &[&str]| -> String {
        let mut rows = config(&records).list().rows;
        for (child, parent) in [("c1", "p"), ("c2", "p"), ("cc", "c1")] {
            rows.iter_mut().find(|r| r.id == child).unwrap().parent = Some(parent.into());
        }
        arrange(&mut rows, &mut order.iter().map(|id| id.to_string()).collect());
        rows.into_iter().map(|r| r.id).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(shown(&[]), "a b p c1 cc c2", "a working subchat takes its idle parent along");
    assert_eq!(shown(&["b", "p", "a", "c2", "c1", "cc"]), "b p c2 c1 cc a");
    assert_eq!(shown(&["c1", "a", "b", "p", "c2", "cc"]), "a b p c1 cc c2", "a subchat does not move its family");
}

#[test]
fn chats_that_came_from_each_other_are_all_listed() {
    let mut rows = config(&[busy("a"), busy("b")]).list().rows;
    (rows[0].parent, rows[1].parent) = (Some("b".into()), Some("a".into()));
    arrange(&mut rows, &mut vec![]);
    assert_eq!(rows.len(), 2);
}

#[test]
fn a_chat_without_a_process_still_shows_what_it_left_open() {
    let c = config(&[]).log("a", &say("Shall I push it?"));
    let row = asleep(&c.0, &json!({ "sessionId": "a", "hostSessionId": "local_a", "name": "T", "status": "idle" }), NOW);
    assert_eq!((row.status, row.detail.as_str(), row.chat.as_deref()), (Status::Waiting, "Shall I push it?", Some("local_a")));
}

/// Rows of (id, status, parent), as "id:status:detail" after settling.
fn settled(chats: &[(&str, Status, Option<&str>)], own: &[&str]) -> Vec<String> {
    let records: Vec<_> = chats.iter().map(|(id, ..)| busy(id)).collect();
    let mut rows = config(&records).list().rows;
    for row in &mut rows {
        let (id, status, parent) = chats.iter().find(|(id, ..)| *id == row.id).unwrap();
        (row.title, row.status, row.detail) = (id.to_uppercase(), *status, String::new());
        (row.parent, row.from) = (parent.map(String::from), parent.map(str::to_uppercase));
        row.awaited = parent.is_some() && !own.contains(id);
    }
    settle(&mut rows, |_| false);
    let mut shown: Vec<_> = rows
        .iter()
        .map(|r| format!("{} {:?} {} <{}>{}", r.id, r.status, r.detail, r.parent.as_deref().unwrap_or(""), r.from.as_deref().unwrap_or("")))
        .collect();
    shown.sort();
    shown
}

#[test]
fn an_inactive_chat_is_not_listed() {
    use Status::*;
    let all = [("a", Idle, None), ("b", Working, None), ("c", Waiting, None), ("d", Finished, None)];
    assert_eq!(settled(&all, &[]), ["b Working  <>", "c Waiting  <>", "d Finished  <>"]);
    // The subchat still says where it came from.
    assert_eq!(settled(&[("a", Idle, None), ("b", Finished, Some("a"))], &[]), ["b Finished  <>A"]);
}

#[test]
fn a_chat_at_rest_waits_for_the_chats_it_started() {
    use Status::*;
    for at_rest in [Idle, Finished] {
        for busy in [Working, Waiting] {
            let shown = settled(&[("a", at_rest, None), ("b", busy, Some("a"))], &[]);
            assert_eq!(shown, ["a Holding Waiting for B <>".to_string(), format!("b {busy:?}  <a>A")]);
        }
    }
    let two = settled(&[("a", Idle, None), ("b", Working, Some("a")), ("c", Working, Some("a")), ("d", Finished, Some("a"))], &[]);
    assert_eq!(two[0], "a Holding Waiting for 2 chats <>");
    let chain = settled(&[("a", Idle, None), ("b", Idle, Some("a")), ("c", Working, Some("b"))], &[]);
    assert_eq!(chain[..2], ["a Holding Waiting for B <>", "b Holding Waiting for C <a>A"]);
    // What it does or asks itself says more.
    assert_eq!(settled(&[("a", Working, None), ("b", Working, Some("a"))], &[])[0], "a Working  <>");
    assert_eq!(settled(&[("a", Waiting, None), ("b", Working, Some("a"))], &[])[0], "a Waiting  <>");
}

#[test]
fn a_chat_does_not_wait_for_a_copy_the_person_made_nor_for_itself() {
    use Status::*;
    assert_eq!(settled(&[("a", Idle, None), ("b", Working, Some("a"))], &["b"]), ["b Working  <>A"]);
    assert_eq!(settled(&[("a", Idle, Some("b")), ("b", Idle, Some("a"))], &[]), [""; 0]);
}

#[test]
fn a_hidden_chat_keeps_its_place_when_the_others_are_moved() {
    let put = |old: &[&str], ids: &[&str]| {
        let own = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        reordered(&own(old), own(ids)).join(" ")
    };
    assert_eq!(put(&[], &["a", "b"]), "a b");
    assert_eq!(put(&["h", "a", "i", "j", "b"], &["b", "a"]), "h b a i j");
    assert_eq!(put(&["a", "b"], &["b", "new", "a"]), "b new a");
}

#[test]
fn a_chat_with_a_command_still_running_is_active() {
    assert_eq!(need("shell", "", &say("Started it.")).0, Status::Working);
    assert_eq!(need("shell", "", &say("Started it.\n\nShall I push it?")).0, Status::Waiting);
}

#[test]
fn a_chat_that_waits_still_says_it_has_something_new() {
    let unread = |status| {
        let mut rows = config(&[busy("a"), busy("b")]).list().rows;
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows[0].status = status;
        (rows[1].parent, rows[1].awaited) = (Some("a".into()), true);
        settle(&mut rows, |_| false);
        (rows[0].status, rows[0].unread)
    };
    assert_eq!(unread(Status::Finished), (Status::Holding, true));
    assert_eq!(unread(Status::Idle), (Status::Holding, false));
}

#[test]
fn a_chat_taken_off_the_card_stays_away_but_still_counts_for_the_others() {
    let family = |removed: &str| {
        let mut b = busy("b");
        b["hostSessionId"] = json!("local_b");
        let mut rows = config(&[busy("a"), b, busy("c")]).list().rows;
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows[0].status = Status::Idle;
        for i in [1, 2] {
            (rows[i].parent, rows[i].from, rows[i].awaited) = (Some("abb".get(i - 1..i).unwrap().into()), Some("T".into()), true);
        }
        rows[1].status = Status::Idle;
        settle(&mut rows, |row| row.lasting_id() == removed);
        rows.into_iter().map(|r| format!("{} {:?} <{}>", r.id, r.status, r.parent.unwrap_or_default())).collect::<Vec<_>>()
    };
    assert_eq!(family(""), ["a Holding <>", "b Holding <a>", "c Working <b>"]);
    assert_eq!(family("local_b"), ["a Holding <>", "c Working <>"]);
    assert_eq!(family("b"), family(""), "the id of the session in it can change");
}
