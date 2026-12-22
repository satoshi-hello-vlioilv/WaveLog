//! クエリ結合マスタの**読む側**（前は `backend/routes/masters/joins.py` の一覧と下見・§9.786）。どちらも読むだけ。
//!
//!   - `GET /api/query-join-master`        … 登録した結合・選べるデータソース・画面が並べる語彙（札の名前と説明）
//!   - `POST /api/query-join-master/probe` … 保存する前に、いまのデータで当ててみる（全モードで通す）
//!
//! 結合の当て方は [`crate::query_join`]、完了突合の判定は [`crate::actual_lookup`]、持ち帰る値は [`crate::finish_columns`] の
//! それぞれ1箇所（一覧・予定と同じ答え）。ここに在るのは「何を数えて見せるか」だけ。
//! 定義の登録・更新・削除と既定の結合の切り替えはまだ Python（起動の前に読む表なので、起動の流れと一緒に移す）。

use crate::finish_columns::{finish_time_of, iso_raw, resolve_key_column, start_time_of, take_columns, take_names, take_of, EQUIP_TAG};
use crate::pyish::{py_str, py_str_or_empty, py_strip, truthy};
use crate::query_join::{self as qj, Live, Row, Sources};
use crate::tables::{self, norm_name, Cf};
use crate::{actual_lookup as al, datasource, plan_prep::Prep, plan_service::Env, schedule_repo, schedule_state, schedule_view, sqlfn};
use crate::{Ask, Reply};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

const SAMPLE: usize = 200;
const FINISH_SAMPLE: usize = 2000;
const TRIAL_EXAMPLES: usize = 6;
const NO_KEYS: &str = "突合キーを1組入れると、ここで結果を確かめられます。";

/// 用途の語彙（鍵・呼び名・短い名・何をするか・いつ使うか）。
const PURPOSES: [[&str; 5]; 2] = [
    [
        qj::PURPOSE_LIST,
        "一覧に列を足す",
        "列を足す",
        "この一覧の行に、相手の列を足します。",
        "品質・単価・在庫のような「参考として添えたい値」はこちら。",
    ],
    [
        qj::PURPOSE_FINISH,
        "完了突合（実績で予定を完了にする）",
        "完了突合",
        "作業スケジュールに組んだロットを相手のデータで探し、当たれば**作業完了**にします（開始・終了の列を選べば、その時刻を作業時間として登録します）。",
        "前工程やBOXの実績のように「終わったことが分かる」データはこちら。当たった行はこの予定へ保存するので、実績側から消えても残ります。",
    ],
];

/// いつ完了にするか（鍵・呼び名・何が起きるか）。
const FINISH_WHENS: [[&str; 3]; 2] = [
    ["gone", "仕掛から消えたら", "仕掛から無くなったロットを相手で探します（仕掛に残っている間は予定のまま）。"],
    ["hit", "実績に当たったら", "仕掛に残っていても、相手に当たった時点で完了にします。"],
];

/// 完了突合が予定へ残す値（鍵・呼び名・中身）。
const TAKES: [[&str; 3]; 3] = [
    ["times", "開始・終了の時刻だけ", "作業時間に使う2列だけ"],
    ["some", "選んだ列も残す", "内容欄に出す列も選ぶ"],
    ["all", "実績の列をすべて", "実績の行を丸ごと残す"],
];

/// いまの予定で試した内訳（種類・呼び名・色の調子・意味）。並びは画面が上から読む順＝直す手のある順。
const TRIAL_KINDS: [[&str; 4]; 7] = [
    [al::CODE_HIT, "完了にする", "ok", "実績に当たったロット。"],
    [al::CODE_IN_WORK, "予定のまま", "mid", "まだ実績に無く、仕掛にある。"],
    [al::CODE_GONE, "完了・時刻は人", "mid", "仕掛から消えたが実績に無い（完了にし、時刻は人が入れる）。"],
    [al::CODE_KEYS, "鍵が揃わない", "warn", "予定にも仕掛にも突合キーの値が無い。"],
    [al::CODE_NOFILE, "ファイルが無い", "warn", "その設備の実績のファイルが無い。"],
    [al::CODE_AMBIGUOUS, "決められない", "warn", "実績に同じキーの行が2件以上（「相手が2件以上あったら」＝空にする）。"],
    [al::CODE_READ, "読めない", "warn", "仕掛か実績を読めない。"],
];

fn text(d: &Value, k: &str) -> String {
    d.get(k).map(py_str_or_empty).unwrap_or_default()
}

// ---------------------------------------------------------------- 一覧
/// `entries` はデータソースの控え（並びはマスタの並び→最後に `MASTER`）。
pub fn list_with(src: &dyn Sources, entries: &[(String, Value)]) -> Result<Value, String> {
    let master = src.master_path();
    let mut items = match master.exists() {
        true => qj::query_joins(&tables::open_ro(&master).map_err(|f| f.msg)?, true)?,
        false => vec![],
    };
    // いつまでも効かない行は一覧の行で名指す（仕掛一覧ではエラーにしない・§9.605）。
    for d in &mut items {
        d["issue"] = json!(qj::definition_issue(src, d));
    }
    // 選べる相手はデータ接続に登録済みの物だけ（画面が別に一覧を作ると、消したデータソースが残る）。
    let sources: Vec<Value> = entries
        .iter()
        .filter(|(_, e)| text(e, "role") == "readonly")
        .map(|(k, e)| {
            let label = Some(text(e, "label")).filter(|s| !s.is_empty()).unwrap_or_else(|| k.clone());
            json!({"key": k, "label": label, "purpose": text(e, "purpose"),
                   "listed": e.get("listed").is_none_or(truthy), "preferred": text(e, "preferred")})
        })
        .collect();
    let patterns: Vec<&String> = entries.iter().filter(|(_, e)| !text(e, "pattern").is_empty()).map(|(k, _)| k).collect();
    // 既定の品質データ結合は、解除していても内容を返す（どうつないでいるかを見て真似できるように・§9.194）。
    let builtin = qj::builtin_def(src).map(|b| {
        json!({"name": b["name"], "left": b["left"], "right": b["right"], "leftTable": b["leftTable"], "rightTable": b["rightTable"],
               "kind": b["kind"], "purpose": qj::PURPOSE_LIST, "finishColumn": "", "multi": b["multi"], "keys": b["keys"]})
    });
    let words = |v: &[[&str; 3]]| v.iter().map(|[k, l, s]| json!({"key": k, "label": l, "summary": s})).collect::<Vec<_>>();
    Ok(json!({
        "ok": true, "items": items, "sources": sources, "multiModes": ["first", "blank"],
        "kinds": qj::kinds_json(), "kindDefault": qj::KIND_DEFAULT,
        "purposes": PURPOSES.map(|[k, l, sh, s, w]| json!({"key": k, "label": l, "short": sh, "summary": s, "when": w})),
        "purposeDefault": qj::PURPOSE_LIST, "finishWhens": words(&FINISH_WHENS), "takes": words(&TAKES),
        "patternSources": patterns, "builtinEnabled": qj::builtin_enabled(src), "builtin": builtin,
    }))
}

pub fn list_get(_ask: &Ask) -> Reply {
    let entries = datasource::dbs().map(|d| d.entries.as_slice()).unwrap_or(&[]);
    match list_with(&Live, entries) {
        Ok(v) => Reply::json(200, &v),
        Err(e) => Reply::json(500, &json!({"error": format!("クエリ結合マスタ読込失敗: {e}")})),
    }
}

// ---------------------------------------------------------------- 保存する前の下見
/// 相手を読む先の1つ。設備ごとのファイルなら設備名つき。読めなければ理由。
pub struct Side {
    pub equipment: String,
    pub cf: Result<Cf, String>,
}

/// 完了突合の相手を読む先の並び。**設備ごとのファイルの相手は、フォルダにある全部の設備**（どのファイルが型に合ったかまで言う・§9.595）。
pub fn sides(src: &dyn Sources, key: &str) -> Vec<Side> {
    let one = |cf| vec![Side { equipment: String::new(), cf }];
    let Some(e) = src.entry(key).filter(|_| !key.is_empty()) else {
        return one(Err("相手のデータソースが登録されていません。".into()));
    };
    if !e.pattern {
        return one(qj::source_cfg(src, key).ok_or_else(String::new));
    }
    let Some(d) = datasource::dbs().and_then(|d| d.entry(key)) else { return vec![] };
    let (folder, pattern) = (text(d, "path"), text(d, "pattern"));
    let mut found: Vec<String> = tables::pattern_files(key, &folder, &pattern).into_iter().map(|(_, equip, _)| equip).collect();
    if found.is_empty() {
        return one(Err(format!("フォルダ「{folder}」に、型「{pattern}」に合うファイルがありません。")));
    }
    found.sort();
    let cf = |equip: &str| {
        tables::cfg_for_key(key, equip).map_err(|e| match e {
            tables::ForKey::NoFile(t) => t,
            tables::ForKey::Fail(f) => f.msg,
        })
    };
    found.into_iter().map(|equip| Side { cf: cf(&equip), equipment: equip }).collect()
}

/// 下見の答えの器（一覧の結合も完了突合も同じ鍵）。
fn blank(kind: &str, label: &str) -> Map<String, Value> {
    let v = json!({"ok": false, "reason": "", "sampled": 0, "matched": 0, "ambiguous": 0, "addedColumns": 0, "addedColumnNames": [],
                   "table": "", "examples": [], "kind": kind, "kindLabel": label, "rowsAfter": 0, "droppedRows": 0, "addedRows": 0, "note": ""});
    v.as_object().cloned().unwrap_or_default()
}

fn put(out: &mut Map<String, Value>, k: &str, v: Value) {
    out.insert(k.into(), v);
}

/// 読んだ行（列・行）。
type Head = (Vec<String>, Vec<Row>);

/// 表の先頭から `n` 行。
fn head_rows(c: &rusqlite::Connection, t: &str, n: usize) -> Result<Head, String> {
    let e = |x: rusqlite::Error| x.to_string();
    let mut st = c.prepare(&format!("SELECT * FROM {} LIMIT {n}", tables::qi(t))).map_err(e)?;
    let cs: Vec<String> = st.column_names().map(str::to_string).collect();
    let rows = st
        .query_map([], |r| {
            cs.iter().enumerate().map(|(i, k)| Ok((k.clone(), sqlfn::json_of(r.get_ref(i)?)))).collect::<rusqlite::Result<Row>>()
        })
        .and_then(Iterator::collect)
        .map_err(e)?;
    Ok((cs, rows))
}

/// 名乗られた表、無ければ既定の表、それも無ければ最初の表。在るかは呼び手が見る。
fn pick_table(want: &str, preferred: &str, names: &[String]) -> String {
    let want = py_strip(want);
    if !want.is_empty() {
        want.to_string()
    } else if names.iter().any(|n| n == preferred) {
        preferred.to_string()
    } else {
        names.first().cloned().unwrap_or_default()
    }
}

fn no_table(side: &str, t: &str) -> String {
    format!("{side}の表「{}」がありません。", if t.is_empty() { "(未指定)" } else { t })
}

/// 実例の1行（`shown` の列だけ・空は空の字）。
fn example(row: &Row, shown: &[String]) -> Option<Value> {
    let v = |n: &String| row.get(n).filter(|v| !v.is_null()).map(py_str).unwrap_or_default();
    shown.iter().any(|n| !v(n).is_empty()).then(|| shown.iter().map(|n| (n.clone(), json!(v(n)))).collect::<Map<_, _>>().into())
}

/// 「一覧に列を足す」の下見: この一覧の先頭の行へ実際に当ててみる。
pub fn probe_list(src: &dyn Sources, d: &Value) -> Value {
    let kind = qj::kind_of(d);
    let mut out = blank(kind.key, kind.label);
    let left = text(d, "left");
    let fail = |mut out: Map<String, Value>, why: String| {
        put(&mut out, "reason", json!(why));
        Value::Object(out)
    };
    let Some(cf) = qj::source_cfg(src, &left) else {
        return fail(out, "対象のデータソースが登録されていません。".into());
    };
    let failed = |e: String| format!("対象のデータを読めません: {e}");
    let read = || -> Result<(String, Head), String> {
        let c = tables::open_ro(&cf.path).map_err(|f| failed(f.msg))?;
        let names = tables::table_names(&c).map_err(|f| failed(f.msg))?;
        let t = pick_table(&text(d, "leftTable"), &cf.preferred, &names);
        if !names.contains(&t) {
            return Err(no_table("対象", &t));
        }
        let got = head_rows(&c, &t, SAMPLE).map_err(failed)?;
        Ok((t, got))
    };
    let (t, (cs, rows)) = match read() {
        Ok(x) => x,
        Err(why) => return fail(out, why),
    };
    put(&mut out, "sampled", json!(rows.len()));
    let (_, merged, infos) = qj::apply_joins(src, &left, &t, cs, rows, std::slice::from_ref(d));
    let info = &infos[0];
    put(&mut out, "ok", info["applied"].clone());
    for k in
        ["reason", "matched", "ambiguous", "addedColumns", "addedColumnNames", "table", "rowsAfter", "droppedRows", "addedRows", "note"]
    {
        put(&mut out, k, info[k].clone());
    }
    let shown: Vec<String> = info["addedColumnNames"].as_array().into_iter().flatten().take(4).map(py_str).collect();
    // 当たった行の実例を3件（1件では「たまたま」と区別が付かない・§9.105）。
    put(&mut out, "examples", merged.iter().filter_map(|r| example(r, &shown)).take(3).collect::<Vec<_>>().into());
    Value::Object(out)
}

/// 相手の1ファイルを読んだ結果。`why` が空でなければ読めていない。
#[derive(Default)]
struct Read {
    table: String,
    columns: Vec<String>,
    rows: Vec<Row>,
    keys: Vec<String>,
    why: String,
}

fn read_side(cf: &Cf, want: &str, rights: &[String]) -> Read {
    let run = || -> Result<Read, String> {
        let c = tables::open_ro(&cf.path).map_err(|f| f.msg)?;
        let names = tables::table_names(&c).map_err(|f| f.msg)?;
        let table = pick_table(want, &cf.preferred, &names);
        if !names.contains(&table) {
            return Ok(Read { why: no_table("相手", &table), table, ..Read::default() });
        }
        let (columns, rows) = head_rows(&c, &table, FINISH_SAMPLE)?;
        let hit: Vec<Option<String>> = rights.iter().map(|n| resolve_key_column(&columns, n)).collect();
        let lost: Vec<&str> = rights.iter().zip(&hit).filter(|(_, h)| h.is_none()).map(|(n, _)| n.as_str()).collect();
        if !lost.is_empty() {
            let why = format!("相手の表「{table}」に突合キーの列がありません: {}", lost.join("・"));
            return Ok(Read { why, table, ..Read::default() });
        }
        Ok(Read { table, columns, rows, keys: hit.into_iter().flatten().collect(), why: String::new() })
    };
    run().unwrap_or_else(|e| Read { why: format!("相手のデータを読めません: {e}"), ..Read::default() })
}

/// 当たった行の作業時間。（開始・終了・分）。読めない・終わりが始まりより前なら分は無い。
fn work_span(d: &Value, r: &Row) -> (String, String, Option<f64>) {
    let (st, en) = (start_time_of(d, r), finish_time_of(d, r));
    let mins = iso_raw(&st).zip(iso_raw(&en)).map(|((a, _), (b, _))| schedule_view::minutes_between(a, b));
    (st, en, mins.filter(|m| *m >= 0.0).map(schedule_view::round1))
}

/// 完了突合の下見。**相手の側を見る**——探すのは「仕掛から消えた」ロットなので、いま仕掛にある行へ当てても設定の良し悪しを言えない。
/// 答えるのは、突合キーが揃った行・開始と完了を読めた行・予定へ残す値・設備ごとのファイルならどれを読んだか。
pub fn probe_finish(d: &Value, sides: Vec<Side>) -> Value {
    let mut out = blank(qj::PURPOSE_FINISH, PURPOSES[1][1]);
    for (k, v) in [
        ("finishColumn", json!(text(d, "finishColumn"))),
        ("finishReadable", json!(0)),
        ("startColumn", json!(text(d, "startColumn"))),
        ("startReadable", json!(0)),
        ("files", json!([])),
    ] {
        put(&mut out, k, v);
    }
    let rights: Vec<String> = d["keys"].as_array().into_iter().flatten().map(|k| text(k, "right")).filter(|s| !s.is_empty()).collect();
    if rights.is_empty() {
        put(&mut out, "reason", json!(NO_KEYS));
        return Value::Object(out);
    }
    let (mut all, mut files, mut errors) = (Read::default(), Vec::new(), Vec::new());
    for Side { equipment, cf } in sides {
        let named = |why: &str| if equipment.is_empty() { why.to_string() } else { format!("{equipment}: {why}") };
        let cf = match cf {
            Ok(cf) => cf,
            Err(why) => {
                if !equipment.is_empty() {
                    files.push(json!({"equipment": equipment, "rows": 0, "error": why}));
                }
                errors.push(why);
                continue;
            }
        };
        let mut got = read_side(&cf, &text(d, "rightTable"), &rights);
        if !equipment.is_empty() {
            files.push(json!({"equipment": equipment, "rows": got.rows.len(), "error": got.why}));
        }
        if all.table.is_empty() {
            all.table = got.table;
        }
        if !got.why.is_empty() {
            errors.push(named(&got.why));
            continue;
        }
        for r in &mut got.rows {
            r.insert(EQUIP_TAG.into(), json!(equipment));
        }
        all.rows.append(&mut got.rows);
        if all.columns.is_empty() {
            (all.columns, all.keys) = (got.columns, got.keys);
        }
    }
    put(&mut out, "files", json!(files));
    put(&mut out, "table", json!(all.table));
    let said = errors.iter().take(3).cloned().collect::<Vec<_>>().join("／");
    if all.rows.is_empty() && !errors.is_empty() {
        put(&mut out, "reason", json!(said));
        return Value::Object(out);
    }
    tally(&mut out, d, &all);
    if !errors.is_empty() && out["ok"] == json!(true) {
        let note = text(&Value::Object(out.clone()), "note");
        let sep = if note.is_empty() { "" } else { " " };
        put(&mut out, "note", json!(format!("{note}{sep}読めなかったファイル: {said}")));
    }
    Value::Object(out)
}

/// 読めた行を数える。**同じ鍵の重なりはファイルごと**（設備が違えば同じロットでも別物・§9.595）。
fn tally(out: &mut Map<String, Value>, d: &Value, all: &Read) {
    let mut seen: HashSet<Vec<String>> = HashSet::new();
    let (mut ambiguous, mut finish, mut start, mut timed, mut inverted) = (0, 0, 0, 0, 0);
    let mut sample = Value::Null;
    for r in &all.rows {
        let mut k: Vec<String> = all.keys.iter().map(|h| qj::norm_value(r.get(h))).collect();
        if k.iter().any(String::is_empty) {
            continue;
        }
        k.push(r.get(EQUIP_TAG).map(py_str).unwrap_or_default());
        if !seen.insert(k) {
            ambiguous += 1;
            continue;
        }
        let (st, en, mins) = work_span(d, r);
        finish += usize::from(!en.is_empty());
        start += usize::from(!st.is_empty());
        if !st.is_empty() && !en.is_empty() {
            *(if mins.is_some() { &mut timed } else { &mut inverted }) += 1;
        }
        if let Some(m) = mins.filter(|_| sample.is_null()) {
            let keys: Vec<String> = all.keys.iter().map(|h| r.get(h).map(py_str_or_empty).unwrap_or_default()).collect();
            sample = json!({"equipment": r.get(EQUIP_TAG), "keys": keys, "startAt": st, "endAt": en, "minutes": m});
        }
    }
    let matched = seen.len();
    // 見本も、保存したあとに予定へ残す値と同じ答え（`take_names`・`take_columns`）から作る。
    let names: Vec<String> = match take_names(d) {
        Some(want) => {
            let pref = text(d, "prefix");
            all.columns.iter().filter(|c| want.contains(&norm_name(c))).map(|c| format!("{pref}{c}")).collect()
        }
        None => qj::added_names(d, &all.columns, &[], &all.keys.iter().cloned().collect()).into_iter().map(|(_, n)| n).collect(),
    };
    let shown: Vec<String> = names.iter().take(4).cloned().collect();
    let examples: Vec<Value> = all.rows.iter().filter_map(|r| example(&take_columns(d, r), &shown)).take(3).collect();
    for (k, n) in [
        ("sampled", all.rows.len()),
        ("matched", matched),
        ("ambiguous", ambiguous),
        ("finishReadable", finish),
        ("startReadable", start),
        ("timed", timed),
        ("inverted", inverted),
        ("addedColumns", names.len()),
    ] {
        put(out, k, json!(n));
    }
    put(out, "sample", sample);
    put(out, "addedColumnNames", json!(names));
    put(out, "examples", json!(examples));
    put(out, "ok", json!(matched > 0));
    let (fc, sc) = (text(d, "finishColumn"), text(d, "startColumn"));
    if matched == 0 {
        let t = &all.table;
        put(out, "reason", json!(format!("相手の表「{t}」に、突合キーが揃った行がありません（キーの列が空の行しかありません）。")));
    } else if fc.is_empty() {
        put(out, "note", json!("完了日時の列が未指定です。完了にはしますが、さかのぼりでは常に表示されます。"));
    } else if finish == 0 {
        put(out, "note", json!(format!("完了日時の列「{fc}」を読めた行がありません。完了にはしますが、さかのぼりでは常に表示されます。")));
    } else if !sc.is_empty() && start == 0 {
        put(out, "note", json!(format!("開始日時の列「{sc}」を読めた行がありません。作業時間は登録されず、時刻の入力を求めます。")));
    }
}

// ---------------------------------------------------------------- いまの予定で試す（完了突合）
/// 試す予定: **まだ完了にしていない作業の親行**（全設備）。確定した完了・取消と、当たった実績を持つ行は数えない（もう動かない）。
pub fn trial_plans(c: &rusqlite::Connection) -> Vec<(Value, Value)> {
    schedule_repo::plan_rows(c, &Value::Null, false)
        .iter()
        .filter(|r| schedule_state::saved_actual_source(&r[22]).is_none())
        .map(|r| schedule_view::entry_of_row(r))
        .filter(|(e, _)| {
            let done = schedule_state::PLAN_TERMINAL_STATES.contains(&text(e, "storedState").as_str());
            text(e, "kind") == "作業" && e["parentId"].is_null() && !done
        })
        .collect()
}

/// この定義だけで1件ずつ判定し、種類ごと・設備ごとに数える。判定（`lookup`）は保存したあとと同じ物を呼び手が渡す。
pub fn trial(plans: &[(Value, Value)], lookup: &dyn Fn(&Value, &Value) -> Value) -> Value {
    let zero = || TRIAL_KINDS.iter().map(|k| (k[0].to_string(), json!(0))).collect::<Map<_, _>>();
    let up = |m: &mut Map<String, Value>, k: &str| {
        let n = m.get(k).and_then(Value::as_i64).unwrap_or(0) + 1;
        m.insert(k.into(), json!(n));
    };
    let (mut counts, mut lacking, mut timed_n) = (zero(), Map::new(), 0);
    let mut equips: Map<String, Value> = Map::new();
    let mut examples: Map<String, Value> = TRIAL_KINDS.iter().map(|k| (k[0].to_string(), json!([]))).collect();
    for (entry, detail) in plans {
        let r = lookup(entry, detail);
        let code = Some(text(&r, "code")).filter(|c| !c.is_empty()).unwrap_or_else(|| al::CODE_READ.into());
        up(&mut counts, &code);
        for n in r["lacking"].as_array().into_iter().flatten() {
            up(&mut lacking, &py_str(n));
        }
        let eq = text(entry, "equipment");
        if let Value::Object(m) = equips.entry(eq.clone()).or_insert_with(|| Value::Object(zero())) {
            up(m, &code);
        }
        let (st, en) = (text(&r, "startedAt"), text(&r, "finishedAt"));
        let timed = !st.is_empty() && !en.is_empty() && en >= st;
        timed_n += usize::from(timed);
        if let Some(ex) = examples.get_mut(&code).and_then(Value::as_array_mut).filter(|ex| ex.len() < TRIAL_EXAMPLES) {
            ex.push(json!({"lot": text(entry, "lotNo"), "equipment": eq, "startAt": st, "endAt": en, "timed": timed, "reason": text(&r, "reason")}));
        }
    }
    let kinds: Map<String, Value> =
        TRIAL_KINDS.iter().map(|[k, l, tone, m]| (k.to_string(), json!({"label": l, "tone": tone, "meaning": m}))).collect();
    json!({"plans": plans.len(), "counts": counts, "timed": timed_n, "lacking": lacking, "equipments": equips, "examples": examples,
           "order": TRIAL_KINDS.map(|k| k[0]), "kinds": kinds})
}

/// 共有の予定の手元の写しで試す。読めなければ理由（下見そのものは止めない）。
fn trial_live(d: &Value) -> Value {
    let resolve = crate::match_io::DbsResolve;
    let wk = crate::match_io::work_key();
    let live = crate::plan_live::Live::new(&resolve, &wk);
    let why = match live.prepare() {
        Prep::Ready { .. } => None,
        Prep::NotConfigured => Some("schedule_share_pathが未設定のため、スケジュール機能は無効です。".to_string()),
        Prep::Unavailable(t) => Some(t),
    };
    match (why, live.shared()) {
        (None, Some(c)) => trial(&trial_plans(&c), &|entry, detail| live.lookup(detail, entry, std::slice::from_ref(d))),
        (why, _) => {
            json!({"error": format!("いまの予定を読めませんでした（{}）。", why.unwrap_or_else(|| "手元の写しがありません".into()))})
        }
    }
}

/// 送られた設定を、保存したときと同じ形に整える。
fn definition(x: &Map<String, Value>) -> Value {
    let raw = |k: &str| x.get(k).cloned().unwrap_or(Value::Null);
    let t = |k: &str| py_str_or_empty(&raw(k));
    let or = |k: &str, other: &str| Some(t(k)).filter(|s| !s.is_empty()).unwrap_or_else(|| other.into());
    let columns = Value::Array(qj::normalize_columns(&raw("columns")));
    let finish = t("purpose") == qj::PURPOSE_FINISH;
    json!({
        "id": raw("id"), "name": or("name", "(下見)"), "left": t("left"), "leftTable": t("leftTable"),
        "right": t("right"), "rightTable": t("rightTable"), "keys": qj::normalize_keys(&raw("keys")),
        "take": take_of(&raw("take"), &columns), "columns": columns, "prefix": t("prefix"),
        "multi": t("multi"), "kind": or("kind", qj::KIND_DEFAULT),
        "purpose": if finish { qj::PURPOSE_FINISH } else { qj::PURPOSE_LIST },
        "finishColumn": t("finishColumn"), "startColumn": t("startColumn"),
        "finishWhen": qj::finish_when_of(&raw("finishWhen")), "active": true,
    })
}

/// 下見の答え。**用途で見る場所が変わる**（§9.365）。相手の読む先と、いまの予定で試す道は呼び手が渡す。
pub fn probe_with(x: &Map<String, Value>, src: &dyn Sources, sides: &dyn Fn(&str) -> Vec<Side>, trial: &dyn Fn(&Value) -> Value) -> Value {
    let d = definition(x);
    if d["keys"].as_array().is_none_or(Vec::is_empty) {
        return json!({"ok": true, "result": {"ok": false, "reason": NO_KEYS, "sampled": 0, "matched": 0, "ambiguous": 0,
                      "addedColumns": 0, "addedColumnNames": [], "table": "", "examples": []}});
    }
    if d["purpose"] == json!(qj::PURPOSE_FINISH) {
        return json!({"ok": true, "result": probe_finish(&d, sides(&text(&d, "right"))), "trial": trial(&d)});
    }
    json!({"ok": true, "result": probe_list(src, &d)})
}

pub fn probe_post(ask: &Ask) -> Reply {
    match crate::master_http::body_of(ask) {
        Ok(x) => Reply::json(200, &probe_with(&x, &Live, &|key| sides(&Live, key), &trial_live)),
        Err(r) => r,
    }
}
