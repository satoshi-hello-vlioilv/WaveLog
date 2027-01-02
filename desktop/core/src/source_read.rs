//! データソースの下調べの3本（前は `backend/routes/tables.py`・§9.785）。どれも**読むだけ**。
//!
//!   - `GET /api/db-diagnose`      … 開くまでの段を順に試し、どこで失敗するかを返す（ログ・診断の画面・§9.75）
//!   - `GET /api/query-join/keys`   … この一覧に効く結合が、どの列の値を必要としているか（§9.193）
//!   - `POST /api/query-join/resolve` … 渡した鍵の値に結合を当て、**足される列だけ**を返す（作業スケジュールの表・全モードで通す）
//!
//! 結合の定義と当て方は [`crate::query_join`] の1箇所（一覧と同じ）。ここに書き写さない。

use crate::query_join::{self, Live, Row, Sources};
use crate::tables::{self, Cf, Fail};
use crate::{datasource, query, Ask, Reply};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// 1回に当てる行の上限。
const RESOLVE_MAX: usize = 2000;

// ---------------------------------------------------------------- 接続の診断
/// Python の `str(bool)` と同じ字（画面は「False」を「無い」と読む）。
fn yes_no(b: bool) -> String {
    if b { "True" } else { "False" }.into()
}

struct Steps(Vec<Value>);

impl Steps {
    fn add(&mut self, name: &str, got: Result<String, (String, Option<i32>)>) {
        self.0.push(match got {
            Ok(v) => json!({"name": name, "ok": true, "value": v}),
            Err((e, win)) => json!({"name": name, "ok": false, "error": e, "winerror": win}),
        });
    }
    fn io(&mut self, name: &str, got: std::io::Result<String>) {
        self.add(name, got.map_err(|e| (e.to_string(), e.raw_os_error().filter(|_| cfg!(windows)))));
    }
}

/// 絶対にした道（無いファイルでも答える。Windows の `\\?\` は外す）。
fn resolved(path: &Path) -> std::io::Result<PathBuf> {
    let full = std::fs::canonicalize(path).or_else(|_| std::path::absolute(path))?;
    let text = full.to_string_lossy();
    Ok(match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(rest), _) => PathBuf::from(format!(r"\\{rest}")),
        (None, Some(rest)) => PathBuf::from(rest),
        _ => full,
    })
}

fn first_byte(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let n = std::fs::File::open(path)?.read(&mut [0u8; 1])?;
    Ok(if n == 0 { String::new() } else { "OK".into() })
}

/// `targets` は診断できる接続先の一覧（画面の選択肢・決め打ちにしない）。
pub fn diagnose_with(k: &str, cf: Result<Cf, Fail>, targets: Value) -> Value {
    let cf = match cf {
        Ok(cf) => cf,
        Err(f) => return json!({"db": k, "steps": [{"name": "DB名の解決", "ok": false, "error": f.msg}]}),
    };
    let path = cf.path.as_path();
    let mut st = Steps(Vec::new());
    st.io("親フォルダの存在確認 (Path.exists)", path.parent().unwrap_or(path).try_exists().map(yes_no));
    st.io("ファイルの存在確認 (Path.exists / os.stat)", path.try_exists().map(yes_no));
    st.io("サイズ・更新時刻 (Path.stat)", std::fs::metadata(path).map(|m| m.len().to_string()));
    st.io("パスの正規化 (Path.resolve)", resolved(path).map(|p| p.display().to_string()));
    st.io("読み取りで1バイト開く (open)", first_byte(path));
    let opened = tables::open_ro(path).and_then(|c| tables::table_names(&c)).map(|n| format!("テーブル{}件", n.len()));
    st.add("SQLiteへ接続してテーブル一覧を取得", opened.map_err(|f| (f.msg, None)));
    let ok = st.0.iter().all(|s| s["ok"] == json!(true));
    json!({"db": k, "steps": st.0, "path": path.display().to_string(), "is_absolute": path.is_absolute(),
           "is_unc": path.to_string_lossy().starts_with(r"\\"), "ok": ok, "targets": targets})
}

/// 診断する接続先（指定 → 仕掛 → マスタ）。
pub fn diagnose_key(q: &str, work: Option<&str>) -> String {
    query::get(q, "db").filter(|s| !s.is_empty()).or(work.filter(|s| !s.is_empty()).map(str::to_string)).unwrap_or_else(|| "MASTER".into())
}

pub fn diagnose_get(ask: &Ask) -> Reply {
    let d = datasource::dbs();
    let k = diagnose_key(ask.query, d.and_then(|d| d.purpose_key(datasource::PURPOSE_WORK)));
    let text = |e: &Value, key: &str| e.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let targets = d
        .map(|d| d.entries.iter())
        .into_iter()
        .flatten()
        .map(|(key, e)| {
            let label = Some(text(e, "label")).filter(|l| !l.is_empty()).unwrap_or_else(|| key.clone());
            json!({"key": key, "label": label, "role": text(e, "role")})
        })
        .collect::<Vec<_>>();
    Reply::json(200, &diagnose_with(&k, tables::cfg(&k), json!(targets)))
}

// ---------------------------------------------------------------- 結合の下調べ
/// 突合に要る列名と、当たる結合の顔ぶれ。`for=schedule` は「作業スケジュールでも使う」結合だけ（§9.365）。
pub fn join_keys_with(q: &str, src: &dyn Sources) -> Value {
    let arg = |k: &str| query::get(q, k).unwrap_or_default();
    let k = Some(arg("db")).filter(|s| !s.is_empty()).or(src.work_key()).unwrap_or_default();
    if k.is_empty() {
        return json!({"ok": true, "keys": [], "joins": []});
    }
    if let Err(why) = query_join::known_definitions(src) {
        return json!({"error": why});
    }
    let t = arg("table");
    let defs = query_join::definitions_for(src, &k, &t, arg("builtin") != "0", arg("for") == "schedule");
    let lefts: Vec<String> = defs
        .iter()
        .flat_map(|d| d["keys"].as_array().cloned().unwrap_or_default())
        .map(|x| x["left"].as_str().unwrap_or("").to_string())
        .collect();
    let joins: Vec<Value> =
        defs.iter().map(|d| json!({"name": d["name"], "right": d["right"], "builtin": d["builtin"] == json!(true)})).collect();
    json!({"ok": true, "db": k, "table": t, "keys": query_join::unique_columns(&lefts), "joins": joins})
}

pub fn join_keys_get(ask: &Ask) -> Reply {
    let v = join_keys_with(ask.query, &Live);
    Reply::json(if v.get("error").is_some() { 503 } else { 200 }, &v)
}

/// 渡した行に結合を当て、足された列の値だけを返す（行数は崩さない）。
pub fn join_resolve_with(body: &[u8], src: &dyn Sources) -> Reply {
    let x: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let text = |k: &str| crate::pyish::py_strip(&crate::pyish::py_str_or_none_empty(&x[k])).to_string();
    let Some(rows) = x["rows"].as_array() else {
        return Reply::json(400, &json!({"error": "rowsは配列で送ってください。"}));
    };
    let rows: Vec<Row> = rows.iter().take(RESOLVE_MAX).map(|r| r.as_object().cloned().unwrap_or_default()).collect();
    let k = Some(text("db")).filter(|s| !s.is_empty()).or(src.work_key()).unwrap_or_default();
    if k.is_empty() {
        return Reply::json(400, &json!({"error": "役割「仕掛」のデータソースが決まっていません。"}));
    }
    let t = text("table");
    let defs = query_join::definitions_for(src, &k, &t, x["builtin"] != json!(false), text("for") == "schedule");
    if defs.is_empty() {
        let values = vec![json!({}); rows.len()];
        return Reply::json(200, &json!({"ok": true, "db": k, "table": t, "joins": [], "columns": [], "values": values}));
    }
    let base = query_join::unique_columns(&rows.iter().flat_map(|r| r.keys().cloned()).collect::<Vec<_>>());
    let (_, merged, infos) = query_join::apply_joins(src, &k, &t, base, rows, &defs);
    let info = query_join::summarize(&infos);
    let added: Vec<String> =
        info["addedColumnNames"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let blank = |v: &Value| v.is_null() || v.as_str() == Some("");
    let values: Vec<Map<String, Value>> = merged
        .iter()
        .map(|m| added.iter().filter_map(|n| m.get(n).filter(|v| !blank(v)).map(|v| (n.clone(), v.clone()))).collect())
        .collect();
    Reply::json(200, &json!({"ok": true, "db": k, "table": t, "joins": infos, "columns": added, "values": values, "summary": info}))
}

pub fn join_resolve_post(ask: &Ask) -> Reply {
    join_resolve_with(ask.body, &Live)
}
