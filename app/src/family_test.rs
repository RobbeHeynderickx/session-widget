use super::*;
use crate::sessions::{Kind, Status};
use serde_json::json;
use std::time::Duration;

struct App(PathBuf);

impl Drop for App {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl App {
    fn new(name: &str) -> Self {
        let app = Self(std::env::temp_dir().join(format!("session-widget-family-{}-{name}", std::process::id())));
        fs::create_dir_all(app.0.join(STORE).join("account/org")).unwrap();
        app
    }
    fn chat(&self, id: &str, from: Option<&str>, more: Value) {
        let mut chat = json!({ "sessionId": format!("local_{id}"), "cliSessionId": format!("cli-{id}"), "title": format!("Chat {id}"), "isArchived": false });
        if let Some(from) = from {
            chat["spawnedFrom"] = json!({ "sessionId": format!("local_{from}"), "title": "x", "sideSession": true });
        }
        chat.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        fs::write(self.0.join(STORE).join(format!("account/org/local_{id}.json")), chat.to_string()).unwrap();
    }
    fn read(&self) -> Families {
        let mut families = Families::new(vec![self.0.join("nowhere"), self.0.clone()]);
        families.read();
        families
    }
}

fn row(id: &str) -> Row {
    Row {
        id: format!("cli-{id}"),
        title: format!("Chat {id}"),
        kind: Kind::Code,
        status: Status::Idle,
        need: None,
        detail: String::new(),
        active_at: 0,
        unread: false,
        parent: None,
        from: None,
        awaited: false,
        pid: 1,
        chat: Some(format!("local_{id}")),
    }
}

fn asleep(families: &Families, running: &[&str]) -> Vec<String> {
    let rows: Vec<_> = running.iter().map(|id| row(id)).collect();
    let mut found: Vec<_> = families.asleep(&rows).iter().map(|r| r["sessionId"].as_str().unwrap().to_string()).collect();
    found.sort();
    found
}

#[test]
fn a_family_is_listed_whole_as_soon_as_one_of_it_runs() {
    let app = App::new("whole");
    app.chat("a", None, json!({}));
    app.chat("b", Some("a"), json!({}));
    app.chat("c", Some("b"), json!({}));
    app.chat("old", Some("a"), json!({ "isArchived": true }));
    app.chat("loose", Some("a"), json!({ "lineageDetached": true }));
    app.chat("other", None, json!({}));
    let families = app.read();
    assert_eq!(asleep(&families, &["a"]), ["cli-b", "cli-c"]);
    assert_eq!(asleep(&families, &["c"]), ["cli-a", "cli-b"]);
    assert_eq!(asleep(&families, &["a", "b", "c"]), [""; 0]);
    assert_eq!(asleep(&families, &["other"]), [""; 0]);
    let record = families.asleep(&[row("a")]).into_iter().find(|r| r["sessionId"] == "cli-b").unwrap();
    assert_eq!(record, json!({ "sessionId": "cli-b", "hostSessionId": "local_b", "name": "Chat b", "status": "idle" }));
}

#[test]
fn a_subchat_knows_the_chat_it_came_from() {
    let app = App::new("knows");
    app.chat("a", None, json!({}));
    app.chat("b", Some("a"), json!({}));
    app.chat("gone", None, json!({ "isArchived": true }));
    app.chat("d", Some("gone"), json!({}));
    app.chat("e", Some("deleted"), json!({ "spawnedFrom": { "sessionId": "local_deleted", "deletedParent": { "sessionId": "local_deleted", "title": "Chat deleted" } } }));
    app.chat("f", None, json!({ "forkedFromSessionId": "local_a" }));
    let mut rows = [row("a"), row("b"), row("d"), row("e"), row("f")];
    app.read().link(&mut rows);
    let shown: Vec<_> = rows.iter().map(|r| (r.parent.as_deref(), r.from.as_deref())).collect();
    assert_eq!(shown, [(None, None), (Some("cli-a"), Some("Chat a")), (None, Some("Chat gone")), (None, Some("Chat deleted")), (Some("cli-a"), Some("Chat a"))]);
}

#[test]
fn a_remote_subchat_keeps_the_parent_its_own_list_gave() {
    let app = App::new("remote");
    let mut rows = [row("a"), row("b"), row("c")];
    (rows[1].parent, rows[1].from) = (Some("cli-a".into()), Some("Chat a".into()));
    (rows[2].parent, rows[2].from) = (Some("cli-off".into()), Some("Chat off".into()));
    app.read().link(&mut rows);
    assert_eq!((rows[1].parent.as_deref(), rows[1].from.as_deref()), (Some("cli-a"), Some("Chat a")));
    assert_eq!((rows[2].parent.as_deref(), rows[2].from.as_deref()), (None, Some("Chat off")));
}

#[test]
fn a_changed_or_deleted_chat_is_noticed() {
    let app = App::new("changed");
    app.chat("a", None, json!({}));
    app.chat("b", Some("a"), json!({}));
    let mut families = app.read();
    app.chat("b", Some("a"), json!({ "title": "New name", "isArchived": true }));
    let file = app.0.join(STORE).join("account/org/local_b.json");
    fs::File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
    families.read();
    assert_eq!(asleep(&families, &["a"]), [""; 0]);
    app.chat("b", Some("a"), json!({}));
    families.read();
    assert_eq!(asleep(&families, &["a"]), ["cli-b"]);
    fs::remove_file(file).unwrap();
    families.read();
    assert_eq!(asleep(&families, &["a"]), [""; 0]);
}

#[test]
fn chats_that_point_at_each_other_do_no_harm() {
    let app = App::new("circle");
    app.chat("a", Some("b"), json!({}));
    app.chat("b", Some("a"), json!({}));
    assert_eq!(asleep(&app.read(), &["a"]), ["cli-b"]);
}

#[test]
fn a_chat_waits_only_for_the_subchats_claude_started_for_it() {
    let app = App::new("awaited");
    let from = |more: Value| {
        let mut origin = json!({ "sessionId": "local_a", "sideSession": true });
        origin.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "spawnedFrom": origin })
    };
    app.chat("a", None, json!({}));
    app.chat("side", None, from(json!({})));
    app.chat("fork", None, from(json!({ "userFork": true })));
    app.chat("moved", None, from(json!({ "handOff": true })));
    app.chat("suggested", None, from(json!({ "sideSession": false })));
    app.chat("copy", None, json!({ "forkedFromSessionId": "local_a" }));
    let mut rows = ["a", "side", "fork", "moved", "suggested", "copy"].map(row);
    app.read().link(&mut rows);
    assert_eq!(rows.map(|r| r.awaited), [false, true, false, false, false, false]);
}
