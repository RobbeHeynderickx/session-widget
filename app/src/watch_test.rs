use super::*;
use crate::sessions::Kind;
use std::fs;
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};

struct Log(PathBuf);

impl Drop for Log {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Log {
    fn new(lines: &[&str]) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let name = format!("session-widget-log-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
        let log = Self(std::env::temp_dir().join(name));
        fs::write(&log.0, "").unwrap();
        log.add(lines);
        log
    }
    fn add(&self, lines: &[&str]) {
        let mut file = fs::File::options().append(true).open(&self.0).unwrap();
        for line in lines {
            writeln!(file, "2026-12-22 11:44:26 [info] {line}").unwrap();
        }
    }
    fn watch(&self) -> Watch {
        Watch::new(self.0.clone())
    }
}

const ENDED_A: &str = "[Stop hook] Query completed for session local_a";
const OPEN_A: &str = "[CCD] LocalSessions.setFocusedSession: sessionId=local_a";
const OPEN_B: &str = "[CCD] LocalSessions.setFocusedSession: sessionId=local_b";
const OPEN_NONE: &str = "[CCD] LocalSessions.setFocusedSession: sessionId=null";
const ASKED_A: &str = "Emitted tool permission request 1f-2 for mcp__Claude_Browser__navigate in session local_a";
const ANSWERED: &str = "Received permission response for 1f-2: once (tool: mcp__Claude_Browser__navigate)";

fn row(chat: Option<&str>, status: Status) -> Row {
    let chat = chat.map(String::from);
    Row { id: "s".into(), title: "T".into(), kind: Kind::Code, status, need: None, detail: String::new(), active_at: 1, unread: false, parent: None, from: None, awaited: false, pid: 7, chat }
}

/// Reads the log and shows this one row, with or without its window in front.
fn shown(watch: &mut Watch, chat: Option<&str>, status: Status, in_front: impl Into<Option<bool>>) -> Status {
    let in_front = in_front.into();
    watch.read_log();
    let mut rows = [row(chat, status)];
    watch.mark(&mut rows, |pid| if pid == 7 { in_front } else { Some(false) });
    rows[0].status
}

fn desktop(watch: &mut Watch, in_front: impl Into<Option<bool>>) -> Status {
    shown(watch, Some("local_a"), Status::Idle, in_front)
}

#[test]
fn a_chat_that_finished_out_of_sight_is_finished_until_it_is_opened() {
    let log = Log::new(&[OPEN_A, OPEN_B, ENDED_A]);
    let mut watch = log.watch();
    assert_eq!(desktop(&mut watch, true), Status::Finished, "the app is in front, but on another chat");
    log.add(&[OPEN_NONE, OPEN_A]);
    assert_eq!(desktop(&mut watch, false), Status::Idle);
    log.add(&[OPEN_B]);
    assert_eq!(desktop(&mut watch, false), Status::Idle);
}

#[test]
fn an_open_chat_counts_as_seen_only_with_the_app_in_front() {
    let log = Log::new(&[OPEN_A, ENDED_A]);
    let mut watch = log.watch();
    assert_eq!(desktop(&mut watch, false), Status::Finished);
    assert_eq!(desktop(&mut watch, true), Status::Idle);
    assert_eq!(desktop(&mut watch, false), Status::Idle, "seen once is seen");
    log.add(&[ENDED_A]);
    assert_eq!(desktop(&mut watch, false), Status::Finished);
    // Clicking another chat takes the person past this one.
    log.add(&[OPEN_NONE, OPEN_B]);
    assert_eq!(desktop(&mut watch, false), Status::Idle);
}

#[test]
fn only_a_chat_at_rest_is_shown_as_finished() {
    let log = Log::new(&[ENDED_A]);
    let mut watch = log.watch();
    for status in [Status::Working, Status::Waiting] {
        assert_eq!(shown(&mut watch, Some("local_a"), status, false), status);
    }
    assert_eq!(desktop(&mut watch, false), Status::Finished);
}

#[test]
fn a_terminal_chat_is_finished_from_the_moment_the_card_sees_it_stop() {
    let mut watch = Watch::new(PathBuf::new());
    assert_eq!(shown(&mut watch, None, Status::Idle, false), Status::Idle, "stopped before the card opened");
    shown(&mut watch, None, Status::Working, true);
    assert_eq!(shown(&mut watch, None, Status::Idle, false), Status::Finished);
    assert_eq!(shown(&mut watch, None, Status::Idle, true), Status::Idle);
    assert_eq!(shown(&mut watch, None, Status::Idle, false), Status::Idle);
}

#[test]
fn where_the_window_in_front_is_a_secret_a_click_on_the_card_counts() {
    let log = Log::new(&[OPEN_A, ENDED_A]);
    assert_eq!(desktop(&mut log.watch(), None), Status::Idle, "the app has this chat open");
    let mut watch = Watch::new(PathBuf::new());
    shown(&mut watch, None, Status::Working, None);
    assert_eq!(shown(&mut watch, None, Status::Idle, None), Status::Finished);
    watch.clicked("s");
    assert_eq!(shown(&mut watch, None, Status::Idle, None), Status::Idle);
}

#[test]
fn without_the_apps_log_a_desktop_chat_is_watched_like_a_terminal() {
    let mut watch = Watch::new(std::env::temp_dir().join("session-widget-no-such-log"));
    shown(&mut watch, Some("local_a"), Status::Working, false);
    assert_eq!(desktop(&mut watch, false), Status::Finished);
    assert_eq!(desktop(&mut watch, true), Status::Idle);
}

#[test]
fn a_card_asks_until_it_is_answered_or_the_turn_is_over() {
    let log = Log::new(&[ASKED_A]);
    let mut watch = log.watch();
    watch.read_log();
    assert!(watch.asks("local_a") && !watch.asks("local_b"));
    log.add(&[ANSWERED]);
    watch.read_log();
    assert!(!watch.asks("local_a"));
    for over in ["Permission request 1f-2 for mcp__Claude_Browser__navigate aborted", ENDED_A, "Sending message to session local_a"] {
        log.add(&[ASKED_A, over]);
        watch.read_log();
        assert!(!watch.asks("local_a"), "{over}");
    }
}

#[test]
fn a_half_written_line_waits_and_a_new_log_starts_over() {
    let log = Log::new(&[]);
    let mut watch = log.watch();
    let (start, end) = ASKED_A.split_at(60);
    fs::write(&log.0, start).unwrap();
    watch.read_log();
    assert!(!watch.asks("local_a"));
    fs::write(&log.0, format!("{start}{end}\n")).unwrap();
    watch.read_log();
    assert!(watch.asks("local_a"));
    fs::write(&log.0, "x: 1f-2: once\n").unwrap();
    watch.read_log();
    fs::write(&log.0, format!("x: 1f-2: once\n {ANSWERED}\n")).unwrap();
    watch.read_log();
    assert!(!watch.asks("local_a"));
}

#[test]
fn a_remote_chat_opened_here_is_seen_before_the_list_says_so() {
    const OPEN_REMOTE: &str = "[CCD] LocalSessions.setFocusedSession: sessionId=session_r";
    let log = Log::new(&[OPEN_REMOTE, OPEN_NONE]);
    let mut watch = log.watch();
    let mut remote = |lines: &[&str], active_at| {
        log.add(lines);
        watch.read_log();
        let mut rows = [Row { active_at, ..row(Some("session_r"), Status::Finished) }];
        watch.mark_remote(&mut rows);
        rows[0].status
    };
    assert_eq!(remote(&[], 5), Status::Finished, "opened before the card was: it can have finished since");
    assert_eq!(remote(&[OPEN_REMOTE], 5), Status::Idle);
    assert_eq!(remote(&[OPEN_NONE], 5), Status::Idle, "the list is still the old one");
    assert_eq!(remote(&[], 6), Status::Finished, "it finished something again");
    assert_eq!(remote(&[], 6), Status::Finished);
}
