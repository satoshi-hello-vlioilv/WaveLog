//! OS が答える、この端末の名前とユーザー名（§9.808）。使える名前かの判定と、設定・環境変数との順番は呼び手（`plan_live`・`access_calc`）。
//!
//! **Windows の PC 名は `ComputerNamePhysicalDnsHostname`**（Python の `socket.gethostname()` と同じ答え）。環境変数の
//! `COMPUTERNAME` は NetBIOS の名前で、**15文字で切れて大文字になる**——アクセス権限マスタに長い名前で登録した端末が、
//! 別の端末と読まれて権限を失う。

/// OS のホスト名（引けなければ空）。
#[cfg(not(windows))]
pub fn host() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|s| s.trim().to_string()).unwrap_or_default()
}

/// この端末を動かしている人の名前（引けなければ空）。
#[cfg(not(windows))]
pub fn user() -> String {
    let uid = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("Uid:").and_then(|r| r.split_whitespace().next().map(str::to_string))))
        .unwrap_or_default();
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                let f: Vec<&str> = l.split(':').collect();
                (f.len() > 2 && f[2] == uid).then(|| f[0].to_string())
            })
        })
        .unwrap_or_default()
}

#[cfg(windows)]
pub fn host() -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetComputerNameExW(kind: i32, buffer: *mut u16, size: *mut u32) -> i32;
    }
    const PHYSICAL_DNS_HOSTNAME: i32 = 5;
    // SAFETY: 渡した長さまでしか書かれない（`text` が長さを渡す）
    text(|buf, size| unsafe { GetComputerNameExW(PHYSICAL_DNS_HOSTNAME, buf, size) })
}

#[cfg(windows)]
pub fn user() -> String {
    #[link(name = "advapi32")]
    extern "system" {
        fn GetUserNameW(buffer: *mut u16, size: *mut u32) -> i32;
    }
    // SAFETY: 渡した長さまでしか書かれない（`text` が長さを渡す）
    text(|buf, size| unsafe { GetUserNameW(buf, size) })
}

/// 「入れ物と長さを渡すと字を書く」形の OS の口から字を読む。終わりの印（0）までを採る（長さに印を数える口と数えない口がある）。
#[cfg(windows)]
fn text(ask: impl Fn(*mut u16, *mut u32) -> i32) -> String {
    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    if ask(buf.as_mut_ptr(), &mut size) == 0 {
        return String::new();
    }
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_os_says_who_we_are() {
        assert!(!super::host().is_empty(), "ホスト名を引ける");
        assert!(!super::user().is_empty(), "ユーザー名を引ける");
    }

    /// 15文字で切れる `COMPUTERNAME` は、OS の答えの頭と同じ（切れていなければ同じ字）。
    #[cfg(windows)]
    #[test]
    fn the_environment_name_is_the_head_of_the_real_one() {
        let env = std::env::var("COMPUTERNAME").unwrap_or_default().to_uppercase();
        assert!(super::host().to_uppercase().starts_with(&env), "{} / {env}", super::host());
    }
}
