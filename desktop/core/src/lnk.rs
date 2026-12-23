//! デスクトップの起動ショートカット（.lnk）を作る・読む（§9.552・業務の側へ移したのは §9.801）。
//!
//! `.lnk` はただのファイルではなくシェルのオブジェクトなので、Windows の部品（COM の `IShellLinkW`）で作る。
//! **決めるのは [`crate::app_shortcut`]**（どこへ・どの名前で・上書きしてよいか・前の名前を片付けるか）で、
//! ここは頼まれた1件を作る／読むだけ。

/// 作る1件（Windows 以外では作らないので読まれない）。
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Make<'a> {
    pub path: &'a str,
    pub target: &'a str,
    /// 行き先へ渡す引数（入口へ program フォルダを渡す `--program "…"`・§9.554）。空なら付けない
    pub args: &'a str,
    pub workdir: &'a str,
    pub icon: &'a str,
    pub icon_index: i32,
    pub description: &'a str,
}

/// `.lnk` を作る・読む道具。網は字のファイルで代わりをする（COM は Windows にしか無い）。
pub trait Links {
    fn make(&self, m: &Make) -> Result<(), String>;
    /// 行き先。無いファイルは空。
    fn read(&self, path: &str) -> Result<String, String>;
}

/// 本物（Windows の部品）。
pub struct Shell;

impl Links for Shell {
    fn make(&self, m: &Make) -> Result<(), String> {
        imp::make(m)
    }
    fn read(&self, path: &str) -> Result<String, String> {
        imp::read(path)
    }
}

#[cfg(windows)]
mod imp {
    use super::Make;
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    /// COM を使えるようにして1件こなし、片付ける。
    fn with_link<T>(f: impl FnOnce(&IShellLinkW) -> windows::core::Result<T>) -> Result<T, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| format!("Windows の部品（COM）を使えません: {e}"))?;
            let r = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER).and_then(|l| f(&l));
            CoUninitialize();
            r.map_err(|e| e.message().to_string())
        }
    }

    pub fn make(m: &Make) -> Result<(), String> {
        with_link(|l| unsafe {
            l.SetPath(&HSTRING::from(m.target))?;
            if !m.args.is_empty() {
                l.SetArguments(&HSTRING::from(m.args))?;
            }
            l.SetWorkingDirectory(&HSTRING::from(m.workdir))?;
            l.SetDescription(&HSTRING::from(m.description))?;
            if !m.icon.is_empty() {
                l.SetIconLocation(&HSTRING::from(m.icon), m.icon_index)?;
            }
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(m.path), true)
        })
        .map_err(|e| format!("ショートカットを保存できません（{}）: {e}", m.path))
    }

    pub fn read(path: &str) -> Result<String, String> {
        if !std::path::Path::new(path).is_file() {
            return Ok(String::new()); // 無いファイルは「行き先が空」
        }
        with_link(|l| unsafe {
            l.cast::<IPersistFile>()?.Load(&HSTRING::from(path), STGM_READ)?;
            let mut buf = vec![0u16; 32768];
            l.GetPath(&mut buf, std::ptr::null_mut(), 0)?;
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Ok(String::from_utf16_lossy(&buf[..n]))
        })
        .map_err(|e| format!("ショートカットを読めません（{path}）: {e}"))
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Make;
    const WHY: &str = "ショートカットは Windows でだけ作れます";
    pub fn make(_: &Make) -> Result<(), String> {
        Err(WHY.into())
    }
    pub fn read(_: &str) -> Result<String, String> {
        Err(WHY.into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn make_then_read_gives_same_target() {
        let dir = std::env::temp_dir().join(format!("wl_lnk_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("起動 テスト.vbs");
        std::fs::write(&target, "'x").unwrap();
        let link = dir.join("測定伝送システム.lnk");
        let (l, t, w) = (link.to_string_lossy(), target.to_string_lossy(), dir.to_string_lossy());
        Shell.make(&Make { path: &l, target: &t, args: "", workdir: &w, icon: "", icon_index: 0, description: "説明" }).unwrap();
        // 一時フォルダは 8.3 の短い名前（runner~1）で来ることがあり、読み戻すと長い名前になる——実際の場所で比べる
        let real = |p: &str| std::fs::canonicalize(p).unwrap();
        assert_eq!(real(&Shell.read(&l).unwrap()), real(&t));
        assert_eq!(Shell.read(&dir.join("無い.lnk").to_string_lossy()).unwrap(), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
