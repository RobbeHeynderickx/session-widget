//! Brings a session's chat to the front: the desktop app at that chat, or the window its terminal is in.

pub fn open(pid: u32, chat: Option<&str>) -> bool {
    chat.and_then(link).is_some_and(|url| open_link(&url)) || pid != 0 && show_window(pid)
}

/// The link behind the desktop app's own taskbar menu, or for a remote chat its address in the app.
// shortcut: Anthropic documents neither; use a documented link once there is one.
fn link(chat: &str) -> Option<String> {
    let (place, id) = chat.split_once('_')?;
    let valid = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    match place {
        "local" if valid => Some(format!("claude://code/continue?session={chat}")),
        "session" if valid => Some(format!("claude://claude.ai/epitaxy/{chat}")),
        // A Cowork task in the cloud.
        "cse" if valid => Some(format!("claude://claude.ai/cowork/{chat}")),
        _ => None,
    }
}

#[cfg(windows)]
fn open_link(url: &str) -> bool {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
    let null = std::ptr::null();
    // SAFETY: the text ends in a zero and outlives the call.
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), null, url.as_ptr(), null, null, SW_SHOWNORMAL) };
    // Documented: anything above 32 is success.
    result as usize > 32
}

/// Is the window this session is in the one the person is looking at? Nothing, when it cannot be told.
#[cfg(windows)]
pub fn in_front(pid: u32) -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let owner = |window| {
        let mut pid = 0;
        // SAFETY: a window that is gone by now leaves the id at 0.
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        pid
    };
    // SAFETY: no arguments; the result may be null, which matches no window below.
    let front = unsafe { GetForegroundWindow() };
    Some(match console_window(pid) {
        Some(window) => window == front,
        // A program can have several windows; any of them will do.
        None => ancestor_window(pid).is_some_and(|window| owner(window) == owner(front)),
    })
}

#[cfg(windows)]
fn show_window(pid: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
    let Some(window) = console_window(pid).or_else(|| ancestor_window(pid)) else { return false };
    // SAFETY: a window that is gone by now only makes these calls fail.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
    true
}

/// The terminal window a program runs in; Windows Terminal owns the hidden one Windows reports.
#[cfg(windows)]
fn console_window(pid: u32) -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GetConsoleWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, IsWindowVisible, GA_ROOTOWNER};
    // SAFETY: plain Win32 calls. The card has no console of its own, so it can borrow one for a moment.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return None;
        }
        let window = GetAncestor(GetConsoleWindow(), GA_ROOTOWNER);
        FreeConsole();
        (!window.is_null() && IsWindowVisible(window) != 0).then_some(window)
    }
}

/// For terminals inside another program, such as an editor: the nearest parent with a window.
// shortcut: trusts parent ids, which Windows can reuse; compare start times if a wrong window ever opens.
#[cfg(windows)]
fn ancestor_window(pid: u32) -> Option<windows_sys::Win32::Foundation::HWND> {
    use std::collections::HashMap;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    unsafe extern "system" fn collect(window: HWND, found: LPARAM) -> i32 {
        let mut pid = 0;
        // SAFETY: `found` is the map below, alive until EnumWindows returns.
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
            let main = GetWindow(window, GW_OWNER).is_null() && GetWindowTextLengthW(window) > 0;
            if main && IsWindowVisible(window) != 0 {
                (*(found as *mut HashMap<u32, HWND>)).entry(pid).or_insert(window);
            }
        }
        1
    }
    let mut windows: HashMap<u32, HWND> = HashMap::new();
    // SAFETY: the callback only runs during this call.
    unsafe { EnumWindows(Some(collect), &raw mut windows as LPARAM) };

    let parents = crate::processes::parents();
    let mut pid = pid;
    // A reused id could make the chain a circle.
    for _ in 0..32 {
        pid = parents.get(&pid)?.0;
        // Explorer starts most programs; its window is the desktop, not a terminal.
        if parents.get(&pid)?.1.eq_ignore_ascii_case("explorer.exe") {
            return None;
        }
        if let Some(window) = windows.get(&pid) {
            return Some(*window);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn open_link(url: &str) -> bool {
    std::process::Command::new("open").arg(url).status().is_ok_and(|s| s.success())
}

/// Brings the app forward, not the tab: macOS asks the person's permission for that.
#[cfg(target_os = "macos")]
fn show_window(pid: u32) -> bool {
    let open = |app: String| std::process::Command::new("open").args(["-a", &app]).status();
    app_around(pid).is_some_and(|app| open(app).is_ok_and(|s| s.success()))
}

/// Is the app this session is in the one the person is looking at?
#[cfg(target_os = "macos")]
pub fn in_front(pid: u32) -> Option<bool> {
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
    let path = front.and_then(|app| app.bundleURL()).and_then(|url| url.path());
    Some(path.is_some_and(|path| app_around(pid) == Some(path.to_string())))
}

#[cfg(target_os = "macos")]
fn app_around(pid: u32) -> Option<String> {
    around(pid).find_map(|(_, exe)| app_bundle(&exe).map(String::from))
}

/// This program, the one that started it, and so on: their ids and what they run.
#[cfg(not(windows))]
fn around(pid: u32) -> impl Iterator<Item = (u32, String)> {
    let mut next = Some(pid);
    let programs = std::iter::from_fn(move || {
        let pid = next?;
        let out = std::process::Command::new("ps").args(["-o", "ppid=,comm=", "-p", &pid.to_string()]).output().ok()?;
        let line = String::from_utf8_lossy(&out.stdout);
        let (parent, exe) = line.trim().split_once(' ')?;
        next = parent.parse().ok();
        Some((pid, exe.trim().to_string()))
    });
    programs.take(32)
}

// shortcut: a link no app takes goes unnoticed; only the desktop app's own chats have one.
#[cfg(target_os = "linux")]
fn open_link(url: &str) -> bool {
    // The app must not start with the card's own display choice: see main.rs.
    let Ok(mut opener) = std::process::Command::new("xdg-open").arg(url).env_remove("GDK_BACKEND").spawn() else { return false };
    // It can stay for as long as the app it opened.
    std::thread::spawn(move || opener.wait());
    true
}

#[cfg(target_os = "linux")]
fn show_window(pid: u32) -> bool {
    x11::Screen::open().is_some_and(|screen| screen.window_around(pid).is_some_and(|window| screen.show(window).is_some()))
}

/// Is the window this session is in the one the person is looking at? Nothing, when it cannot be told.
#[cfg(target_os = "linux")]
pub fn in_front(pid: u32) -> Option<bool> {
    let screen = x11::Screen::open()?;
    let window = screen.window_around(pid)?;
    Some(screen.owner(window) == screen.owner(screen.front()?))
}

/// Other programs' windows, as the window manager lists them (its rules: the EWMH standard).
// shortcut: Wayland keeps its windows secret, so there only programs that go through X11 are found; use its portal once it has one for this.
#[cfg(target_os = "linux")]
mod x11 {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Window};
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;

    pub struct Screen {
        pub connection: RustConnection,
        pub root: Window,
    }

    impl Screen {
        pub fn open() -> Option<Self> {
            let (connection, screen) = x11rb::connect(None).ok()?;
            let root = connection.setup().roots.get(screen)?.root;
            Some(Self { connection, root })
        }

        pub fn atom(&self, name: &str) -> Option<u32> {
            Some(self.connection.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom)
        }

        /// Empty for a window that is gone by now.
        fn numbers(&self, window: Window, name: &str) -> Vec<u32> {
            let read = || {
                let property = self.connection.get_property(false, window, self.atom(name)?, AtomEnum::ANY, 0, 4096);
                Some(property.ok()?.reply().ok()?.value32()?.collect())
            };
            read().unwrap_or_default()
        }

        pub fn front(&self) -> Option<Window> {
            self.numbers(self.root, "_NET_ACTIVE_WINDOW").first().copied()
        }

        pub fn owner(&self, window: Window) -> Option<u32> {
            self.numbers(window, "_NET_WM_PID").first().copied()
        }

        /// The nearest program around this one that has a window; any of its windows will do.
        pub fn window_around(&self, pid: u32) -> Option<Window> {
            // The desktop starts most programs, and it and its panels are windows too.
            let desktop = ["_NET_WM_WINDOW_TYPE_DESKTOP", "_NET_WM_WINDOW_TYPE_DOCK"].map(|kind| self.atom(kind));
            let windows = self.numbers(self.root, "_NET_CLIENT_LIST").into_iter();
            let windows: Vec<_> = windows
                .filter(|window| !self.numbers(*window, "_NET_WM_WINDOW_TYPE").iter().any(|kind| desktop.contains(&Some(*kind))))
                .filter_map(|window| Some((self.owner(window)?, window)))
                .collect();
            super::around(pid).find_map(|(pid, _)| windows.iter().find(|(owner, _)| *owner == pid).map(|(_, window)| *window))
        }

        pub fn show(&self, window: Window) -> Option<()> {
            // 2: a person asked for it, so the window manager does not hold it back.
            let ask = ClientMessageEvent::new(32, window, self.atom("_NET_ACTIVE_WINDOW")?, [2, 0, 0, 0, 0]);
            let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            self.connection.send_event(false, self.root, to, ask).ok()?.check().ok()?;
            self.connection.sync().ok()
        }
    }
}

/// The app a program belongs to, leaving out the Claude Code that the desktop app keeps for itself.
#[cfg(any(test, target_os = "macos"))]
fn app_bundle(exe: &str) -> Option<&str> {
    let app = &exe[..exe.find(".app/")? + 4];
    (!app.contains("/Application Support/")).then_some(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_chat_id_becomes_a_link() {
        let url = "claude://code/continue?session=local_8411854a-45af";
        assert_eq!(link("local_8411854a-45af").as_deref(), Some(url));
        for bad in ["", "local_", "8411854a", "local_a&x=1", "local_a b", &format!("local_{}", "a".repeat(65))] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_app_around_a_program_is_the_outermost_one() {
        let code = "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper.app/Contents/MacOS/Code Helper";
        assert_eq!(app_bundle(code), Some("/Applications/Visual Studio Code.app"));
        assert_eq!(app_bundle("/bin/zsh"), None);
        // The desktop app keeps the Claude Code it runs here; opening that would start a second one.
        let own = "/Users/x/Library/Application Support/Claude/claude-code/2/claude.app/Contents/MacOS/claude";
        assert_eq!(app_bundle(own), None);
    }

    #[test]
    fn a_remote_chat_opens_in_the_desktop_app() {
        assert_eq!(link("session_01AbC").as_deref(), Some("claude://claude.ai/epitaxy/session_01AbC"));
        assert_eq!(link("cse_01AbC").as_deref(), Some("claude://claude.ai/cowork/cse_01AbC"));
        for bad in ["session_", "session_a/../b", "session_a?x", "session_a b", "cse_", "cse_a/b", "other_1", "session"] {
            assert_eq!(link(bad), None, "{bad}");
        }
        assert!(!open(0, Some("other_1")), "a chat without a process has no window");
    }

    /// Plays the window manager on an empty screen: `xvfb-run cargo test`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_terminals_window_is_found_through_the_programs_around_a_session() {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, PropMode, WindowClass};
        use x11rb::wrapper::ConnectionExt as _;
        let Some(screen) = x11::Screen::open().filter(|screen| screen.front().is_none()) else {
            return eprintln!("skipped: this needs an empty X11 screen");
        };
        let x = &screen.connection;
        let set = |window, name, kind: AtomEnum, value: &[u32]| {
            x.change_property32(PropMode::REPLACE, window, screen.atom(name).unwrap(), kind, value).unwrap().check().unwrap();
        };
        let window = |owner: u32, kind: &str| {
            let id = x.generate_id().unwrap();
            x.create_window(0, id, screen.root, 0, 0, 9, 9, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap();
            set(id, "_NET_WM_PID", AtomEnum::CARDINAL, &[owner]);
            set(id, "_NET_WM_WINDOW_TYPE", AtomEnum::ATOM, &[screen.atom(kind).unwrap()]);
            id
        };
        let me = std::process::id();
        let mut session = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let panel = window(me, "_NET_WM_WINDOW_TYPE_DOCK");
        let other = window(1, "_NET_WM_WINDOW_TYPE_NORMAL");
        set(screen.root, "_NET_CLIENT_LIST", AtomEnum::WINDOW, &[panel]);
        set(screen.root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW, &[other]);
        assert_eq!(in_front(session.id()), None, "a panel is no terminal");
        let terminal = window(me, "_NET_WM_WINDOW_TYPE_NORMAL");
        set(screen.root, "_NET_CLIENT_LIST", AtomEnum::WINDOW, &[panel, other, terminal]);
        assert_eq!(screen.window_around(session.id()), Some(terminal));
        assert_eq!(in_front(session.id()), Some(false));
        set(screen.root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW, &[terminal]);
        assert_eq!(in_front(session.id()), Some(true));
        assert!(open(session.id(), None));
        session.kill().unwrap();
        session.wait().unwrap();
    }
}
