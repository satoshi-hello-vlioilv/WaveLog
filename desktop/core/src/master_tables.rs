//! テーブル生データ——専用画面を持たないマスタを、階層の中で見て直す口（§9.249 ②・§9.778）。
//!
//! どの表があり、どこから編集するか（専用タブ・別の画面・移行済み・ここ）は**この下の定数の1か所**が答える。
//! 画面は表の名前を書かない（§9.163）。`COVERED_BY`の行き先が実在することは`tests/test_rawmaster.rs`が見る。
//! **触るのは master だけ**（仕掛・品質の写しや共有の予定へ書く口は持たない——別のアプリの表を壊し得る）。
//! 消せる表は`RETIRED`に載った物だけ。

use crate::master_http::{self, Out};
use crate::statics::percent_decode;
use crate::table_def::Fail;
use crate::{Ask, Reply};
use rusqlite::{params_from_iter, Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// 専用タブが面倒を見ている表 → そのタブのキー（master-defs.js の`MASTER_DEFS`）。行き先は実在するタブだけ。
pub const COVERED_BY: &[(&str, &str)] = &[
    ("設備マスタ", "equipment"),
    ("アクセス権限マスタ", "accessPermission"),
    ("データソースマスタ", "dataSource"),
    ("パス設定マスタ", "pathConfig"),
    ("クエリ結合マスタ", "queryJoin"),
    ("操業データ項目マスタ", "opItem"),
    ("操業データ選択肢マスタ", "opChoice"),
    ("選択肢リンクマスタ", "choiceLink"),
    ("ロールマスタ", "roll"),
    ("帳票ブロックマスタ", "reportBlock"),
    ("設備停止マスタ", "stopReason"),
    ("設備停止分類マスタ", "stopReason"),
    ("設備停止サブカテゴリマスタ", "stopReason"),
    ("設備停止時間マスタ", "stopMinutes"),
    ("負荷率上書きマスタ", "loadFactor"),
    ("勤務体系マスタ", "shiftMaster"),
    ("勤務区分マスタ", "shiftMaster"),
    ("勤務体系設備マスタ", "shiftMaster"),
    ("ゴムリングマスタ", "bladesetRing"),
    ("スペーサーマスタ", "bladesetSpacer"),
    ("フィンガーマスタ", "bladesetFinger"),
    ("刃マスタ", "bladesetBlade"),
    ("刃セットマスタ", "bladesetBlade"),
    ("刃選択マスタ", "bladesetPick"),
    ("刃組基準値マスタ", "bladesetStandard"),
    ("保持方式マスタ", "bladesetHold"),
    ("設備停止挿入条件マスタ", "stopReason"),
    ("設備グループマスタ", "equipGroup"),
];

/// 専用タブは無いが、別の画面から書いている表（どこで書いているかを名指しする）。
pub const EDITED_FROM: &[(&str, &str)] = &[
    ("稼働カレンダーマスタ", "実績カレンダー画面の稼働日設定"),
    ("列レイアウトマスタ", "一覧の見出し右クリック →「列の設定」／帳票は「帳票レイアウト」タブ"),
    ("列プリセットマスタ", "列の設定パネルの「プリセット」"),
    ("ソートプリセットマスタ", "一覧の見出しの並べ替え"),
    ("一覧表示設定マスタ", "一覧の表示設定"),
    ("表示ルールマスタ", "列の設定パネルの「読み替え」"),
    ("スケジュール列表示マスタ", "作業スケジュール表の「表示列」"),
    ("スケジュール内容表示マスタ", "作業スケジュール表の内容欄の「表示項目」"),
    ("行表示マスタ", "作業スケジュール表の「行の色」"),
    ("フィルタプリセットマスタ", "一覧の「登録フィルタ」"),
    ("フィルタ個人設定マスタ", "登録フィルタの「いつも適用」"),
    ("選択履歴マスタ", "（自動で増えます。操業データの選択肢を選ぶたびに1つ数えます）"),
    ("条設計マスタ", "刃組ガイダンスの「条の設計」"),
    ("刃組履歴マスタ", "刃組ガイダンスの「確定保存」"),
    ("ブラウザ端末マスタ", "サーバー役の PC で行うブラウザの許可"),
];

/// 移行が済んで、アプリがもう読まない表。**直せると書かない**。消せるのはここに載った表だけ。
pub const RETIRED: &[(&str, &str)] = &[
    ("オペレータマスタ", "「選択肢の値」の「オペレータ」へ移りました"),
    ("オペレータ設備マスタ", "「選択肢の値」の「対象設備」へ移りました"),
    ("機器マスタ", "「選択肢の値」の「板厚測定器」「板幅測定器」へ移りました"),
    ("スプール種別マスタ", "「選択肢の値」の「スプール」へ移りました"),
    ("内径種別マスタ", "「選択肢の値」の「内径」へ移りました"),
    ("バリ揃えマスタ", "「選択肢の値」の「バリ揃え」へ移りました"),
    ("コイル止めマスタ", "「選択肢の値」の「コイル止め」へ移りました"),
    ("勤務形態マスタ", "「勤務形態」タブ（勤務体系＋勤務区分）へ移りました"),
];

/// 何のための表かの一言（分からないものに嘘の説明を付けない）。
const NOTES: &[(&str, &str)] = &[
    ("列レイアウトマスタ", "一覧ごとの列の並び・幅・表示名・書式・読み替え・計算式"),
    ("列プリセットマスタ", "列の組み合わせに名前を付けて呼び出すためのもの"),
    ("ソートプリセットマスタ", "並べ替えの決まりを名前で覚えておくためのもの"),
    ("一覧表示設定マスタ", "一覧ごとの表示件数・行間などの覚え"),
    ("表示ルールマスタ", "値の読み替え（コード→日本語など）の規則"),
    ("スケジュール列表示マスタ", "作業スケジュール表の仕掛一覧に出す列"),
    ("スケジュール内容表示マスタ", "タイムラインの内容欄に出す項目"),
    ("行表示マスタ", "区分・停止分類ごとの行の色とアイコン"),
    ("フィルタプリセットマスタ", "登録した絞り込み条件（みんなのもの／個人のもの）"),
    ("フィルタ個人設定マスタ", "利用者ごとの「いつも適用」の印"),
    ("選択履歴マスタ", "選択肢が選ばれた回数（「よく使う順」の材料）"),
    ("稼働カレンダーマスタ", "設備ごとの稼働日・非稼働日"),
    ("設備停止サブカテゴリマスタ", "設備停止をもう1段細かく分ける内訳（例: 刃組待ち → 刃出し）"),
    ("設備停止時間マスタ", "設備停止を予定へ入れるときに選ばせる分の一覧（全設備共通）"),
    ("台車マスタ", "刃組ガイダンスで選ぶ台車（設備ごと）。ここで足す・直すと、刃組ガイダンスの台車の札が変わります"),
    ("条設計マスタ", "条の設計を測定より前に決めておく控え（1設備＋1親ロットで1行）"),
    ("刃組履歴マスタ", "刃組を終えた記録（台車ごとの差分を出すための控え）"),
];

/// 左の一覧に出す短い呼び名（1行に収まる長さ・10字まで）。
pub const SHORT_LABELS: &[(&str, &str)] = &[
    ("スケジュール列表示マスタ", "スケジュール列"),
    ("スケジュール内容表示マスタ", "スケジュール内容"),
    ("フィルタプリセットマスタ", "フィルタ登録"),
    ("フィルタ個人設定マスタ", "フィルタ個人"),
    ("オペレータ設備マスタ", "オペ設備(旧)"),
    ("オペレータマスタ", "オペレータ(旧)"),
    ("スプール種別マスタ", "スプール(旧)"),
    ("内径種別マスタ", "内径(旧)"),
    ("バリ揃えマスタ", "バリ揃え(旧)"),
    ("コイル止めマスタ", "コイル止め(旧)"),
    ("機器マスタ", "機器(旧)"),
    ("勤務形態マスタ", "勤務形態(旧)"),
    ("設備停止サブカテゴリマスタ", "設備停止の内訳"),
    ("設備停止時間マスタ", "設備停止の時間"),
];

/// 長くなる列（編集の欄を複数行にする）。
const LONG_COLUMNS: &[&str] =
    &["内容", "設定値", "式", "計算式", "条件", "備考", "レイアウト", "値", "設備別レイアウト", "文字", "ルール", "JSON"];

/// サーバーが埋める監査列（画面に触らせない）。
const AUDIT_NAMES: &[&str] = &["登録者ID", "更新者ID", "登録日時", "更新日時"];

fn look<'a>(table: &[(&str, &'a str)], name: &str) -> Option<&'a str> {
    table.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

fn short(name: &str) -> String {
    look(SHORT_LABELS, name).map(str::to_string).unwrap_or_else(|| name.strip_suffix("マスタ").unwrap_or(name).to_string())
}

/// 内部データの列の見せ方（§9.599・一覧の見え方だけ。編集の欄は変えない）。
fn column_views(name: &str) -> Value {
    if name != "稼働カレンダーマスタ" {
        return json!({});
    }
    json!({
        "when": {"label": "いつ", "kind": "区分", "weekKind": "曜日", "week": "曜日", "date": "日付",
                 "weekWord": "毎週", "dateWord": "日付", "weekdays": "日月火水木金土"},
        "words": {"稼働": {"1": ["稼働", "on"], "0": ["休み", "none"]}},
    })
}

/// その表を画面がどう扱うか。**知らない表も落とさない**（足した本人にしか場所が分からなくなる）。
fn known(name: &str) -> Map<String, Value> {
    let (kind, tab, place) = if let Some(tab) = look(COVERED_BY, name) {
        ("covered", tab, "")
    } else if let Some(w) = look(RETIRED, name) {
        ("retired", "", w)
    } else if let Some(w) = look(EDITED_FROM, name) {
        ("elsewhere", "", w)
    } else {
        ("here", "", "")
    };
    let mut m = Map::new();
    m.insert("note".into(), json!(look(NOTES, name).unwrap_or("")));
    m.insert("views".into(), column_views(name));
    m.insert("kind".into(), json!(kind));
    m.insert("tab".into(), json!(tab));
    m.insert("where".into(), json!(place));
    m
}

/// SQL の中の名前（表・列）。実在する名前しか渡さないが、引用の字が入っていても壊れない形にする。
fn q(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// マスタの表の名前（大小を畳んだ順）。
fn table_names(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?;
    let mut names = st.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    names.retain(|n| !n.is_empty() && !n.starts_with("sqlite_"));
    names.sort_by_key(|n| caseless::default_case_fold_str(n));
    Ok(names)
}

struct Column {
    name: String,
    decl: String,
    notnull: bool,
    default: Option<String>,
    pk: bool,
}

impl Column {
    /// `INTEGER PRIMARY KEY`は rowid の別名（サーバーが決める）。利用者が決める鍵（`TEXT PRIMARY KEY`）は外さない。
    fn rowid_pk(&self) -> bool {
        self.pk && self.decl.trim().eq_ignore_ascii_case("INTEGER")
    }
    /// 宣言が数の型か（SQLite の型の決まり: `INT` を含むか、`REAL`・`FLOA`・`DOUB`・`NUM`・`DEC`）。
    fn numeric(&self) -> bool {
        let t = self.decl.to_uppercase();
        ["INT", "REAL", "FLOA", "DOUB", "NUM", "DEC"].iter().any(|k| t.contains(k))
    }
    fn audit(&self) -> bool {
        AUDIT_NAMES.contains(&self.name.as_str())
    }
    fn auto(&self) -> bool {
        self.rowid_pk() || self.audit()
    }
    fn json(&self) -> Value {
        json!({"name": self.name, "decl": self.decl, "notnull": self.notnull, "default": self.default,
               "pk": self.pk, "rowidPk": self.rowid_pk(), "audit": self.audit(), "auto": self.auto()})
    }
}

fn schema(c: &Connection, table: &str) -> rusqlite::Result<Vec<Column>> {
    let mut st = c.prepare(&format!("PRAGMA table_info({})", q(table)))?;
    let cols = st
        .query_map([], |r| {
            Ok(Column {
                name: r.get(1)?,
                decl: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                notnull: r.get::<_, i64>(3)? != 0,
                default: r.get::<_, Option<String>>(4)?,
                pk: r.get::<_, i64>(5)? != 0,
            })
        })?
        .collect();
    cols
}

fn count(c: &Connection, table: &str) -> rusqlite::Result<i64> {
    c.query_row(&format!("SELECT COUNT(*) FROM {}", q(table)), [], |r| r.get(0))
}

fn master_path() -> Option<PathBuf> {
    crate::datasource::dbs().map(|d| d.master_path.clone())
}

fn open_read(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    Ok(c)
}

const NO_DB: &str = "マスタDBがまだありません（最初の保存時に作られます）";

/// 扱ってよい表か（**名前を組み立てさせない**——マスタに実在する表だけ）。
fn resolve(c: &Connection, table: &str) -> Result<String, String> {
    let name = table.trim();
    if name.is_empty() || name.starts_with("sqlite_") {
        return Err("その表は扱えません".into());
    }
    match table_names(c) {
        Ok(names) if names.iter().any(|n| n == name) => Ok(name.to_string()),
        Ok(_) => Err(format!("「{name}」という表はマスタDBにありません")),
        Err(e) => Err(format!("表の一覧を読めません: {e}")),
    }
}

fn bad(msg: impl Into<String>) -> Out {
    Out { status: 400, body: json!({"error": msg.into()}) }
}

/// `GET /api/master-table/catalog`。**読めなくても200で返す**（理由は本文に書く）。
pub fn catalog_get(_ask: &Ask) -> Reply {
    let Some(path) = master_path() else {
        return Reply::json(200, &json!({"tables": [], "path": "", "error": NO_DB}));
    };
    let shown = path.display().to_string();
    if !path.exists() {
        return Reply::json(200, &json!({"tables": [], "path": shown, "error": NO_DB}));
    }
    let list = || -> rusqlite::Result<Vec<Value>> {
        let c = open_read(&path)?;
        let mut out = Vec::new();
        for t in table_names(&c)? {
            let cols = schema(&c, &t)?;
            let mut info = known(&t);
            info.insert("table".into(), json!(t));
            // 件数を数えられない表は、件数を出さない（一覧そのものは出す）
            info.insert("rows".into(), count(&c, &t).map_or(Value::Null, |n| json!(n)));
            info.insert("columns".into(), json!(cols.iter().map(|x| x.name.clone()).collect::<Vec<_>>()));
            info.insert("schema".into(), Value::Array(cols.iter().map(Column::json).collect()));
            info.insert("label".into(), json!(short(&t)));
            info.insert("long".into(), json!(LONG_COLUMNS));
            out.push(Value::Object(info));
        }
        Ok(out)
    };
    match list() {
        Ok(tables) => Reply::json(200, &json!({"tables": tables, "path": shown})),
        Err(e) => {
            crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &format!("/api/master-table/catalog で失敗しました: {e}"));
            Reply::json(200, &json!({"tables": [], "path": shown, "error": e.to_string()}))
        }
    }
}

/// 道の`/api/master-table/<表>[/…]`の表の名前（percent エンコードを解く）。
fn table_of(path: &str) -> String {
    percent_decode(path.strip_prefix("/api/master-table/").unwrap_or("").split('/').next().unwrap_or(""))
}

/// `GET /api/master-table/<表>`。**鍵は rowid**（自然キーの無い表でも1行を名指しできる）。
pub fn rows_get(ask: &Ask) -> Reply {
    let Some(path) = master_path().filter(|p| p.exists()) else {
        return Reply::json(400, &json!({"error": NO_DB}));
    };
    let table = table_of(ask.path);
    let limit = crate::query::get(ask.query, "limit").and_then(|v| v.trim().parse::<i64>().ok()).filter(|n| *n != 0);
    let limit = limit.unwrap_or(500).clamp(1, 2000);
    let read = || -> rusqlite::Result<Reply> {
        let c = open_read(&path)?;
        let name = match resolve(&c, &table) {
            Ok(n) => n,
            Err(e) => return Ok(Reply::json(400, &json!({"error": e}))),
        };
        let cols = schema(&c, &name)?;
        let picked: String = cols.iter().map(|x| format!(",{}", q(&x.name))).collect();
        let mut st = c.prepare(&format!("SELECT rowid{picked} FROM {} LIMIT ?", q(&name)))?;
        let mut rows = st.query([limit])?;
        let mut items = Vec::new();
        while let Some(r) = rows.next()? {
            let mut d = Map::new();
            d.insert("id".into(), crate::sqlfn::json_of(r.get_ref(0)?));
            for (i, col) in cols.iter().enumerate() {
                let v = crate::sqlfn::json_of(r.get_ref(i + 1)?);
                d.insert(col.name.clone(), if v.is_null() { json!("") } else { v });
            }
            items.push(Value::Object(d));
        }
        let total = count(&c, &name)?;
        let mut info = known(&name);
        info.insert("table".into(), json!(name));
        info.insert("truncated".into(), json!(total > items.len() as i64));
        info.insert("items".into(), Value::Array(items));
        info.insert("schema".into(), Value::Array(cols.iter().map(Column::json).collect()));
        info.insert("total".into(), json!(total));
        info.insert("limit".into(), json!(limit));
        info.insert("label".into(), json!(short(&name)));
        info.insert("long".into(), json!(LONG_COLUMNS));
        Ok(Reply::json(200, &Value::Object(info)))
    };
    read().unwrap_or_else(|e| Reply::json(500, &json!({"error": e.to_string()})))
}

/// 監査列（登録者ID・更新者ID）が無ければ足す。
fn ensure_audit(c: &Connection, table: &str) -> Result<(), Fail> {
    crate::table_def::add_columns(c, table, ["登録者ID", "更新者ID"].map(|n| (n, "TEXT")))?;
    Ok(())
}

/// 送られた値のうち、**実在する列で・サーバーが埋める列でない**ものだけ（知らない鍵は捨てる）。空は NULL。
fn writable(x: &Map<String, Value>, cols: &[Column]) -> Vec<(String, Value)> {
    cols.iter()
        .filter(|col| !col.auto())
        .filter_map(|col| x.get(&col.name).map(|v| (col.name.clone(), if v.as_str() == Some("") { Value::Null } else { v.clone() })))
        .collect()
}

/// 1行の値に表や配列は入れられない（SQLite に置き場が無い）。
fn refuse_nested(vals: &[(String, Value)]) -> Option<Out> {
    vals.iter()
        .find(|(_, v)| v.is_array() || v.is_object())
        .map(|(k, _)| bad(format!("保存できませんでした: 「{k}」に入れられない形の値です")))
}

/// 数の列（`INTEGER`・`REAL` など）へ、数として読めない字は入れない（§9.899）。SQLite は断らずに字のまま入れ、読む側がつまずく。
fn refuse_text_in_numbers(vals: &[(String, Value)], cols: &[Column]) -> Option<Out> {
    let numeric = |k: &str| cols.iter().any(|col| col.name == k && col.numeric());
    let unread = |v: &Value| v.as_str().is_some_and(|s| !s.trim().parse::<f64>().is_ok_and(f64::is_finite));
    vals.iter()
        .find(|(k, v)| numeric(k) && unread(v))
        .map(|(k, v)| bad(format!("「{k}」は数の列です。「{}」は数として読めないので、保存していません", v.as_str().unwrap_or(""))))
}

/// 本文（鍵はその表の列そのもの・実行時に決まる）。辞書でなければ空として読む。
fn loose_body(ask: &Ask) -> Map<String, Value> {
    master_http::body_of(ask).unwrap_or_default()
}

fn row_id(x: &Map<String, Value>) -> Result<i64, Out> {
    x.get("id").and_then(|v| master_http::int_of(v).ok()).ok_or_else(|| bad("どの行かが分かりません（idが必要です）"))
}

/// 共通の型: ガードと書込サイクルを通し、表を確かめてから`f`を走らせる。
fn write(ask: &Ask, endpoint: &str, uid: &str, f: impl FnOnce(&Connection, &str) -> Result<Out, Fail>) -> Reply {
    let table = table_of(ask.path);
    let done = master_http::write_in("master_tables", &format!("master_tables.{endpoint}"), uid, |c| match resolve(c, &table) {
        Ok(name) => f(c, &name),
        Err(e) => Ok(bad(e)),
    });
    master_http::reply_with(done, "保存できませんでした")
}

/// `POST /api/master-table/<表>`（1行足す）。
pub fn insert_post(ask: &Ask) -> Reply {
    let x = loose_body(ask);
    let uid = master_http::user_id(&x);
    write(ask, "master_table_insert", &uid, |c, name| {
        ensure_audit(c, name)?;
        let cols = schema(c, name)?;
        let mut vals = writable(&x, &cols);
        let has = |n: &str| cols.iter().any(|col| col.name == n);
        for audit in ["更新者ID", "登録者ID"] {
            if has(audit) {
                vals.push((audit.to_string(), json!(uid)));
            }
        }
        if vals.is_empty() {
            return Ok(bad("書き込める列がありません"));
        }
        if let Some(out) = refuse_nested(&vals).or_else(|| refuse_text_in_numbers(&vals, &cols)) {
            return Ok(out);
        }
        let stamps: Vec<&str> = ["登録日時", "更新日時"].into_iter().filter(|n| has(n)).collect();
        let names: Vec<String> = vals.iter().map(|(k, _)| q(k)).chain(stamps.iter().map(|k| q(k))).collect();
        let places: Vec<&str> = vals.iter().map(|_| "?").chain(stamps.iter().map(|_| "Now()")).collect();
        let sql = format!("INSERT INTO {} ({}) VALUES ({})", q(name), names.join(","), places.join(","));
        match c.execute(&sql, params_from_iter(vals.iter().map(|(_, v)| crate::sqlfn::sql_of(v)))) {
            Ok(_) => Ok(Out {
                status: 200,
                body: json!({"ok": true, "id": c.last_insert_rowid(), "message": format!("{name} に1行足しました")}),
            }),
            Err(e) => Ok(bad(format!("保存できませんでした: {e}"))),
        }
    })
}

/// `POST /api/master-table/<表>/update`（送った列だけ書き換える）。
pub fn update_post(ask: &Ask) -> Reply {
    let x = loose_body(ask);
    let uid = master_http::user_id(&x);
    write(ask, "master_table_update", &uid, |c, name| {
        let rid = match row_id(&x) {
            Ok(v) => v,
            Err(out) => return Ok(out),
        };
        ensure_audit(c, name)?;
        let cols = schema(c, name)?;
        let mut vals = writable(&x, &cols);
        let has = |n: &str| cols.iter().any(|col| col.name == n);
        if has("更新者ID") {
            vals.push(("更新者ID".to_string(), json!(uid)));
        }
        if vals.is_empty() && !has("更新日時") {
            return Ok(bad("書き換える列がありません"));
        }
        if let Some(out) = refuse_nested(&vals).or_else(|| refuse_text_in_numbers(&vals, &cols)) {
            return Ok(out);
        }
        let mut sets: Vec<String> = vals.iter().map(|(k, _)| format!("{}=?", q(k))).collect();
        if has("更新日時") {
            sets.push("\"更新日時\"=Now()".into());
        }
        let sql = format!("UPDATE {} SET {} WHERE rowid=?", q(name), sets.join(","));
        let args = vals.iter().map(|(_, v)| crate::sqlfn::sql_of(v)).chain([rusqlite::types::Value::Integer(rid)]);
        match c.execute(&sql, params_from_iter(args)) {
            Ok(0) => Ok(Out {
                status: 404, body: json!({"error": "その行は見つかりませんでした（ほかの端末が消したのかもしれません）"})
            }),
            Ok(_) => {
                Ok(Out { status: 200, body: json!({"ok": true, "id": rid, "message": format!("{name} の1行を書き換えました")}) })
            }
            Err(e) => Ok(bad(format!("保存できませんでした: {e}"))),
        }
    })
}

/// `POST /api/master-table/<表>/drop`。**消せるのは移行済みの表だけ**（§9.250 ③・判定は`RETIRED`の1箇所）。
pub fn drop_post(ask: &Ask) -> Reply {
    let uid = master_http::user_id(&loose_body(ask));
    write(ask, "master_table_drop", &uid, |c, name| {
        if look(RETIRED, name).is_none() {
            return Ok(bad(format!("「{name}」はアプリが読んでいる表なので、ここからは消せません。（消せるのは移行済みの表だけです）")));
        }
        let rows = count(c, name).ok();
        c.execute(&format!("DROP TABLE IF EXISTS {}", q(name)), [])?;
        let shown = rows.map_or(String::new(), |n| format!("（{n}件）"));
        crate::mirror_service::app_log(crate::mirror_state::Level::Info, &format!("移行済みの表を削除しました: {name} {shown}"));
        Ok(Out {
            status: 200, body: json!({"ok": true, "table": name, "rows": rows, "message": format!("{name} を削除しました{shown}")})
        })
    })
}

/// `POST /api/master-table/<表>/delete`（1行消す）。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = loose_body(ask);
    let uid = master_http::user_id(&x);
    write(ask, "master_table_delete", &uid, |c, name| {
        let rid = match row_id(&x) {
            Ok(v) => v,
            Err(out) => return Ok(out),
        };
        match c.execute(&format!("DELETE FROM {} WHERE rowid=?", q(name)), [rid])? {
            0 => Ok(Out { status: 404, body: json!({"error": "その行は見つかりませんでした"}) }),
            _ => Ok(Out { status: 200, body: json!({"ok": true, "message": format!("{name} の1行を消しました")}) }),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE [テスト] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT, [名前] TEXT NOT NULL, [更新者ID] TEXT, [更新日時] DATETIME);
             CREATE TABLE [鍵] ([設定キー] TEXT PRIMARY KEY, [設定値] TEXT DEFAULT 'x');",
        )
        .unwrap();
        c
    }

    #[test]
    fn only_server_filled_columns_are_auto() {
        let c = mem();
        let auto = |t: &str| schema(&c, t).unwrap().into_iter().filter(Column::auto).map(|x| x.name).collect::<Vec<_>>();
        assert_eq!(auto("テスト"), ["ID", "更新者ID", "更新日時"]);
        assert!(auto("鍵").is_empty(), "利用者が決める鍵は外さない");
    }

    #[test]
    fn values_of_unknown_or_auto_columns_are_dropped_and_blank_is_null() {
        let c = mem();
        let x = json!({"ID": 9, "名前": "", "更新者ID": "なりすまし", "知らない列": 1});
        let got = writable(x.as_object().unwrap(), &schema(&c, "テスト").unwrap());
        assert_eq!(got, [("名前".to_string(), Value::Null)]);
    }

    #[test]
    fn only_existing_tables_are_resolved() {
        let c = mem();
        assert_eq!(resolve(&c, " テスト ").unwrap(), "テスト");
        assert!(resolve(&c, "sqlite_master").is_err());
        assert!(resolve(&c, "").is_err());
        assert!(resolve(&c, "テスト]; DROP TABLE [鍵").unwrap_err().contains("ありません"));
    }

    #[test]
    fn retired_tables_and_covered_tables_do_not_overlap() {
        for (name, _) in RETIRED {
            assert!(look(COVERED_BY, name).is_none() && look(EDITED_FROM, name).is_none(), "{name}");
        }
        assert_eq!(known("台車マスタ")["kind"], json!("here"));
        assert_eq!(short("台車マスタ"), "台車");
    }

    #[test]
    fn table_name_comes_from_the_path() {
        assert_eq!(table_of("/api/master-table/%E5%8F%B0%E8%BB%8A/update"), "台車");
        assert_eq!(table_of("/api/master-table/a%2Fb"), "a/b");
    }
}
