//! Brings a session's chat to the front: the desktop app at that chat, or the window its terminal is in.

pub fn open(pid: u32, chat: Option<&str>) -> bool {
    chat.and_then(link).is_some_and(|url| open_link(&url)) || show_window(pid)
}

/// The link behind the desktop app's own taskbar menu.
// shortcut: Anthropic does not document it; use a documented link once there is one.
fn link(chat: &str) -> Option<String> {
    let id = chat.strip_prefix("local_")?;
    let valid = (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then(|| format!("claude://code/continue?session={chat}"))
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
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    let mut parents: HashMap<u32, (u32, String)> = HashMap::new();
    // SAFETY: the entry's size is set as the API asks; the handle is checked and closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            parents.insert(entry.th32ProcessID, (entry.th32ParentProcessID, name));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }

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
fn show_window(mut pid: u32) -> bool {
    for _ in 0..32 {
        let id = pid.to_string();
        let Ok(out) = std::process::Command::new("ps").args(["-o", "ppid=,comm=", "-p", &id]).output() else {
            return false;
        };
        let line = String::from_utf8_lossy(&out.stdout);
        let Some((parent, exe)) = line.trim().split_once(' ') else { return false };
        if let Some(app) = app_bundle(exe.trim()) {
            return std::process::Command::new("open").args(["-a", app]).status().is_ok_and(|s| s.success());
        }
        let Ok(parent) = parent.parse() else { return false };
        pid = parent;
    }
    false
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
}
