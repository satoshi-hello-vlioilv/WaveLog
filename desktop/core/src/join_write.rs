//! クエリ結合マスタの**書き手**（P4・§9.804・前は `master_repo.query_join_save` ほかと `routes/masters/joins.py`）。
//!
//! **この表を書くのはここの1か所**（読む側は [`crate::query_join`]、画面の一覧と下見は [`crate::join_master`]）。
//!
//! 約束（Python と同じ）:
//!   * 結合名は1つだけ（列名がぶつかったときの接頭辞にも見出しにも使う）
//!   * 送られなかった「開始日時列・完了の条件・持ち帰る値」は今の値のまま（古い画面の保存で消えない・§9.595）
//!   * 用途に効かない設定は残さない（完了突合は結合の仕方を持たず、一覧に足す行は完了の条件を持たない）
//!   * `[スケジュール除外]` は「使わない」側を保存する（§9.132）。既定の値は空で保存する
//!   * 知らない項目では断らない（画面は読んだ行の項目もそのまま送り返す）
//!
//! 起動のときの一度きりの引き継ぎ（旧い突合キー・BOX実績の突合）もここ（[`migrate`]・口 `POST /__core/joins/prepare`）。

use crate::datasource::{self, PURPOSE_ACTUAL, PURPOSE_WORK};
use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write};
use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::query_join as qj;
use crate::report_block::set_path_config;
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

fn def() -> TableDef {
    let columns = [
        ("結合名", "TEXT"),
        ("対象データソース", "TEXT"),
        ("対象テーブル", "TEXT"),
        ("相手データソース", "TEXT"),
        ("相手テーブル", "TEXT"),
        ("突合キーJSON", "TEXT"),
        ("取り込む列JSON", "TEXT"),
        ("接頭辞", "TEXT"),
        ("複数一致", "TEXT"),
        ("表示順", "INTEGER"),
        ("有効", "INTEGER"),
        ("結合方法", "TEXT"),
        ("用途", "TEXT"),
        ("完了日時列", "TEXT"),
        ("スケジュール除外", "INTEGER"),
        ("開始日時列", "TEXT"),
        ("完了の条件", "TEXT"),
        ("持ち帰る値", "TEXT"),
    ];
    TableDef::new(qj::TABLE, "結合ID", &columns, "[表示順],[結合ID]").expect("クエリ結合マスタの列")
}

/// 表を用意する（無ければ作り、後から足した列が無ければ足す）。
fn ensure(c: &Connection) -> Result<TableDef, Fail> {
    let t = def();
    if t.exists(c)? {
        t.add_missing(c)?;
    } else {
        t.create(c)?;
        c.execute("CREATE INDEX [IX_クエリ結合マスタ_対象] ON [クエリ結合マスタ] ([対象データソース],[対象テーブル],[表示順])", [])?;
    }
    Ok(t)
}

fn refuse<T>(text: impl Into<String>) -> Result<T, Fail> {
    Err(Fail::Value(text.into()))
}

fn cut(v: &Value, n: usize) -> String {
    py_strip(&py_str_or_empty(v)).chars().take(n).collect()
}

/// 1件を登録する（`id` があればその行を直す）。戻り値は結合 ID。
pub fn save(c: &Connection, x: &Map<String, Value>, uid: &str, id: Option<i64>) -> Result<i64, Fail> {
    let t = ensure(c)?;
    let raw = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
    let text = |k: &str| cut(&raw(k), usize::MAX);
    let name = cut(&raw("name"), 60);
    if name.is_empty() {
        return refuse("結合名を入れてください。");
    }
    let (left, right) = (text("left"), text("right"));
    if left.is_empty() {
        return refuse("どの一覧へ足すか（対象のデータソース）を選んでください。");
    }
    if right.is_empty() {
        return refuse("どこから持ってくるか（相手のデータソース）を選んでください。");
    }
    let keys = qj::normalize_keys(&raw("keys"));
    if keys.is_empty() {
        return refuse("突合キーを1組以上入れてください（左右どちらの列名も要ります）。");
    }
    let now = match id {
        Some(id) => t.get(c, &json!(id))?,
        None => None,
    };
    // 送られてこなければ今の値のまま（§9.595）
    let keep = |k: &str, col: &str| match raw(k) {
        Value::Null => now.as_ref().map(|r| r[col].clone()).unwrap_or(Value::Null),
        v => v,
    };
    let finish = text("purpose") == qj::PURPOSE_FINISH;
    let mut columns = Value::Array(qj::normalize_columns(&raw("columns")));
    let take = if finish { qj::take_of(&keep("take", "持ち帰る値"), &columns) } else { "" };
    if finish && take != "some" {
        columns = json!([]); // 「時刻だけ」「すべて」は列の並びを持たない（§9.605）
    }
    let kind = text("kind");
    let vals = json!({
        "結合名": name, "対象データソース": left, "対象テーブル": text("leftTable"),
        "相手データソース": right, "相手テーブル": text("rightTable"),
        "突合キーJSON": Value::Array(keys).to_string(), "取り込む列JSON": columns.to_string(),
        "接頭辞": cut(&raw("prefix"), 40),
        "複数一致": if text("multi") == "blank" { "blank" } else { "first" },
        "表示順": if truthy(&raw("order")) { int_of(&raw("order")).map_err(Fail::Value)? } else { 0 },
        "有効": if text("enabled") == "無効" { 0 } else { -1 },
        "結合方法": if !finish && qj::is_kind(&kind) { kind.as_str() } else { qj::KIND_DEFAULT },
        "用途": if finish { qj::PURPOSE_FINISH } else { qj::PURPOSE_LIST },
        "完了日時列": if finish { cut(&raw("finishColumn"), 120) } else { String::new() },
        "スケジュール除外": i64::from(!raw("useInSchedule").is_null() && !truthy(&raw("useInSchedule"))),
        "開始日時列": if finish { cut(&keep("startColumn", "開始日時列"), 120) } else { String::new() },
        "完了の条件": if finish && qj::finish_when_of(&keep("finishWhen", "完了の条件")) == "hit" { "hit" } else { "" },
        "持ち帰る値": if take == "all" { "" } else { take },
    });
    let taken: i64 = c.query_row(
        "SELECT COUNT(*) FROM [クエリ結合マスタ] WHERE [結合名]=? AND [結合ID]<>?",
        rusqlite::params![vals["結合名"].as_str(), id.unwrap_or(-1)],
        |r| r.get(0),
    )?;
    if taken > 0 {
        return refuse(format!("結合名「{name}」は既に登録されています。別の名前にしてください。"));
    }
    let vals = vals.as_object().expect("列の辞書");
    match id {
        None => t.insert(c, vals, uid),
        Some(_) if now.is_none() => refuse("指定の結合が見つかりません。"),
        Some(id) => t.update(c, &json!(id), vals, uid).map(|_| id),
    }
}

/// 1件消す（無効にするだけの行を溜めない。有効／無効は別に持つ）。戻り値は消した数。
pub fn delete(c: &Connection, id: i64) -> Result<usize, Fail> {
    let t = def();
    if t.exists(c)? {
        t.delete(c, &json!(id))
    } else {
        Ok(0)
    }
}

// ---- 起動のときの一度きりの引き継ぎ ---------------------------------------------------------------------------------------

/// 突合キーの既定（§9.364）。
const DEFAULT_KEYS: [&str; 3] = ["ロット番号", "鋳造番号", "前工程実績_作業終了_日付"];
const FINISH_DONE: &str = "__finish_join_migrated__";
const FINISH_NAME: &str = "実績突合";
const BOX_DONE: &str = "__box_actual_join_registered__";
pub const BOX_NAME: &str = "BOX実績突合";
pub const BOX_KEYS: [(&str, &str); 3] = [("ロット番号", "ﾛｯﾄ番号"), ("鋳造番号", "鋳造番号"), ("BOX番号", "BOX番号")];
pub const BOX_START: &str = "BOX実績_作業開始_日付";
pub const BOX_FINISH: &str = "BOX実績_作業終了_日付";

/// 旧い突合キーの保存値（JSON の配列か、読点・改行の区切り）を列名の並びへ。空・読めないは既定。
fn match_keys(raw: &str) -> Vec<String> {
    let default = || DEFAULT_KEYS.map(str::to_string).to_vec();
    let raw = py_strip(raw);
    let items: Vec<String> = if raw.starts_with('[') {
        match serde_json::from_str::<Vec<Value>>(raw) {
            Ok(v) => v.iter().map(py_str_or_empty).collect(),
            Err(e) => {
                let text = format!("突合キーを読めませんでした({e})。既定の{}を使います。", DEFAULT_KEYS.join("/"));
                crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &text);
                return default();
            }
        }
    } else {
        raw.split(['\n', '、', ',']).map(str::to_string).collect()
    };
    let mut out: Vec<String> = Vec::new();
    for name in items.iter().map(|x| py_strip(x).to_string()) {
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    if out.is_empty() {
        default()
    } else {
        out
    }
}

/// 完了突合の1行を作る（名前がぶつかったら番号を足す。断られると目印が立たず毎回試すことになる）。
fn add_finish(c: &Connection, base: &str, more: Value, uid: &str) -> Result<i64, Fail> {
    let used: Vec<String> = joins(c)?.iter().map(|d| py_str_or_empty(&d["name"])).collect();
    let name =
        std::iter::once(base.to_string()).chain((2..).map(|n| format!("{base}{n}"))).find(|n| !used.contains(n)).expect("空いている名前");
    let mut x = json!({"name": name, "purpose": qj::PURPOSE_FINISH});
    let x = x.as_object_mut().expect("辞書");
    x.extend(more.as_object().cloned().unwrap_or_default());
    save(c, x, uid, None)
}

fn joins(c: &Connection) -> Result<Vec<Value>, Fail> {
    qj::query_joins(c, true).map_err(Fail::Db)
}

/// 引き継いだ結合の ID（何もしなければ None）。
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// 旧い突合キー（データソースマスタの`[突合キー]`・§9.364）から作った完了突合。
    pub finish: Option<i64>,
    /// 実績の置き場（設備ごとのファイル）の完了突合（§9.595）。
    pub boxed: Option<i64>,
}

/// 一度きりの引き継ぎ（目印があれば何もしない・利用者が自分で作った完了突合があれば作らない）。
/// BOX実績のほうは、仕掛か実績の置き場が無ければ**目印を立てずに**戻る（揃った起動で作る）。
pub fn migrate(c: &Connection) -> Result<Moved, Fail> {
    let marks = crate::master::path_config_rows(c)?;
    let (finish_done, box_done) = (marks.contains_key(FINISH_DONE), marks.contains_key(BOX_DONE));
    let mut out = Moved::default();
    if finish_done && box_done {
        return Ok(out);
    }
    let all = datasource::data_source_rows(c, true)?;
    let of = |p: &str| all.iter().find(|s| s.active && s.purpose == p);
    let work = of(PURPOSE_WORK).map(|s| s.key.clone());
    let ends_here = |right: Option<&str>| -> Result<bool, Fail> {
        Ok(joins(c)?.iter().any(|d| d["purpose"] == json!(qj::PURPOSE_FINISH) && right.is_none_or(|r| d["right"] == json!(r))))
    };
    if !finish_done {
        ensure(c)?;
        // 旧い突合キーは1つのファイルの設定。設備ごとのファイル（フォルダ）は後から入った物で、下の BOX実績が受け持つ
        let actual = of(PURPOSE_ACTUAL).filter(|s| s.file_pattern.is_empty());
        if let (Some(work), Some(actual), false) = (&work, actual, ends_here(None)?) {
            let names = match_keys(&actual.match_keys);
            let end = DEFAULT_KEYS[2];
            // 旧い設定は左右で同じ列名しか持てなかった
            let keys: Vec<Value> = names.iter().map(|k| json!({"left": k, "right": k})).collect();
            let end = if names.iter().any(|n| n == end) { end } else { "" };
            let more = json!({"left": work, "right": actual.key, "keys": keys, "finishColumn": end});
            out.finish = Some(add_finish(c, FINISH_NAME, more, "migrate:finish-join")?);
        }
        set_path_config(c, FINISH_DONE, "done", "migrate:finish-join")?;
    }
    if let (false, Some(work), Some(folder)) = (box_done, &work, all.iter().find(|s| !s.file_pattern.is_empty())) {
        ensure(c)?;
        if !ends_here(Some(&folder.key))? {
            let keys: Vec<Value> = BOX_KEYS.iter().map(|(l, r)| json!({"left": l, "right": r})).collect();
            let more = json!({"left": work, "right": folder.key, "keys": keys, "startColumn": BOX_START, "finishColumn": BOX_FINISH,
                              "finishWhen": "hit", "take": "times"});
            out.boxed = Some(add_finish(c, BOX_NAME, more, "migrate:box-actual")?);
        }
        set_path_config(c, BOX_DONE, "done", "migrate:box-actual")?;
    }
    Ok(out)
}

/// 口 `POST /__core/joins/prepare`。呼ぶのは起動の裏の糸（`services._masters()`）だけ。
/// 書込サイクルの外（設定系マスタの一度きりの引き継ぎ `/__core/config/prepare` と同じ）。
pub fn prepare_post(_ask: &Ask) -> Reply {
    let run = || -> Result<Moved, Fail> {
        let c = crate::master_http::open_master()?;
        tx(&c, || migrate(&c))
    };
    let log = |text: &str| crate::mirror_service::app_log(crate::mirror_state::Level::Info, text);
    match run() {
        Ok(m) => {
            if let Some(id) = m.finish {
                log(&format!(
                    "旧い突合キーをクエリ結合マスタの「完了突合」へ移しました（結合ID {id}）。マスタ管理 > クエリ結合から編集できます。"
                ));
            }
            if let Some(id) = m.boxed {
                log(&format!("実績の置き場の完了突合「{BOX_NAME}」（結合ID {id}）を登録しました。マスタ管理 > クエリ結合から直せます。"));
            }
            Reply::json(200, &json!({"ok": true, "finish": m.finish, "box": m.boxed}))
        }
        Err(e) => Reply::json(500, &json!({"error": e.to_string()})),
    }
}

// ---- 画面の口（書く4つ） ----------------------------------------------------------------------------------------------------

const REGISTER_FAIL: &str = "クエリ結合の登録に失敗しました";
const SAVE_FAIL: &str = "クエリ結合の保存に失敗しました";
const DELETE_FAIL: &str = "クエリ結合の削除に失敗しました";
const BUILTIN_FAIL: &str = "既定の結合を切り替えられませんでした";

fn bad(text: &str) -> Reply {
    Reply::json(400, &json!({"error": text}))
}

/// 本文の `id`（無い・数でないなら断りの答え）。
fn id_of(x: &Map<String, Value>, none: &str) -> Result<i64, Reply> {
    if blank(x.get("id")) || py_strip(&py_str_or_empty(&x["id"])).is_empty() {
        return Err(bad(none));
    }
    int_of(&x["id"]).map_err(|m| bad(&m))
}

/// `POST /api/query-join-master`（登録）。
pub fn register_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.query_join_master_register", &uid, |c| {
        tx(c, || save(c, &x, &uid, None)).map(|id| json!({"ok": true, "id": id, "updated_by": uid, "message": "結合を登録しました。"}))
    });
    reply(r, REGISTER_FAIL)
}

/// `POST /api/query-join-master/update`。
pub fn update_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let id = match id_of(&x, "更新対象IDがありません。") {
        Ok(id) => id,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.query_join_master_update", &uid, |c| {
        tx(c, || save(c, &x, &uid, Some(id))).map(|id| json!({"ok": true, "id": id, "updated_by": uid, "message": "結合を保存しました。"}))
    });
    reply(r, SAVE_FAIL)
}

/// `POST /api/query-join-master/delete`。
pub fn delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let id = match id_of(&x, "削除対象IDがありません。") {
        Ok(id) => id,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write("masters.query_join_master_delete", &uid, |c| {
        let n = delete(c, id)?;
        let message = if n > 0 { "結合を削除しました。" } else { "対象が見つかりませんでした。" };
        Ok(json!({"ok": true, "deleted": n, "updated_by": uid, "message": message}))
    });
    reply(r, DELETE_FAIL)
}

/// `POST /api/query-join-master/builtin`（既定の品質データ結合を使う／使わない・§9.194）。
/// 解除してもエラーにしない（足していた列が出なくなるだけ）。保存先はパス設定マスタの1行で、押した直後から効く。
pub fn builtin_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let said = x.get("enabled").filter(|v| !v.is_null()).map(|v| py_strip(&crate::pyish::py_str(v)).to_lowercase());
    let on = !said.is_some_and(|s| ["0", "false", "off", "no", "無効"].contains(&s.as_str()));
    let r = write("masters.query_join_master_builtin", &uid, |c| {
        set_path_config(c, qj::BUILTIN_SWITCH, if on { "" } else { "off" }, &uid)?;
        let message = if on {
            "既定の品質データ結合を使います。"
        } else {
            "既定の品質データ結合を解除しました。品質の列は一覧に出なくなります。"
        };
        Ok(json!({"ok": true, "enabled": on, "updated_by": uid, "message": message}))
    });
    reply(r, BUILTIN_FAIL)
}
