//! 「誰がファイルを掴んでいるか」を聞く（§9.571）。版の入れ替えを断られたとき、理由を推さずに名前を言うため。

use std::path::PathBuf;

/// `files`を掴んでいるプロセス（「名前（PID n）」）。Windows の Restart Manager に聞く。分からなければ空。
pub fn holders(files: &[PathBuf]) -> Vec<String> {
    imp::holders(files)
}

/// フォルダの中のファイルを、深さ優先で`max`件まで（掴んでいる物を聞くため）。
pub fn files_under(dir: &std::path::Path, max: usize) -> Vec<PathBuf> {
    let (mut out, mut stack) = (Vec::new(), vec![dir.to_path_buf()]);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if out.len() >= max {
                return out;
            }
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
    };

    pub fn holders(files: &[PathBuf]) -> Vec<String> {
        if files.is_empty() {
            return Vec::new();
        }
        let wide: Vec<Vec<u16>> = files.iter().map(|p| p.as_os_str().encode_wide().chain(Some(0)).collect()).collect();
        let names: Vec<PCWSTR> = wide.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        let mut out = Vec::new();
        unsafe {
            let mut session = 0u32;
            let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
            if RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).is_err() {
                return out;
            }
            if RmRegisterResources(session, Some(&names), None, None).is_ok() {
                let (mut need, mut n, mut reasons) = (0u32, 0u32, 0u32);
                let _ = RmGetList(session, &mut need, &mut n, None, &mut reasons);
                if need > 0 {
                    let mut info = vec![RM_PROCESS_INFO::default(); need as usize];
                    n = need;
                    if RmGetList(session, &mut need, &mut n, Some(info.as_mut_ptr()), &mut reasons).is_ok() {
                        for i in info.iter().take(n as usize) {
                            let end = i.strAppName.iter().position(|c| *c == 0).unwrap_or(i.strAppName.len());
                            out.push(format!("{}（PID {}）", String::from_utf16_lossy(&i.strAppName[..end]), i.Process.dwProcessId));
                        }
                    }
                }
            }
            let _ = RmEndSession(session);
        }
        out
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::PathBuf;

    pub fn holders(_files: &[PathBuf]) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_under_stops_at_max() {
        let d = std::env::temp_dir().join(format!("wl-proc-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        for n in ["x", "a/y", "a/b/z"] {
            std::fs::write(d.join(n), "1").unwrap();
        }
        assert_eq!(files_under(&d, 10).len(), 3);
        assert_eq!(files_under(&d, 2).len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
