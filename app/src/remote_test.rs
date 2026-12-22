use super::*;
use crate::sessions::{Need, Status};

const NOW: u64 = 1_800_000_000_000;
const STORED: &[u8] = include_bytes!("remote_test.bin");

struct App(PathBuf);

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn app(name: &str) -> App {
    // Tests run side by side, also with the same rows.
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let app = App(std::env::temp_dir().join(format!("session-widget-remote-{}-{count}-{name}", std::process::id())));
    fs::create_dir_all(app.0.join(STORE).join("5/0d")).unwrap();
    app
}

fn store(app: &App, file: &str, bytes: &[u8]) {
    fs::write(app.0.join(STORE).join("5/0d").join(file), bytes).unwrap();
}

fn rows(now: u64) -> Vec<Row> {
    let app = app(&format!("rows-{now}"));
    store(&app, "d94", STORED);
    let mut remote = Remote::new(vec![app.0.clone()], Some("mine".into()));
    remote.read();
    remote.rows(now)
}

#[test]
fn lists_what_runs_elsewhere_and_what_it_needs() {
    let rows = rows(NOW);
    let mut shown: Vec<_> = rows.iter().map(|r| (r.title.as_str(), r.kind, r.status, r.need, r.detail.as_str())).collect();
    shown.sort_by_key(|row| row.0);
    let other = "On another computer";
    assert_eq!(shown, [
        ("Asking", Kind::Remote, Status::Waiting, Some(Need::Question), "Has a question for you, on another computer"),
        ("Cloud at work", Kind::Cloud, Status::Working, None, "In the cloud"),
        ("Held up", Kind::Remote, Status::Waiting, None, "Waiting for you, on another computer"),
        ("Idle \u{2014} \u{e9}\u{e9}n", Kind::Remote, Status::Idle, None, other),
        ("Running", Kind::Remote, Status::Working, None, other),
        ("Task ask", Kind::Cowork, Status::Waiting, None, "Waiting for you, in the cloud, 1 h ago"),
        ("Task busy", Kind::Cowork, Status::Working, None, "In the cloud, 1 h ago"),
        ("Unread", Kind::Remote, Status::Finished, None, "Finished, not opened yet"),
    ]);
    let running = rows.iter().find(|r| r.title == "Running").unwrap();
    assert_eq!((running.id.as_str(), running.chat.as_deref()), ("session_run", Some("session_run")));
}

#[test]
fn a_subchat_names_the_chat_it_came_from() {
    let from = |title: &str| {
        let row = rows(NOW).into_iter().find(|r| r.title == title).unwrap();
        (row.parent, row.from)
    };
    assert_eq!(from("Unread"), (Some("session_idle".into()), Some("Idle \u{2014} \u{e9}\u{e9}n".into())));
    assert_eq!(from("Asking"), (Some("session_off".into()), Some("Computer off".into())));
    assert_eq!(from("Running"), (None, None));
}

#[test]
fn says_how_old_the_news_is_and_drops_it_after_half_a_day() {
    let detail = |title: &str, now| rows(now).into_iter().find(|r| r.title == title).map(|r| r.detail);
    assert_eq!(detail("Running", NOW + 9 * 60_000).unwrap(), "On another computer, 9 min ago");
    assert_eq!(detail("Unread", NOW + 9 * 60_000).unwrap(), "Finished, not opened yet, 9 min ago");
    assert_eq!(detail("Running", NOW + 13 * 3_600_000), None);
}

#[test]
fn keeps_the_last_list_when_other_files_come_or_go() {
    let app = app("files");
    let mut remote = Remote::new(vec![app.0.join("nowhere"), app.0.clone()], None);
    remote.read();
    assert!(remote.rows(NOW).is_empty());
    store(&app, "d94", STORED);
    remote.read();
    let count = remote.rows(NOW).len();
    assert_eq!(count, 9, "without a known machine id this computer's own chat is listed too");
    store(&app, "d95", b"not a list");
    store(&app, "d96", &STORED[..STORED.len() / 2]);
    fs::remove_file(app.0.join(STORE).join("5/0d/d94")).unwrap();
    remote.read();
    assert_eq!(remote.rows(NOW).len(), count);
}

#[test]
fn unpacks_repeats_and_refuses_damage() {
    // "ab", then 6 more characters from 2 back.
    assert_eq!(unpack(&[8, 1 << 2, b'a', b'b', 2 | 5 << 2, 2, 0]).unwrap(), b"abababab");
    assert_eq!(unpack(&[8, 1 << 2, b'a', b'b', 1 | 2 << 2, 2]).unwrap(), b"abababab");
    assert_eq!(unpack(&[8, 1 << 2, b'a', b'b', 2 | 5 << 2, 9, 0]), None);
    assert_eq!(unpack(&[8, 1 << 2, b'a', b'b']), None);
    assert_eq!(unpack(&[255, 255, 255, 255, 127]), None);
    for end in 0..STORED.len() {
        decode(&STORED[..end]);
    }
    let deep = [vec![0xff, 15], [b'A', 1].repeat(100_000)].concat();
    assert_eq!(Reader::new(&deep).value(0), None);
}

#[test]
fn other_things_the_app_stores_do_no_harm() {
    let app = app("others");
    for (i, other) in [&b"\xff\x0fA\x00$\x00\x00"[..], b"\xff\x0fI\x02", b"\xff\x0f\"\x01x", b"\xff\x0f0", b"\xff\x0fo{\x00"].iter().enumerate() {
        assert!(decode(other).is_some(), "{i}");
        store(&app, &i.to_string(), other);
    }
    let mut remote = Remote::new(vec![app.0.clone()], None);
    remote.read();
    assert!(remote.rows(NOW).is_empty());
}
