#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bounds;
mod family;
mod open;
mod processes;
mod remote;
mod sessions;
mod watch;

use bounds::Rect;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, Theme, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};

const DEFAULT: (f64, f64) = (300.0, 320.0);
const MIN: (f64, f64) = (220.0, 120.0);
const MARGIN: f64 = 16.0;

/// Physical pixels per unit of a remembered place: see bounds.rs.
fn unit(scale: f64) -> f64 {
    if cfg!(target_os = "macos") { scale } else { 1.0 }
}

struct Card {
    config: PathBuf,
    watch: Mutex<watch::Watch>,
    remote: Mutex<remote::Remote>,
    families: Mutex<family::Families>,
    bounds_file: PathBuf,
    saved: Mutex<Option<Rect>>,
    order_file: PathBuf,
    order: Mutex<Vec<String>>,
    removed_file: PathBuf,
    removed: Mutex<Vec<sessions::Removed>>,
    /// `/widget-add` puts this file here: macOS gives a running app no other sign.
    add_file: PathBuf,
    theme_file: PathBuf,
}

#[derive(serde::Serialize)]
struct View {
    #[serde(flatten)]
    listing: sessions::Listing,
    removed: Vec<sessions::Removed>,
    /// The person asked for the removed chats just now.
    add: bool,
}

impl Card {
    fn sessions(&self) -> sessions::Listing {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let mut watch = self.watch.lock().unwrap();
        watch.read_log();
        let mut listing = sessions::list_sessions(&self.config, now, sessions::pid_alive, |chat| watch.asks(chat), processes::started);
        let mut families = self.families.lock().unwrap();
        families.read();
        let asleep = families.asleep(&listing.rows);
        listing.rows.extend(asleep.iter().map(|record| sessions::asleep(&self.config, record, now)));
        watch.mark(&mut listing.rows, open::in_front);
        let mut remote = self.remote.lock().unwrap();
        remote.read();
        let mut elsewhere = remote.rows(now);
        watch.mark_remote(&mut elsewhere);
        listing.rows.extend(elsewhere);
        families.link(&mut listing.rows);
        let removed = self.removed.lock().unwrap();
        sessions::settle(&mut listing.rows, |row| removed.iter().any(|r| r.id == row.lasting_id()));
        listing.rows.sort_by_key(|row| row.status);
        let mut order = self.order.lock().unwrap();
        if sessions::arrange(&mut listing.rows, &mut order) {
            self.save_order(&order);
        }
        listing
    }

    fn save_order(&self, order: &[String]) {
        // Not saved, the order still holds until the card closes.
        let _ = std::fs::write(&self.order_file, serde_json::to_vec(order).unwrap());
    }

    fn change_removed(&self, change: impl FnOnce(&mut Vec<sessions::Removed>)) {
        let mut removed = self.removed.lock().unwrap();
        change(&mut removed);
        // Not saved, it still holds until the card closes.
        let _ = std::fs::write(&self.removed_file, serde_json::to_vec(&*removed).unwrap());
    }

    /// Writes the card's place to disk when it changed.
    fn remember(&self, window: &WebviewWindow) {
        if window.is_minimized().unwrap_or(true) {
            return;
        }
        let (Ok(at), Ok(size), Ok(scale)) = (window.outer_position(), window.inner_size(), window.scale_factor()) else {
            return;
        };
        let now = Some(Rect { x: at.x, y: at.y, width: size.width, height: size.height }.divided_by(unit(scale)));
        let mut saved = self.saved.lock().unwrap();
        if *saved != now && std::fs::write(&self.bounds_file, serde_json::to_vec(&now).unwrap()).is_ok() {
            *saved = now;
        }
    }
}

#[tauri::command(async)]
fn list(window: WebviewWindow, card: State<Card>) -> View {
    card.remember(&window);
    let listing = card.sessions();
    let add = std::fs::remove_file(&card.add_file).is_ok();
    let removed = card.removed.lock().unwrap().clone();
    View { listing, removed, add }
}

#[tauri::command(async)]
fn remove(card: State<Card>, id: &str) {
    let Some(row) = card.sessions().rows.into_iter().find(|row| row.id == id) else { return };
    card.change_removed(|removed| {
        removed.insert(0, sessions::Removed { id: row.lasting_id().into(), title: row.title.clone() });
        // shortcut: the oldest of more than 200 comes back by itself.
        removed.truncate(200);
    });
}

#[tauri::command]
fn put_back(card: State<Card>, id: &str) {
    card.change_removed(|removed| removed.retain(|r| r.id != id));
}

/// False when there is no window to show.
#[tauri::command]
fn open_chat(card: State<Card>, id: &str) -> bool {
    let rows = card.sessions().rows;
    card.watch.lock().unwrap().clicked(id);
    rows.iter().find(|row| row.id == id).is_some_and(|row| open::open(row.pid, row.chat.as_deref()))
}

#[tauri::command]
fn reorder(card: State<Card>, ids: Vec<String>) {
    let mut order = card.order.lock().unwrap();
    *order = sessions::reordered(&order, ids);
    card.save_order(&order);
}

/// The corner grip in the page: macOS cannot start a resize from inside a window by itself.
#[tauri::command]
fn resize(window: WebviewWindow, width: f64, height: f64) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    let at = window.outer_position()?;
    window.set_size(LogicalSize::new(width.max(MIN.0), height.max(MIN.1)))?;
    // Keeps the top-left corner where it was: macOS measures from the bottom.
    #[cfg(target_os = "macos")]
    window.set_position(at)?;
    Ok(())
}

/// The card follows the system until the person picks one.
#[tauri::command]
fn set_theme(window: WebviewWindow, card: State<Card>, dark: bool) -> tauri::Result<()> {
    let theme = if dark { Theme::Dark } else { Theme::Light };
    let _ = std::fs::write(&card.theme_file, serde_json::to_vec(&theme)?);
    window.set_theme(Some(theme))
}

#[tauri::command]
fn close(app: AppHandle, window: WebviewWindow, card: State<Card>) {
    card.remember(&window);
    app.exit(0);
}

/// `--config-dir` comes from the launching session: macOS `open` does not pass its environment on.
fn config_dir(home: &std::path::Path) -> PathBuf {
    let mut args = std::env::args_os().skip_while(|a| a != "--config-dir").skip(1);
    args.next()
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR"))
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| home.join(".claude"), PathBuf::from)
}

/// The desktop app's own log. Where it is depends on how the app was installed: the one in use is the newest.
fn app_log(home: &std::path::Path, settings: &std::path::Path) -> PathBuf {
    let folders = if cfg!(target_os = "macos") {
        vec![home.join("Library/Logs/Claude")]
    } else if cfg!(target_os = "linux") {
        vec![settings.join("Claude/logs")]
    } else {
        let folder = |name, logs| std::env::var_os(name).map(|dir| PathBuf::from(dir).join(logs));
        [folder("LOCALAPPDATA", "Claude/Logs"), folder("APPDATA", "Claude/logs")].into_iter().flatten().collect()
    };
    let changed = |file: &PathBuf| file.metadata().and_then(|m| m.modified()).ok();
    folders.into_iter().map(|folder| folder.join("main.log")).max_by_key(changed).unwrap_or_default()
}

/// Folders the desktop app keeps its data in, again depending on how it was installed.
/// `settings` is where the system has apps put theirs.
fn app_data(settings: &std::path::Path) -> Vec<PathBuf> {
    if cfg!(not(windows)) {
        return vec![settings.join("Claude")];
    }
    let folder = |name| std::env::var_os(name).map(PathBuf::from);
    let packaged = folder("LOCALAPPDATA").and_then(|dir| std::fs::read_dir(dir.join("Claude-Data")).ok());
    let packaged = packaged.into_iter().flatten().flatten().map(|entry| entry.path());
    packaged.chain(folder("APPDATA").map(|dir| dir.join("Claude"))).collect()
}

/// The name this computer goes by when its chats are followed from another one.
fn machine(config: &std::path::Path) -> Option<String> {
    // Beside the usual folder, inside any other.
    let files = [config.join(".claude.json"), config.with_extension("json")];
    let settings = files.iter().find_map(|file| serde_json::from_slice::<serde_json::Value>(&std::fs::read(file).ok()?).ok())?;
    Some(settings["remoteControlMachineId"].as_str()?.to_string())
}

fn build(app: &tauri::App, folder: PathBuf, theme: Option<Theme>) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("Claude chats")
        .theme(theme)
        .inner_size(DEFAULT.0, DEFAULT.1)
        .min_inner_size(MIN.0, MIN.1)
        .decorations(false)
        // The page draws the round card; on Windows the system shadow would add a square frame.
        .transparent(true)
        .shadow(cfg!(target_os = "macos"))
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        // macOS: a click on the card works at once, also while another app has focus.
        .accept_first_mouse(true)
        // macOS ignores the folder below and would store page data in ~/Library.
        .incognito(cfg!(target_os = "macos"))
        .data_directory(folder)
        .build()
}

/// What an earlier card wrote down.
fn kept<T: serde::de::DeserializeOwned>(file: &std::path::Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn open_card(app: &tauri::App) -> tauri::Result<()> {
    let home = app.path().home_dir()?;
    let settings = app.path().config_dir()?;
    let data = home.join(".session-widget");
    std::fs::create_dir_all(&data)?;
    let bounds_file = data.join("bounds.json");
    let saved = kept(&bounds_file);
    let order_file = data.join("order.json");
    let order = kept(&order_file).unwrap_or_default();
    let removed_file = data.join("removed.json");
    let theme_file = data.join("theme.json");
    let theme: Option<Theme> = kept(&theme_file);
    let removed = kept(&removed_file).unwrap_or_default();
    let config = config_dir(&home);
    app.manage(Card {
        remote: Mutex::new(remote::Remote::new(app_data(&settings), machine(&config))),
        families: Mutex::new(family::Families::new(app_data(&settings))),
        config,
        watch: Mutex::new(watch::Watch::new(app_log(&home, &settings))),
        bounds_file,
        saved: Mutex::new(saved),
        order_file,
        order: Mutex::new(order),
        removed_file,
        removed: Mutex::new(removed),
        add_file: data.join("add"),
        theme_file: theme_file.clone(),
    });

    // After a crash, Windows can keep a dead card's engine folder in use: then take the next one.
    let window = ["webview", "webview-2", "webview-3"]
        .iter()
        .find_map(|name| build(app, data.join(name), theme).ok())
        .map_or_else(|| build(app, data.join("webview"), theme), Ok)?;

    let area = |m: &tauri::Monitor| {
        let r = m.work_area();
        Rect { x: r.position.x, y: r.position.y, width: r.size.width, height: r.size.height }
            .divided_by(unit(m.scale_factor()))
    };
    let areas: Vec<Rect> = window.available_monitors()?.iter().map(area).collect();
    // Linux need not have a first screen.
    if let Some(primary) = window.primary_monitor()?.or(window.available_monitors()?.into_iter().next()) {
        let scale = primary.scale_factor();
        let px = |logical: f64| (logical * scale / unit(scale)).round() as u32;
        let area = area(&primary);
        let (width, height, margin) = (px(DEFAULT.0), px(DEFAULT.1), px(MARGIN) as i32);
        let corner = Rect {
            x: area.x + area.width as i32 - width as i32 - margin,
            y: area.y + margin,
            width,
            height,
        };
        let place = bounds::pick(saved, &areas, corner, (px(MIN.0), px(MIN.1)));
        if cfg!(target_os = "macos") {
            window.set_position(LogicalPosition::new(place.x, place.y))?;
            window.set_size(LogicalSize::new(place.width, place.height))?;
        } else {
            window.set_position(PhysicalPosition::new(place.x, place.y))?;
            window.set_size(PhysicalSize::new(place.width, place.height))?;
        }
    }
    #[cfg(target_os = "macos")]
    float_above_everything(&window)?;
    window.show()
}

/// Above the Dock, on every Space, and over other apps' full-screen views.
#[cfg(target_os = "macos")]
fn float_above_everything(window: &WebviewWindow) -> tauri::Result<()> {
    use objc2_app_kit::{NSScreenSaverWindowLevel, NSWindow, NSWindowCollectionBehavior};
    // SAFETY: Tauri hands out its live NSWindow, and setup runs on the main thread.
    let ns = unsafe { &*window.ns_window()?.cast::<NSWindow>() };
    ns.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    ns.setLevel(NSScreenSaverWindowLevel);
    Ok(())
}

fn main() {
    // Before anything else runs: both are read when the first window is made.
    #[cfg(target_os = "linux")]
    {
        // Wayland lets no window stay on top or pick its own place. Through X11, which Wayland desktops also offer, it can.
        std::env::set_var("GDK_BACKEND", "x11,wayland");
        // The faster way of drawing leaves the card empty on some graphics cards, NVIDIA's most of all.
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    tauri::Builder::default()
        // First, so a second start stops before it opens anything.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![list, open_chat, reorder, remove, put_back, set_theme, resize, close])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            open_card(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start the widget");
}
