//! デモモードの中身を作る（§9.737・§9.759・§9.803）と、入切の口（`/api/demo`・§9.736）。
//!
//! デモモード（`paths::demo_active()`）は、マスタの置き場を3つ（db_dir・master_db_path・records_db_path）だけデモ用の置き場
//! （`<ローカル領域>/demo/db`）へ差し替える。共有へ向かう置き場（仕掛・品質・共有の予定）は**マスタの「パス設定マスタ」から来る**
//! ので、デモのマスタに「デモの置き場の中を指す設定」を入れておく。中身は2通り:
//!
//! * 仮データ（`sample`）: 仮の設備・仕掛・品質・予定を作る（同じ中身が毎回できる）。
//! * 実データの写し（`real`）: いまのマスタ・元データ・予定を写し取る。読むのは**手元の写しだけ**（共有は直接読まない・
//!   docs/SHARED_READ.md）。写した時点のまま止まり、測定の記録は写さない。
//!
//! **書く先はデモの置き場の中だけ**（[`Place`]）。実運用のマスタ・元データへは1つも書かない——マスタへ書く道具も、
//! 実運用のマスタを開く`master_http`を使わず、[`Place::open_master`] だけを通す。

use crate::master_http::{body_of, denied, known_only};
use crate::plan_live::{live_flags, me};
use crate::roles::{role_can, DEFAULT};
use crate::schedule_plan_write::{self as spw, Who};
use crate::{atomic_io, datasource, equipment_master, mirror_service, paths, plan_prep, pyish, sqlfn, tables, textnorm, Ask, Reply};
use rusqlite::{params, params_from_iter, Connection};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// 中身の作りの版。変えたら古い中身は作り直す。
const VERSION: i64 = 2;
const MARK: &str = "seed.json";
pub const SAMPLE: &str = "sample";
pub const REAL: &str = "real";
pub const EQUIPMENTS: [&str; 2] = ["デモ設備A", "デモ設備B"];
pub const LOTS_PER_EQUIPMENT: usize = 24;
/// 仮の予定（設備ごと・先頭のロットから）。
pub const PLAN_PER_EQUIPMENT: usize = 6;
const PLAN_MINUTES: i64 = 45;
const WHO: &str = "demo";
/// 写したマスタのうち、共有・外の置き場を指さないように空へ戻す設定。
const CLEARED: [&str; 5] = ["records_share_dir", "records_backup_export_path", "update_dir", "rne_assets_dir", "rne_conf_path"];

const NOW_COLS: [&str; 13] = [
    "ロット番号",
    "鋳造番号",
    "製造材質",
    "製造調質",
    "用途名",
    "BOX設計_設備名",
    "検査番号",
    "オーダー番号",
    "取引先",
    "納入先",
    "設計_設備ｺｰｽ",
    "実績_設備ｺｰｽ",
    "残仕掛設備ｺｰｽ",
];
const QUALITY_COLS: [&str; 6] = ["ロット番号", "鋳造番号", "製造材質", "検査結果", "公差判定", "測定者"];

type Res<T> = Result<T, String>;

fn text_of(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// デモの置き場（`<ローカル領域>/demo`）。書く先は全部この中。
pub struct Place {
    root: PathBuf,
}

/// 写す元データ1つ。`files` は（名前・手元の写し。まだ写しが無ければ None）。
pub struct Real {
    pub key: String,
    pub label: String,
    /// 設備ごとのファイルを置いたフォルダか。
    pub folder: bool,
    pub files: Vec<(String, Option<PathBuf>)>,
}

impl Place {
    pub fn at(root: PathBuf) -> Place {
        Place { root }
    }

    pub fn here() -> Place {
        Place::at(paths::demo_root())
    }

    pub fn source_dir(&self) -> PathBuf {
        self.root.join("source")
    }

    /// デモの共有の予定（実際は手元の1ファイル）。
    pub fn share_file(&self) -> PathBuf {
        self.root.join("share").join("schedule.sqlite3")
    }

    pub fn master_file(&self) -> PathBuf {
        self.root.join("db").join("master.sqlite3")
    }

    fn open_master(&self) -> Res<Connection> {
        open_new(&self.master_file())
    }

    /// 印（中身の版と種類）。無い・読めない・版が違うなら None＝まだ作っていない。
    fn mark(&self) -> Option<Value> {
        let v: Value = serde_json::from_slice(&std::fs::read(self.root.join(MARK)).ok()?).ok()?;
        (v["version"].as_i64() == Some(VERSION)).then_some(v)
    }

    fn set_mark(&self, more: Value) -> Res<()> {
        let mut v = json!({"version": VERSION});
        if let (Some(o), Some(m)) = (v.as_object_mut(), more.as_object()) {
            o.extend(m.clone());
        }
        crate::atomic_io::put(&self.root.join(MARK), v.to_string()).map_err(text_of)
    }

    /// 中身の種類（まだ作っていなければ None）。
    pub fn kind(&self) -> Option<String> {
        Some(self.mark()?["kind"].as_str().unwrap_or(SAMPLE).to_string())
    }

    /// 前の版（Python）が仮の設備・予定を入れ残した印（`plan:false`・`equipment:false`）か。
    fn half_made(&self) -> bool {
        self.mark().is_some_and(|m| m["plan"] == json!(false) || m["equipment"] == json!(false))
    }

    fn clear(&self) -> Res<()> {
        if self.root.exists() {
            std::fs::remove_dir_all(&self.root).map_err(|e| format!("デモの置き場を空にできません（{}）: {e}", self.root.display()))?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- 仮データ
    /// 仮データを用意する。→ 作ったか（もう在れば何もしない＝偽）。
    pub fn build(&self, reset: bool) -> Res<bool> {
        if !reset && self.kind().as_deref() == Some(SAMPLE) && !self.half_made() {
            return Ok(false);
        }
        // 実データの写しへ仮データを重ねない（マスタの中身が混ざる）。途中で止まった入れ残しも持ち越さない
        self.clear()?;
        let rows = lots();
        let d = self.source_dir();
        let (now, def, act) = (d.join("sikalotnow_demo.sqlite3"), d.join("sikalotdef_demo.sqlite3"), d.join("sikalotact_demo.sqlite3"));
        make_table(&now, &now_ddl(), "仕掛", &NOW_COLS, &rows)?;
        make_table(&def, QUALITY_DDL, "品質データ", &QUALITY_COLS, &quality(&rows))?;
        make_table(&act, ACTUAL_DDL, "実績", &[], &[])?;
        let c = self.open_master()?;
        for (k, v) in [
            ("sikalot_source", "local".to_string()),
            ("sikalotnow_path", show(&now)),
            ("sikalotdef_path", show(&def)),
            ("sikalotact_path", show(&act)),
            ("schedule_share_path", show(&self.share_file())),
        ] {
            set_config(&c, k, &v)?;
        }
        seed_sources(&c)?;
        equipment_master::seed(&c, WHO, &EQUIPMENTS.map(String::from)).map_err(text_of)?;
        self.seed_plan(&rows)?;
        self.set_mark(json!({"kind": SAMPLE, "plan": true, "equipment": true}))?;
        Ok(true)
    }

    fn seed_plan(&self, rows: &[Map<String, Value>]) -> Res<()> {
        let share = self.share_file();
        make_dir(&share)?;
        let who = Who { uid: WHO.into(), pc: String::new() };
        for eq in EQUIPMENTS {
            for r in rows.iter().filter(|r| r["BOX設計_設備名"] == json!(eq)).take(PLAN_PER_EQUIPMENT) {
                let op = json!({"op": "add", "master": show(&self.master_file()), "equipment": eq, "kind": "作業", "lotNo": r["ロット番号"],
                                "inspectionNo": r["検査番号"], "castingNo": r["鋳造番号"], "detail": r, "estimateMinutes": PLAN_MINUTES});
                spw::write_file(&share, &who, &op).map_err(|e| format!("仮の予定を入れられません: {e:?}"))?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- 実データの写し
    /// 実データの写しをデモの置き場へ作る。→ 何を写せて何を写せなかったかの報告。
    pub fn import(&self, master: &Path, sources: &[Real], schedule: Option<&Path>) -> Res<Value> {
        self.clear()?;
        copy_sqlite(master, &self.master_file())?;
        let c = self.open_master()?;
        let (mut report, mut all_skipped) = (vec![], vec![]);
        for s in sources {
            let folder = safe_name(&s.key, "source");
            let d = self.source_dir().join(&folder);
            std::fs::create_dir_all(&d).map_err(text_of)?;
            let fallback = format!("{folder}.sqlite3");
            let (mut copied, mut skipped) = (0, vec![]);
            for (name, local) in &s.files {
                match local.as_ref().map(|p| copy_sqlite(p, &d.join(safe_name(name, &fallback)))) {
                    Some(Ok(())) => copied += 1,
                    Some(Err(e)) => {
                        note(&format!("デモへ元データを写せません（空のまま始めます）: {} {name}: {e}", s.label));
                        skipped.push(name.clone());
                    }
                    None => skipped.push(name.clone()),
                }
            }
            // 写せなくても読み先はデモの置き場の中へ向ける（共有へ戻さない）
            let first = s.files.first().map_or_else(|| fallback.clone(), |(n, _)| safe_name(n, &fallback));
            let to = if s.folder { d } else { d.join(first) };
            set_config(&c, &format!("{}_path", s.key.to_lowercase()), &show(&to))?;
            all_skipped.extend(skipped.iter().map(|n| format!("{}: {n}", s.label)));
            report.push(json!({"key": s.key, "label": s.label, "copied": copied, "skipped": skipped}));
        }
        let plan = match schedule.map(|p| copy_sqlite(p, &self.share_file())) {
            None => "none",
            Some(Ok(())) => "ok",
            Some(Err(e)) => {
                note(&format!("デモへ共有の予定を写せません（空の予定から始めます）: {e}"));
                "failed"
            }
        };
        set_config(&c, "schedule_share_path", &show(&self.share_file()))?;
        for k in CLEARED {
            set_config(&c, k, "")?;
        }
        set_config(&c, "rne_extract_enabled", "off")?; // 実データの抽出を、この複製の上で走らせない
        let report = json!({"sources": report, "schedule": plan, "skipped": all_skipped});
        self.set_mark(json!({"kind": REAL, "plan": true, "equipment": true, "report": report}))?;
        Ok(report)
    }
}

// ---------------------------------------------------------------- 書く道具
fn show(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn note(text: &str) {
    mirror_service::app_log(crate::mirror_state::Level::Warning, text);
}

fn make_dir(file: &Path) -> Res<()> {
    file.parent().map_or(Ok(()), |d| std::fs::create_dir_all(d).map_err(text_of))
}

fn open_new(file: &Path) -> Res<Connection> {
    make_dir(file)?;
    let c = Connection::open(file).map_err(text_of)?;
    sqlfn::register(&c).map_err(text_of)?;
    Ok(c)
}

/// デモのマスタのパス設定マスタの1項目（空なら行ごと消す＝既定へ戻す）。書く字は[`crate::report_block::set_path_config`]の1か所。
fn set_config(c: &Connection, key: &str, value: &str) -> Res<()> {
    crate::report_block::set_path_config(c, key, value, WHO).map_err(text_of)
}

/// データソース2件（仕掛・品質）と、その役割（役割の無い仕掛は「閲覧のみ」になる）。
fn seed_sources(c: &Connection) -> Res<()> {
    c.execute_batch(
        "CREATE TABLE [データソースマスタ] ([ソースID] INTEGER PRIMARY KEY AUTOINCREMENT, [キー] TEXT, [表示名] TEXT, [RNEファイル] TEXT, \
         [抽出テーブル] TEXT, [出力ファイル] TEXT, [共有パス] TEXT, [既定テーブル] TEXT, [表示順] INTEGER, [有効] INTEGER, [役割] TEXT, \
         [読み方] TEXT, [一覧表示] INTEGER, [登録者ID] TEXT, [更新者ID] TEXT, [登録日時] DATETIME, [更新日時] DATETIME, [突合キー] TEXT, \
         [ロット識別JSON] TEXT, [ファイル名の型] TEXT)",
    )
    .map_err(text_of)?;
    for s in datasource::default_sources() {
        c.execute(
            "INSERT INTO [データソースマスタ] ([キー],[表示名],[RNEファイル],[抽出テーブル],[出力ファイル],[共有パス],[既定テーブル],[表示順],\
             [有効],[役割],[登録者ID],[更新者ID],[登録日時],[更新日時]) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,-1,?9,?10,?10,Now(),Now())",
            params![s.key, s.label, s.rne, s.table, s.output, s.share, s.preferred, s.order, s.purpose, WHO],
        )
        .map_err(text_of)?;
    }
    set_config(c, "__data_sources_seeded__", "done") // 起動のときに既定をもう一度入れさせない（種の目印）
}

fn make_table(file: &Path, ddl: &str, table: &str, cols: &[&str], rows: &[Map<String, Value>]) -> Res<()> {
    let mut c = open_new(file)?;
    let mut run = || -> rusqlite::Result<()> {
        let tx = c.transaction()?;
        tx.execute_batch(ddl)?;
        let names: Vec<String> = cols.iter().map(|k| format!("[{k}]")).collect();
        for r in rows {
            let sql = format!("INSERT INTO [{table}] ({}) VALUES ({})", names.join(","), vec!["?"; cols.len()].join(","));
            tx.execute(&sql, params_from_iter(cols.iter().map(|k| r[*k].as_str().unwrap_or("").to_string())))?;
        }
        tx.commit()
    };
    run().map_err(text_of)
}

/// SQLite を整合した状態で写す（読み取り専用で開く・書き込み中の半端な写しを作らない）。置き換えは一度に。
fn copy_sqlite(from: &Path, to: &Path) -> Res<()> {
    make_dir(to)?;
    let mut tmp = to.as_os_str().to_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    atomic_io::unlink(&tmp, 0.5, true);
    crate::master_cycle::copy_db(from, &tmp).map_err(|e| format!("{e:?}"))?;
    atomic_io::replace(&tmp, to, 1.0).map(|_| ()).map_err(text_of)
}

/// ファイル名・フォルダ名に使える字だけにする（何も残らなければ `fallback`）。
fn safe_name(name: &str, fallback: &str) -> String {
    let t: String = name.chars().filter(|c| !"\\/:*?\"<>|".contains(*c)).collect();
    let t = pyish::py_strip(&t).trim_matches('.');
    if t.is_empty() {
        fallback.to_string()
    } else {
        t.to_string()
    }
}

// ---------------------------------------------------------------- 仮のロット
const QUALITY_DDL: &str = "CREATE TABLE 品質データ(ロット番号 text,鋳造番号 text,製造材質 text,検査結果 text,公差判定 text,測定者 text)";
const ACTUAL_DDL: &str = "CREATE TABLE [実績] ([ロット番号] TEXT,[鋳造番号] TEXT,[前工程実績_作業終了_日付] TEXT,[前工程実績_設備名] TEXT,\
                          [前工程実績_数量] INTEGER,[材料ロット] TEXT,[前工程実績_作業終了_日時] TEXT)";

fn now_ddl() -> String {
    let head: Vec<String> = NOW_COLS.iter().map(|k| format!("[{k}] text")).collect();
    let child: String = (1..=10).map(|i| format!(",[親子管理_子カード{i}] REAL")).collect();
    let cut: String = (1..=10).map(|i| format!(",[コンマ5本分割_切断巾{i}] REAL")).collect();
    format!("CREATE TABLE 仕掛({},[ｺﾝﾏ5本ｶｰﾄﾞ区分] INTEGER{child}{cut})", head.join(","))
}

/// 仮のロット（設備ごとに24本）。**毎回同じ中身**——通し番号をかき混ぜて選ぶだけで、乱数は使わない。
pub fn lots() -> Vec<Map<String, Value>> {
    const MATERIALS: [(&str, &str); 5] = [("A5052", "H34"), ("A3003", "H14"), ("A1100", "H24"), ("A6061", "T6"), ("SUS304", "2B")];
    const PURPOSES: [&str; 5] = ["一般用材", "電装用材", "建材用", "食器用", "自動車部品用"];
    const CUSTOMERS: [&str; 4] = ["取引先A", "取引先B", "取引先C", "取引先D"];
    const DELIVERIES: [&str; 3] = ["納入先A", "納入先B", "納入先C"];
    // 1本ごと・項目ごとに違う目を出す（隣り合うロットが同じ並びにならないように）
    let pick = |n: usize, salt: usize, of: usize| (n.wrapping_mul(2_654_435_761) ^ salt.wrapping_mul(40_503)) / 7 % of;
    let row = |n: usize, eq: &str| {
        let (material, temper) = MATERIALS[pick(n, 1, 5)];
        let course = format!("C{}", 1 + pick(n, 2, 3));
        let v = json!({
            "ロット番号": format!("D{n:04}"), "鋳造番号": format!("DC{:03}", 1 + n % 40), "製造材質": material, "製造調質": temper,
            "用途名": PURPOSES[pick(n, 3, 5)], "BOX設計_設備名": eq, "検査番号": format!("DK{n:04}"), "オーダー番号": format!("DJ{}", 1 + n / 4),
            "取引先": CUSTOMERS[pick(n, 4, 4)], "納入先": DELIVERIES[pick(n, 5, 3)], "設計_設備ｺｰｽ": course, "実績_設備ｺｰｽ": course,
            "残仕掛設備ｺｰｽ": format!("{eq} {course}")});
        v.as_object().cloned().unwrap_or_default()
    };
    EQUIPMENTS.iter().enumerate().flat_map(|(i, eq)| (1..=LOTS_PER_EQUIPMENT).map(move |k| row(i * LOTS_PER_EQUIPMENT + k, eq))).collect()
}

fn quality(rows: &[Map<String, Value>]) -> Vec<Map<String, Value>> {
    let one = |(i, r): (usize, &Map<String, Value>)| {
        let v = json!({"ロット番号": r["ロット番号"], "鋳造番号": r["鋳造番号"], "製造材質": r["製造材質"], "検査結果": "合格", "公差判定": "OK",
                       "測定者": format!("検査員{}", 1 + i % 3)});
        v.as_object().cloned().unwrap_or_default()
    };
    rows.iter().enumerate().map(one).collect()
}

// ---------------------------------------------------------------- 写す材料を集める
/// いまの運用から、写す材料を集めて写す。**デモ中は実データではない**（置き場がデモの複製）ので断る。
fn import_real() -> Res<Value> {
    if paths::demo_active() {
        return Err("いまデモモードです。実データを取り込むには、いったんデモを終わって実データへ戻ってから入り直してください。".into());
    }
    let d = datasource::dbs().ok_or("アプリの置き場がまだ決まっていません。少し待ってもう一度お試しください。")?;
    let one = |(key, e): &(String, Value)| {
        let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
        let (remote, pattern) = (PathBuf::from(s("path")), s("pattern"));
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let files = if pattern.is_empty() {
            vec![(name(&remote), mirror_service::local_copy(key, &remote))]
        } else {
            let mut found = tables::scan_pattern_folder(&remote, &pattern);
            found.sort();
            let copy =
                |eq: &str, p: &Path| mirror_service::local_copy(&format!("{key}@{}", textnorm::normalize_equipment_name(&json!(eq))), p);
            found.iter().map(|(_, eq, p)| (name(p), copy(eq, p))).collect()
        };
        Real { key: key.clone(), label: s("label"), folder: !pattern.is_empty(), files }
    };
    let sources: Vec<Real> = d.entries.iter().filter(|(k, _)| k != "MASTER").map(one).collect();
    let plan = plan_prep::place().filter(|_| matches!(plan_prep::prepare_live(&plan_prep::live_config()), plan_prep::Prep::Ready { .. }));
    Place::here().import(&d.master_path, &sources, plan.as_ref().map(|p| p.cache.as_path()))
}

// ---------------------------------------------------------------- 口
fn state() -> Map<String, Value> {
    let role = live_flags()["role"].as_str().filter(|r| !r.is_empty()).unwrap_or(DEFAULT).to_string();
    let p = Place::here();
    let v = json!({"active": paths::demo_active(), "pending": paths::demo_pending(), "canUse": role_can(&json!(role), "demo:use", &Value::Null),
                   "role": role, "root": show(&p.root), "kind": p.kind()});
    v.as_object().cloned().unwrap_or_default()
}

fn no(status: u16, error: &str) -> Reply {
    Reply::json(status, &json!({"error": error}))
}

/// `GET /api/demo`
pub fn state_get(_ask: &Ask) -> Reply {
    Reply::json(200, &Value::Object(state()))
}

/// `POST /api/demo`（`{on, reset, source}`）。**入れるのは開発者・メンテナンス者だけ**・抜けるのは誰でも。
///
/// 先に中身を作ってから印を立てる——作れなかったら入らない（空のデモへ入って「設定されていません」にならないように）。
/// 効くのは開き直したとき（置き場は起動のときに1回だけ決まる）。
pub fn set_post(ask: &Ask) -> Reply {
    if let Some(r) = denied("core", "core.demo_set") {
        return r;
    }
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    if let Err(e) = known_only(&x, &["on", "reset", "source"]) {
        return no(400, &e);
    }
    let yes = |k: &str| x.get(k).is_some_and(pyish::truthy);
    let on = yes("on");
    let now = state();
    if on && now["canUse"] != json!(true) {
        let role = now["role"].as_str().unwrap_or("");
        return no(403, &format!("デモモードに入れるのは開発者・メンテナンス者だけです（この端末は「{role}」）。"));
    }
    let (mut seeded, mut imported) = (false, Value::Null);
    if on && x.get("source").and_then(Value::as_str) == Some(REAL) {
        match import_real() {
            Ok(r) => (seeded, imported) = (true, r),
            Err(e) => return no(409, &e),
        }
    } else if on {
        match Place::here().build(yes("reset")) {
            Ok(b) => seeded = b,
            Err(e) => return no(500, &format!("仮データを作れませんでした: {e}")),
        }
    }
    if let Err(e) = paths::set_demo(on) {
        return no(500, &format!("デモモードの印を書けませんでした: {e}"));
    }
    let (login, pc) = me();
    let what = if on { "入る" } else { "抜ける" };
    mirror_service::app_log(
        crate::mirror_state::Level::Info,
        &format!("デモモード: {what}印を書きました（{login}／{pc}・効くのは開き直したあと）"),
    );
    let mut out = state();
    out.extend([("restartNeeded".into(), json!(true)), ("seeded".into(), json!(seeded)), ("imported".into(), imported)]);
    Reply::json(200, &Value::Object(out))
}
