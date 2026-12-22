//! Which programs run, and who started them.

#[cfg(windows)]
use std::collections::HashMap;

/// Every process: its id to its parent's id and its program's name.
#[cfg(windows)]
pub fn parents() -> HashMap<u32, (u32, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let mut parents = HashMap::new();
    // SAFETY: the entry's size is set as the API asks; the handle is checked and closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return parents;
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
    parents
}

/// Has this process started another one since then, one that still runs? Yes, when it cannot be told.
#[cfg(windows)]
pub fn started(pid: u32, since_ms: u64) -> bool {
    let parents = parents();
    parents.is_empty()
        || parents.iter().any(|(child, (parent, _))| *parent == pid && start_ms(*child).is_none_or(|at| at >= since_ms))
}

#[cfg(windows)]
fn start_ms(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut start, mut end, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: the handle is checked before use and closed once; the four times outlive the call.
    let read = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let read = GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user);
        CloseHandle(process);
        read
    };
    // Windows counts in steps of 100 ns since 1601.
    let steps = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    (read != 0).then(|| (steps / 10_000).saturating_sub(11_644_473_600_000))
}

/// Has this process started another one since then, one that still runs? Yes, when it cannot be told.
#[cfg(not(windows))]
pub fn started(pid: u32, since_ms: u64) -> bool {
    use std::time::{SystemTime, UNIX_EPOCH};
    let Ok(out) = std::process::Command::new("ps").args(["-axo", "ppid=,etime="]).output() else { return true };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        let mut fields = line.split_whitespace();
        let child = fields.next().and_then(|parent| parent.parse().ok()) == Some(pid);
        // `ps` leaves out the part of a second, so a start can seem up to a second late, never early.
        child && fields.next().and_then(seconds).is_none_or(|ran| now.saturating_sub(ran * 1000) >= since_ms)
    })
}

/// `[[days-]hours:]minutes:seconds`
#[cfg(not(windows))]
fn seconds(time: &str) -> Option<u64> {
    let (days, clock) = time.split_once('-').unwrap_or(("0", time));
    let mut sum = 0;
    for part in clock.split(':') {
        sum = sum * 60 + part.parse::<u64>().ok()?;
    }
    Some(days.parse::<u64>().ok()? * 86_400 + sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn a_running_child_counts_from_when_it_started() {
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        let me = std::process::id();
        let before = now();
        assert!(!started(me, before + 60_000));
        // Waits for its input, so it runs until it is stopped here.
        let program = if cfg!(windows) { "findstr" } else { "cat" };
        let args: &[&str] = if cfg!(windows) { &["x"] } else { &[] };
        let mut child = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert!(started(me, before));
        assert!(!started(me, now() + 5_000));
        assert!(!started(child.id(), before));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn running_time_is_read_in_seconds() {
        assert_eq!(seconds("00:07"), Some(7));
        assert_eq!(seconds("02:01:07"), Some(7267));
        assert_eq!(seconds("1-00:00:01"), Some(86_401));
        assert_eq!(seconds("x"), None);
    }
}
