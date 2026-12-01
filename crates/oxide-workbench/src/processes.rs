//! The machine's running processes, for Attach to Process (S14): each
//! one's id, name, executable and command line, read from the system
//! (macOS's `proc_*` calls and `sysctl`, Linux's `/proc`, Windows' process
//! snapshot), not by running a program. Only the user's own processes
//! (others can't be debugged without privileges), and never OxIDE itself.

pub use crate::language::ProcessInfo;

/// The processes running now, by name.
pub fn list() -> Vec<ProcessInfo> {
    let me = std::process::id();
    let mut all: Vec<ProcessInfo> = platform::list()
        .into_iter()
        .filter(|p| p.pid != me && p.pid != 0)
        .collect();
    all.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.pid.cmp(&b.pid))
    });
    all
}

#[cfg(target_os = "macos")]
mod platform {
    use super::ProcessInfo;

    pub fn list() -> Vec<ProcessInfo> {
        // SAFETY: each call is given a buffer of the size it's told.
        unsafe {
            let n = libc::proc_listallpids(std::ptr::null_mut(), 0);
            if n <= 0 {
                return Vec::new();
            }
            let mut pids = vec![0 as libc::c_int; n as usize + 64];
            let size = (pids.len() * std::mem::size_of::<libc::c_int>()) as libc::c_int;
            let n = libc::proc_listallpids(pids.as_mut_ptr().cast(), size);
            if n <= 0 {
                return Vec::new();
            }
            let uid = libc::getuid();
            pids.truncate(n as usize);
            pids.into_iter()
                .filter_map(|pid| {
                    let mut info: libc::proc_bsdinfo = std::mem::zeroed();
                    let got = libc::proc_pidinfo(
                        pid,
                        libc::PROC_PIDTBSDINFO,
                        0,
                        (&mut info as *mut libc::proc_bsdinfo).cast(),
                        std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int,
                    );
                    if got <= 0 || info.pbi_uid != uid {
                        return None;
                    }
                    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
                    let len = libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32);
                    let path = if len > 0 {
                        String::from_utf8_lossy(&buf[..len as usize]).into_owned()
                    } else {
                        String::new()
                    };
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| {
                            let mut b = [0u8; 256];
                            let l = libc::proc_name(pid, b.as_mut_ptr().cast(), b.len() as u32);
                            String::from_utf8_lossy(&b[..l.max(0) as usize]).into_owned()
                        });
                    if name.is_empty() {
                        return None;
                    }
                    Some(ProcessInfo {
                        pid: pid as u32,
                        command: command_line(pid).unwrap_or_else(|| path.clone()),
                        name,
                        path,
                    })
                })
                .collect()
        }
    }

    /// Its arguments (`KERN_PROCARGS2`: the argument count, the
    /// executable's path, then the arguments, each ending in a zero).
    fn command_line(pid: libc::c_int) -> Option<String> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size: libc::size_t = 0;
        // SAFETY: asked for the size first, then given a buffer that big.
        unsafe {
            if libc::sysctl(
                mib.as_mut_ptr(),
                3,
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            ) != 0
            {
                return None;
            }
            let mut buf = vec![0u8; size];
            if libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buf.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            ) != 0
            {
                return None;
            }
            buf.truncate(size);
            let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?).max(0) as usize;
            let rest = &buf[4..];
            // Past the executable's path and its padding.
            let path_end = rest.iter().position(|b| *b == 0)?;
            let args_start = path_end + rest[path_end..].iter().position(|b| *b != 0)?;
            let args: Vec<String> = rest[args_start..]
                .split(|b| *b == 0)
                .take(argc)
                .map(|a| String::from_utf8_lossy(a).into_owned())
                .collect();
            (!args.is_empty()).then(|| args.join(" "))
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::ProcessInfo;
    use std::os::unix::fs::MetadataExt;

    pub fn list() -> Vec<ProcessInfo> {
        // SAFETY: getuid can't fail.
        let uid = unsafe { libc::getuid() };
        let Ok(dir) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        dir.flatten()
            .filter_map(|e| {
                let pid: u32 = e.file_name().to_str()?.parse().ok()?;
                if e.metadata().ok()?.uid() != uid {
                    return None;
                }
                let base = e.path();
                let name = std::fs::read_to_string(base.join("comm"))
                    .ok()?
                    .trim()
                    .to_string();
                let path = std::fs::read_link(base.join("exe"))
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let command = std::fs::read(base.join("cmdline"))
                    .map(|b| {
                        b.split(|c| *c == 0)
                            .filter(|a| !a.is_empty())
                            .map(|a| String::from_utf8_lossy(a).into_owned())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                Some(ProcessInfo {
                    pid,
                    name,
                    command: if command.is_empty() {
                        path.clone()
                    } else {
                        command
                    },
                    path,
                })
            })
            .collect()
    }
}

#[cfg(windows)]
mod platform {
    use super::ProcessInfo;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    pub fn list() -> Vec<ProcessInfo> {
        let mut out = Vec::new();
        // SAFETY: the snapshot's entries are read into a struct of the size
        // it's told, and the handle is closed.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e) != 0;
            while ok {
                let len = e
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                out.push(ProcessInfo {
                    pid: e.th32ProcessID,
                    command: name.clone(),
                    path: name.clone(),
                    name,
                });
                ok = Process32NextW(snap, &mut e) != 0;
            }
            CloseHandle(snap);
        }
        out
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod platform {
    pub fn list() -> Vec<super::ProcessInfo> {
        Vec::new()
    }
}

#[cfg(all(test, unix))]
mod tests {
    /// This test's process lists itself (named after the test binary)
    /// minus OxIDE's own process, which is this one: so a child it starts
    /// is what's checked for.
    #[test]
    fn a_child_process_is_listed_with_its_command() {
        let mut child = std::process::Command::new("sleep")
            .arg("7")
            .spawn()
            .expect("sleep runs");
        let all = super::list();
        let found = all.iter().find(|p| p.pid == child.id()).cloned();
        let _ = child.kill();
        let _ = child.wait();
        let p = found.expect("listed");
        assert_eq!(p.name, "sleep");
        assert!(p.command.ends_with("sleep 7"), "{}", p.command);
        assert!(
            !all.iter().any(|p| p.pid == std::process::id()),
            "not ourselves"
        );
    }
}
