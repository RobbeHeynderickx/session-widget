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
    AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl,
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
        listing.rows.extend(remote.rows(now));
        families.link(&mut listing.rows);
        sessions::settle(&mut listing.rows);
        listing.rows.sort_by_key(|row| row.status);
        sessions::arrange(&mut listing.rows, &self.order.lock().unwrap());
        listing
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
fn list(window: WebviewWindow, card: State<Card>) -> sessions::Listing {
    card.remember(&window);
    card.sessions()
}

/// False when there is no window to show.
#[tauri::command]
fn open_chat(card: State<Card>, id: &str) -> bool {
    card.sessions().rows.iter().find(|row| row.id == id).is_some_and(|row| open::open(row.pid, row.chat.as_deref()))
}

#[tauri::command]
fn reorder(card: State<Card>, ids: Vec<String>) {
    let mut order = card.order.lock().unwrap();
    *order = sessions::reordered(&order, ids);
    // Not saved, the order still holds until the card closes.
    let _ = std::fs::write(&card.order_file, serde_json::to_vec(&*order).unwrap());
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
fn app_log(home: &std::path::Path) -> PathBuf {
    let folders = if cfg!(target_os = "macos") {
        vec![home.join("Library/Logs/Claude")]
    } else {
        let folder = |name, logs| std::env::var_os(name).map(|dir| PathBuf::from(dir).join(logs));
        [folder("LOCALAPPDATA", "Claude/Logs"), folder("APPDATA", "Claude/logs")].into_iter().flatten().collect()
    };
    let changed = |file: &PathBuf| file.metadata().and_then(|m| m.modified()).ok();
    folders.into_iter().map(|folder| folder.join("main.log")).max_by_key(changed).unwrap_or_default()
}

/// Folders the desktop app keeps its data in, again depending on how it was installed.
fn app_data(home: &std::path::Path) -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        return vec![home.join("Library/Application Support/Claude")];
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

fn build(app: &tauri::App, folder: PathBuf) -> tauri::Result<WebviewWindow> {
    WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
        .title("Claude chats")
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

fn open_card(app: &tauri::App) -> tauri::Result<()> {
    let home = app.path().home_dir()?;
    let data = home.join(".session-widget");
    std::fs::create_dir_all(&data)?;
    let bounds_file = data.join("bounds.json");
    let saved = std::fs::read(&bounds_file).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let order_file = data.join("order.json");
    let order = std::fs::read(&order_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let config = config_dir(&home);
    app.manage(Card {
        remote: Mutex::new(remote::Remote::new(app_data(&home), machine(&config))),
        families: Mutex::new(family::Families::new(app_data(&home))),
        config,
        watch: Mutex::new(watch::Watch::new(app_log(&home))),
        bounds_file,
        saved: Mutex::new(saved),
        order_file,
        order: Mutex::new(order),
    });

    // After a crash, Windows can keep a dead card's engine folder in use: then take the next one.
    let window = ["webview", "webview-2", "webview-3"]
        .iter()
        .find_map(|name| build(app, data.join(name)).ok())
        .map_or_else(|| build(app, data.join("webview")), Ok)?;

    let area = |m: &tauri::Monitor| {
        let r = m.work_area();
        Rect { x: r.position.x, y: r.position.y, width: r.size.width, height: r.size.height }
            .divided_by(unit(m.scale_factor()))
    };
    let areas: Vec<Rect> = window.available_monitors()?.iter().map(area).collect();
    if let Some(primary) = window.primary_monitor()? {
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
    tauri::Builder::default()
        // First, so a second start stops before it opens anything.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![list, open_chat, reorder, resize, close])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            open_card(app)?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start the widget");
}
