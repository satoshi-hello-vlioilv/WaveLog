//! デスクトップの起動ショートカットとアイコン（§9.410・§9.801）。
//!
//! 利用者の指示⑤「デスクトップにWaveLogの起動ショートカットを作成する機能が欲しいです。アイコンも設定できますか？」
//!
//! `.lnk` は Windows の部品でしか作れないので、ここでは**行き先を書いた字のファイル**で代わりをする（[`TextLinks`]）。本物の`.lnk`を作って
//! 読み戻すのと、短い名前（8.3）の読み替えは、Windows の CI の`cargo test`と窓の自己診断が見る。固定するのは:
//!  1. アイコンは**コードで描いて**`.ico`として読める形になっている（同じ絵を2箇所に持たない・§9.410）
//!  2. 行き先は**毎日の入口1本**＝この PC の決まった場所の exe（§9.554）
//!  3. **作れない端末は理由を返す**（黙って失敗しない）
//!  4. アイコンの指定は**読めないものを黙って既定へ落とさない**（§9.231）
//!  5. 「作成済みか」は名前ではなく**行き先**で見る（§9.568）・別の物は断りなく上書きしない（§9.446）

use crate::kit::{read, root, Net, Temp};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use wavelog_core::app_shortcut::{default_icon, rename_from, safe_name, same_path, Desk, DEFAULT_NAME as DN};
use wavelog_core::lnk::{Links, Make};

/// `.lnk` の代わり: 行き先と引数を JSON で書いた字のファイル。中の字を渡すと、作るのをその理由で断る。
struct TextLinks(&'static str);

impl Links for TextLinks {
    fn make(&self, m: &Make) -> Result<(), String> {
        if !self.0.is_empty() {
            return Err(self.0.into());
        }
        let v = json!({"target": m.target, "args": m.args, "workdir": m.workdir, "icon": m.icon, "iconIndex": m.icon_index});
        std::fs::write(m.path, v.to_string()).map_err(|e| e.to_string())
    }
    fn read(&self, path: &str) -> Result<String, String> {
        let Ok(b) = std::fs::read(path) else { return Ok(String::new()) };
        let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        Ok(v["target"].as_str().unwrap_or("").into())
    }
}

/// 1つの場面: 一時のフォルダに、アプリ・入口・デスクトップ・控えの置き場を作る。
struct Scene {
    dir: Temp,
    asks: bool,
    why: &'static str,
    refuse: &'static str,
    /// 前の置き場（パス設定マスタ）の値
    before: Value,
}

impl Scene {
    fn new() -> Scene {
        let dir = Temp::new("shortcut");
        for p in ["app", "local/desktop", "desk", "public", "runtime", "twin"] {
            std::fs::create_dir_all(dir.at(p)).expect("場面");
        }
        let s = Scene { dir, asks: true, why: "", refuse: "", before: json!({}) };
        std::fs::write(s.entry(), "x").expect("入口");
        s
    }

    fn entry(&self) -> PathBuf {
        self.dir.at("local/desktop/WaveLog.exe")
    }

    /// その置き場（`desk`・`public`）に、その行き先のショートカットを置く。
    fn put(self, at: &str, name: &str, to: PathBuf) -> Scene {
        std::fs::write(self.dir.at(at).join(format!("{name}.lnk")), json!({"target": to}).to_string()).expect("前からある物");
        self
    }

    /// 入口を指す物（＝自分が作った物）。
    fn mine(self, name: &str) -> Scene {
        let to = self.entry();
        self.put("desk", name, to)
    }

    /// 前の行き先（Start.vbs）を指す物。
    fn legacy(self, name: &str) -> Scene {
        let to = self.dir.at("app/Start.vbs");
        self.put("desk", name, to)
    }

    /// 利用者が自分で作った、別の物。
    fn other(self, name: &str) -> Scene {
        let to = self.dir.at("other.exe");
        self.put("desk", name, to)
    }

    /// この PC の控え（`runtime`）・Store 版の Python が専用の写しへ書いた控え（`twin`）。
    fn saved(self, at: &str, v: Value) -> Scene {
        std::fs::write(self.dir.at(at).join("shortcut.json"), v.to_string()).expect("控え");
        self
    }

    fn named(self, name: &str) -> Scene {
        self.saved("runtime", json!({"shortcut_name": name}))
    }

    fn with<T>(&self, f: impl FnOnce(&Desk) -> T) -> T {
        let before = |k: &str| self.before[k].as_str().unwrap_or("").to_string();
        let links = TextLinks(self.refuse);
        f(&Desk {
            root: self.dir.at("app"),
            entry: self.entry(),
            desktop: self.dir.at("desk"),
            public: self.dir.at("public"),
            runtime: vec![self.dir.at("runtime"), self.dir.at("twin")],
            asks: self.asks,
            why: self.why.into(),
            before: &before,
            links: &links,
        })
    }

    fn status(&self) -> Value {
        self.with(|d| d.status(""))
    }

    fn create(&self, name: &str, icon: &str) -> Value {
        self.with(|d| d.create(name, icon, "tester", false))
    }

    fn migrate(&self) -> String {
        self.with(|d| d.migrate())
    }

    /// デスクトップに在るショートカットの名前（名前の順）。
    fn names(&self) -> Vec<String> {
        let all = std::fs::read_dir(self.dir.at("desk")).expect("デスクトップ").map(|e| e.expect("1件").path());
        let mut out: Vec<String> = all.filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
        out.sort();
        out
    }

    fn lnk(&self, name: &str) -> Value {
        json_at(&self.dir.at("desk").join(format!("{name}.lnk")))
    }

    /// この PC に残した控え（無ければ null）。
    fn control(&self) -> Value {
        json_at(&self.dir.at("runtime/shortcut.json"))
    }
}

fn json_at(p: &Path) -> Value {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

fn text(p: impl AsRef<Path>) -> String {
    p.as_ref().to_string_lossy().into_owned()
}

fn has(v: &Value, word: &str) -> bool {
    v.as_str().is_some_and(|s| s.contains(word))
}

pub fn run(t: &mut Net) {
    icon(t);
    target(t);
    cannot(t);
    words(t);
    memory(t);
    replace(t);
    migrate(t);
    offer(t);
    doors(t);
}

/// 1. アイコン
fn icon(t: &mut Net) {
    let dir = Temp::new("icon");
    let place = dir.at("icon");
    let made = default_icon(&place).expect("既定の絵");
    let ico = std::fs::read(&made).expect("既定の絵");
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]);
    let head = [u16_at(0), u16_at(2)];
    t.rec(".ico の頭が規格どおり（予約0・種類1＝アイコン）", head == [0, 1], format!("{head:?}"));
    // 1件16バイト: 大きさ（0＝256）…長さ・場所
    let rows: Vec<(usize, usize, usize)> = (0..u16_at(4) as usize)
        .map(|i| 6 + 16 * i)
        .map(|at| (if ico[at] == 0 { 256 } else { ico[at] as usize }, u32_at(at + 8) as usize, u32_at(at + 12) as usize))
        .collect();
    let sizes: Vec<usize> = rows.iter().map(|r| r.0).collect();
    let inside = rows.iter().all(|(_, len, at)| *len > 0 && at + len <= ico.len());
    t.rec("どの絵も中身の場所と長さが合っている（読める）", inside, format!("{sizes:?}"));
    let all = [16, 32, 48, 256].iter().all(|n| sizes.contains(n));
    t.rec("Windowsが使う大きさ（16/32/48/256）が全部入っている", all, format!("{sizes:?}"));
    // **大きい絵だけPNG**（古いシェルは小さい寸法のPNGを読まないことがある・§9.410）
    let at = |n: usize| rows.iter().find(|r| r.0 == n).expect("その大きさ").2;
    let png = ico[at(256)..].starts_with(b"\x89PNG\r\n\x1a\n");
    t.rec("256の絵はPNGで入っている", png, "");
    let dib = [0, 4, 8].map(|n| u32_at(at(16) + n));
    t.rec("小さい絵はDIB（BITMAPINFOHEADER・高さは2倍で書く決まり）", dib == [40, 16, 32], format!("{dib:?}"));
    let rgba = wavelog_core::app_icon::render(48);
    let shown = |c: [u8; 3]| rgba.chunks(4).any(|p| p[3] > 200 && p[..3] == c);
    let seen = [[0xea, 0xf3, 0xf4], [0x08, 0x7c, 0x89], [0xf5, 0xa3, 0x0a]].map(shown);
    t.rec("描いた絵に地・枠・点の色が出ている（真っ黒・真っ白でない）", seen == [true; 3], format!("{seen:?}"));
    std::fs::write(&made, "old").expect("絵を書き換える");
    default_icon(&place);
    let kept = std::fs::read(&made).expect("絵") == b"old";
    std::fs::write(made.with_extension("ver"), "1").expect("作りの印");
    default_icon(&place);
    let again = std::fs::read(&made).expect("絵") == ico;
    t.rec("絵を描き直すのは作りの印（.ver）が変わったときだけ", kept && again, format!("{kept} {again}"));
    let build = read("desktop/build.rs");
    let one = build.contains("#[path = \"core/src/app_icon.rs\"]") && !build.contains("Command");
    t.rec("窓の exe の絵も同じ描き手（build.rs は絵を持たない・ほかの物も呼ばない）", one, "");
}

/// 2. 行き先は毎日の入口1本
fn target(t: &mut Net) {
    let s = Scene::new();
    let out = s.create("", "");
    let got = s.lnk(DN);
    let ok = got["target"] == json!(s.entry()) && got["workdir"] == json!(s.dir.at("app"));
    t.rec("行き先は入口の exe・作業フォルダはアプリのフォルダ（§9.554）", ok, got.to_string());
    let args = format!("--program \"{}\"", text(s.dir.at("app/program")));
    t.rec("入口へ渡す引数は program フォルダ（ショートカットがどの中身を使うかを持つ）", got["args"] == json!(args), got["args"].to_string());
    let ok = out["ok"] == true && out["created"] == true && out["iconSource"] == "既定" && out["iconUsed"] == got["icon"];
    t.rec("作れたことと、使った絵の出どころを返す", ok, out.to_string());
    let here = Path::new(got["icon"].as_str().unwrap_or("")).parent() == Some(&s.dir.at("runtime"));
    t.rec("絵はこの PC の控えの置き場（ほかのプログラムからも見える・§9.496）", here, got["icon"].to_string());
    let [launch, locate, main] = ["launch", "locate", "main"].map(|n| read(&format!("desktop/src/{n}.rs")));
    let one = launch.contains("desktop_dir().join(EXE)")
        && main.contains("app_shortcut::set_entry(launch::entry_path())")
        && locate.contains("pub use wavelog_core::app_shortcut::PROGRAM_ARG;");
    t.rec("入口の場所は窓が答え、引数の字は窓と同じ物を読む", one, "");
    let none = !main.contains("--lnk") && !root().join("desktop/src/lnk.rs").exists();
    t.rec("窓の副コマンド（--lnk）・補助スクリプトの道は残っていない", none, "");
}

/// 3. 作れない端末は理由を返す
fn cannot(t: &mut Net) {
    let s = Scene { why: "この機能はWindowsでだけ使えます（この端末は linux）", ..Scene::new() };
    let (st, out) = (s.status(), s.create("回帰", ""));
    let ok = out["ok"] == false && has(&out["error"], "Windows") && s.names().is_empty();
    t.rec("作れない端末では作らず、理由を返す", ok, out.to_string());
    let keys = ["link", "target", "exists", "defaultName", "savedName", "linkTarget", "mine", "createAt", "iconSuffixes"];
    let lost: Vec<&str> = keys.into_iter().filter(|k| st.get(k).is_none()).collect();
    let ok = st["supported"] == false && has(&st["why"], "Windows") && st["offer"] == false && lost.is_empty();
    t.rec("状態は「作れるか・どこへ・何を起動するか」を全部答える", ok, format!("足りない鍵 {lost:?}"));
    let s = Scene { refuse: "ショートカットを保存できません（X）: アクセスが拒否されました", ..Scene::new() };
    let out = s.create("", "");
    let ok = out["ok"] == false && has(&out["error"], "アクセスが拒否") && s.control().is_null();
    t.rec("Windows の断りの理由をそのまま返す（作っていなければ控えも残さない）", ok, out.to_string());
}

/// 4. 名前とアイコンの読み方
fn words(t: &mut Net) {
    t.rec("ファイル名に使えない字は落とす", safe_name("a/b:c*?") == "abc", "");
    t.rec("空の名前は既定へ戻す・既定は「WaveLog」（§9.627）", safe_name("   ") == "WaveLog" && DN == "WaveLog", "");
    let s = Scene::new();
    let out = s.create("x", "C:/nowhere/none.ico");
    let ok = out["ok"] == false && has(&out["error"], "見つかりません") && s.names().is_empty();
    t.rec("無いアイコンを指定したら断る（黙って既定へ落とさない・§9.231）", ok, out.to_string());
    let out = s.create("x", "C:/x/icon.png");
    let ok = out["ok"] == false && has(&out["error"], ".ico") && has(&out["error"], ".png");
    t.rec("使えない拡張子は理由を付けて断る", ok, out.to_string());
    let out = s.create("x", &text(s.dir.at("app")));
    t.rec("拡張子の無い指定も断る", out["ok"] == false && has(&out["error"], "拡張子なし"), out.to_string());
    let exe = s.dir.at("app/a,b.EXE");
    std::fs::write(&exe, "x").expect("絵を持つ exe");
    let out = s.create("x", &text(&exe));
    let got = s.lnk("x");
    let said = out["iconSource"] == "指定" && out["iconUsed"] == json!(format!("{},0", text(&exe)));
    let ok = out["ok"] == true && said && got["icon"] == json!(exe) && got["iconIndex"] == 0;
    t.rec("exe を指定したら中の最初の絵を使う（読点のある道でも）", ok, out["iconUsed"].to_string());
}

/// 5. 名前と絵は「作った側」がこの PC に残す（§9.445・§9.568）
fn memory(t: &mut Net) {
    let s = Scene::new();
    s.create("試し 測定", "");
    let c = s.control();
    let ok = c["shortcut_name"] == "試し 測定" && c["shortcut_icon"] == "" && c["by"] == "tester" && has(&c["at"], "20");
    t.rec("作れたら名前と絵をこの PC の控えへ残す（誰が・いつも）", ok, c.to_string());
    let st = s.status();
    let ok = st["exists"] == true && st["mine"] == true && st["name"] == "試し 測定" && st["savedName"] == "試し 測定";
    t.rec("名前を渡されなければ残した名前で答える（作成済みと言える）", ok, st["name"].to_string());
    let old = || json!({"shortcut_name": "昔の名前", "shortcut_icon": "C:/x/a.ico"});
    let st = Scene { before: old(), ..Scene::new() }.status();
    let ok = st["savedName"] == "昔の名前" && st["icon"] == "C:/x/a.ico";
    t.rec("この PC の控えがまだ無ければ、前の置き場（パス設定マスタ）を読む", ok, st["savedName"].to_string());
    let st = Scene { before: old(), ..Scene::new().named("") }.status();
    t.rec("控えが在れば、空でも控えが正", st["savedName"] == "", st["savedName"].to_string());
    let s = Scene::new().saved("twin", json!({"shortcut_name": "Store の控え"}));
    let st = s.status();
    t.rec("Store 版の Python が専用の写しへ書いた控えも読む（§9.801）", st["savedName"] == "Store の控え", st["savedName"].to_string());
    s.create("新しい名前", "");
    let ok = s.control()["shortcut_name"] == "新しい名前" && s.status()["savedName"] == "新しい名前";
    t.rec("書くのは本物の置き場だけ（次からはそちらを読む）", ok, s.control().to_string());
    let keys = read("desktop/core/src/path_config_write.rs");
    let ok = keys.contains("\"shortcut_name\"") && keys.contains("\"shortcut_icon\"");
    t.rec("前の置き場の鍵は残してある（読むために要る）", ok, "");
}

/// 6. すでに在るときは上書き・名前を変えたら付け替え（§9.446、利用者の指示）
fn replace(t: &mut Net) {
    let s = Scene::new().mine(DN);
    let ok = s.create(DN, "")["ok"] == true && s.names() == [DN];
    t.rec("自分が作った物は、断りなく上書きする", ok, "");
    let s = Scene::new().other(DN);
    let out = s.create(DN, "");
    let still = has(&out["linkTarget"], "other.exe") && has(&s.lnk(DN)["target"], "other.exe");
    let ok = out["ok"] == false && out["needConfirm"] == true && still;
    t.rec("別の物の上は、確かめれば進めることと行き先を返して断る", ok, out.to_string());
    let out = s.with(|d| d.create(DN, "", "tester", true));
    let ok = out["ok"] == true && s.lnk(DN)["target"] == json!(s.entry());
    t.rec("確かめたあと（overwrite）なら上書きする", ok, out.to_string());
    let s = Scene::new().mine("旧名").named("旧名");
    let out = s.create("新名", "");
    let ok = s.names() == ["新名"] && out["renamedFrom"] == "旧名";
    t.rec("名前を変えたら、前に作ったほうを片付ける", ok, format!("{:?}", s.names()));
    let s = Scene::new().other("旧名").named("旧名");
    let out = s.create("新名", "");
    let ok = s.names() == ["新名", "旧名"] && out["renamedFrom"] == "";
    t.rec("前の名前の物でも、自分が作った物でなければ触らない", ok, format!("{:?}", s.names()));
    let got = [("旧名", "新名"), ("同じ", "同じ"), ("", "新名"), ("a/b", "ab")].map(|(a, b)| rename_from(a, b));
    t.rec("名前を変えたときだけ前の名前を返す（使えない字を落としてから比べる）", got == ["旧名", "", "", ""], format!("{got:?}"));
    let at = |p: &str| text(root().join(p));
    let same = same_path(&at("CLAUDE.md"), &at("tests/../CLAUDE.md")) && same_path(&at("無い/x"), &at("無い/x"));
    let differ = !same_path(&at("a.lnk"), &at("b.lnk")) && !same_path("", "");
    t.rec("同じ道は書き方が違っても同じと見る（`..`は畳む）・空はどことも同じでない", same && differ, "");
}

/// 7. 前の行き先（Start.vbs）からの付け替え（§9.554）
fn migrate(t: &mut Net) {
    let s = Scene::new().legacy("測定");
    let pic = s.dir.at("a.ico");
    std::fs::write(&pic, "x").expect("絵");
    let s = s.saved("runtime", json!({"shortcut_name": "測定", "shortcut_icon": pic}));
    let (st, said, got) = (s.status(), s.migrate(), s.lnk("測定"));
    let ok = st["legacy"] == true && st["mine"] == true && said.contains("付け替えました");
    let kept = got["target"] == json!(s.entry()) && got["icon"] == json!(pic);
    t.rec("行き先が Start.vbs なら入口へ付け替える（名前と絵は残した値のまま）", ok && kept, said);
    let said = s.migrate();
    t.rec("もう入口を指していれば何もしない", said.is_empty(), said);
    let s = Scene::new().other(DN);
    let ok = s.migrate().is_empty() && has(&s.lnk(DN)["target"], "other.exe");
    t.rec("利用者が自分で作った別のショートカットは触らない", ok, "");
    let s = Scene::new();
    t.rec("ショートカットが無ければ作らない（作るのは利用者が「表示」から）", s.migrate().is_empty() && s.names().is_empty(), "");
    let s = Scene::new().legacy("測定伝送システム").named("測定伝送システム");
    s.migrate();
    t.rec("前の既定の名前のままなら、いまの既定の名前で作り直す（§9.627）", s.names() == [DN], format!("{:?}", s.names()));
    let (lib, app) = (read("desktop/core/src/lib.rs"), read("desktop/core/src/app_shortcut.rs"));
    let ok = lib.contains("app_shortcut::start()") && app.contains("if !in_window() {\n        return;") && app.contains("shortcut-migrate");
    t.rec("付け替えは起動の背景処理の1箇所から・窓の中でだけ・裏の糸で（起動を待たせない）", ok, "");
}

/// 8. 起動アイコンが無ければ作るか聞く（§9.559）。「作成済みか」は名前ではなく行き先で見る（§9.568、利用者の報告）
fn offer(t: &mut Net) {
    let asks = |s: Scene| s.status()["offer"] == true;
    t.rec("何も無ければ聞く", asks(Scene::new()), "");
    t.rec("窓の外・自己診断では聞かない", !asks(Scene { asks: false, ..Scene::new() }), "");
    t.rec("既定の名前で作った → 聞かない", !asks(Scene::new().mine(DN)), "");
    let kept = Scene::new().mine(DN).named("WaveLog 測定");
    t.rec("作ったあと別の名前が残っていても聞かない（利用者の報告の形）", !asks(kept), "");
    t.rec("デスクトップで名前を変えても聞かない", !asks(Scene::new().mine("測定アプリ")), "");
    let s = Scene::new();
    let to = s.entry();
    t.rec("みんなのデスクトップに在れば聞かない", !asks(s.put("public", DN, to)), "");
    t.rec("前の行き先（Start.vbs）の物も自分の物と見る", !asks(Scene::new().legacy("測定")), "");
    let s = Scene::new().other(DN);
    let (st, free) = (s.status(), format!("{DN}（2）"));
    let ok = st["offer"] == true && st["createAt"].as_str().is_some_and(|p| p.ends_with(&format!("{free}.lnk")));
    t.rec("同じ名前の別の物だけなら聞き、作る先は空いている名前", ok, st["createAt"].to_string());
    let ok = s.create("", "")["ok"] == true && s.names() == [DN, &free];
    t.rec("そのまま作ると空いている名前で作る（他人の物を消さない）", ok, format!("{:?}", s.names()));
    let s = Scene::new();
    t.rec("断ると控え、次からは聞かない", s.with(|d| d.decline()) && !asks(s), "");
    for old in ["測定伝送システム", "測定伝送システム（2）"] {
        let st = Scene::new().mine(old).named(old).status();
        let ok = st["savedName"] == "" && st["exists"] == true && st["offer"] == false;
        let name = format!("前の既定の名前「{old}」の控えは決めた名前と読まない（作成済みは行き先で見つける・§9.627）");
        t.rec(&name, ok, st["savedName"].to_string());
    }
    let own = "測定伝送システム A";
    let st = Scene::new().mine(own).named(own).status();
    t.rec("前の既定の名前を含む別の名前は、決めた名前のまま", st["savedName"] == own, st["savedName"].to_string());
    let s = Scene::new().mine("測定伝送システム").named("測定伝送システム");
    let out = s.create("", "");
    let ok = s.names() == [DN] && out["renamedFrom"] == "測定伝送システム";
    t.rec("前の既定の名前の端末で作り直すと「WaveLog」になり、前のほうは片付ける", ok, format!("{:?}", s.names()));
}

/// どのモードから通すか・使わなくなった物の片付け
fn doors(t: &mut Net) {
    let acc = read("desktop/core/src/access_calc.rs");
    let all = ["create", "decline"].iter().all(|k| acc.contains(&format!("(\"core.app_shortcut_{k}\", &[\"edit\", \"schedule\", \"view\"])")));
    t.rec("作る・断る口はどのモードからでも通す（この端末の机と控えにしか触らない）", all, "");
    let life = read("desktop/core/src/life.rs");
    let local = life.split_once("RETIRED_LOCAL").map_or("", |(_, rest)| rest);
    t.rec("使わなくなった補助スクリプトは端末の手元から片付ける（§9.552）", local.contains("\"make_shortcut.vbs\""), "");
}
