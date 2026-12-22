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

/// Is the window this session is in the one the person is looking at?
#[cfg(windows)]
pub fn in_front(pid: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let owner = |window| {
        let mut pid = 0;
        // SAFETY: a window that is gone by now leaves the id at 0.
        unsafe { GetWindowThreadProcessId(window, &mut pid) };
        pid
    };
    // SAFETY: no arguments; the result may be null, which matches no window below.
    let front = unsafe { GetForegroundWindow() };
    match console_window(pid) {
        Some(window) => window == front,
        // A program can have several windows; any of them will do.
        None => ancestor_window(pid).is_some_and(|window| owner(window) == owner(front)),
    }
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

#[cfg(not(windows))]
fn open_link(url: &str) -> bool {
    std::process::Command::new("open").arg(url).status().is_ok_and(|s| s.success())
}

/// Brings the app forward, not the tab: macOS asks the person's permission for that.
#[cfg(not(windows))]
fn show_window(pid: u32) -> bool {
    let open = |app: String| std::process::Command::new("open").args(["-a", &app]).status();
    app_around(pid).is_some_and(|app| open(app).is_ok_and(|s| s.success()))
}

/// Is the app this session is in the one the person is looking at?
#[cfg(target_os = "macos")]
pub fn in_front(pid: u32) -> bool {
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
    let path = front.and_then(|app| app.bundleURL()).and_then(|url| url.path());
    path.is_some_and(|path| app_around(pid) == Some(path.to_string()))
}

#[cfg(not(windows))]
fn app_around(mut pid: u32) -> Option<String> {
    for _ in 0..32 {
        let out = std::process::Command::new("ps").args(["-o", "ppid=,comm=", "-p", &pid.to_string()]).output().ok()?;
        let line = String::from_utf8_lossy(&out.stdout);
        let (parent, exe) = line.trim().split_once(' ')?;
        if let Some(app) = app_bundle(exe.trim()) {
            return Some(app.into());
        }
        pid = parent.parse().ok()?;
    }
    None
}

/// The app a program belongs to, leaving out the Claude Code that the desktop app keeps for itself.
#[cfg(any(test, not(windows)))]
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
}
