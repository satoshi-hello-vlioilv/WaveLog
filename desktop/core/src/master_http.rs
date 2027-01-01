//! マスタの書く口（POST）の共通の道具（§9.746・§9.747）。**Rust の書き手が受ける口は、ここの `write`／`reply` を通る**。
//!
//! 順番: 門（`master_guard::live`）→ 書込サイクル（`master_write::run`）→ マスタを開いて書く → 答える。
//! 断り・失敗の形（403・409・503・400・500）と、共有へ書き出せなかったときの `X-WL-Master-Notice` もここの1箇所。

use crate::table_def::{Fail, TableDef};
use crate::{error_reply, sqlfn, Ask, Reply};
use rusqlite::Connection;
use serde_json::{json, Map, Value};

pub fn body_of(ask: &Ask) -> Result<Map<String, Value>, Reply> {
    match serde_json::from_slice::<Value>(ask.body) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(Value::Null) => Ok(Map::new()),
        _ => Err(error_reply(400, "bad_request", "本文が JSON の辞書ではありません。")),
    }
}

/// 本文に**宣言していない項目が無いか**（名乗りの鍵は通す）。綴り違いを黙って捨てると「押したのに効かない」になるので断る。
pub fn known_only(x: &Map<String, Value>, keys: &[&str]) -> Result<(), String> {
    const IDENTITY: [&str; 7] = ["user_id", "userId", "updated_by", "更新者ID", "pc_name", "pcName", "端末名"];
    let mut odd: Vec<&str> = x.keys().map(String::as_str).filter(|k| !keys.contains(k) && !IDENTITY.contains(k)).collect();
    if odd.is_empty() {
        return Ok(());
    }
    odd.sort_unstable();
    Err(format!("知らない項目です: {}", odd.join("、")))
}

/// 更新者（本文の指定 → この端末のログイン ID・Python の `request_user_id`）。
pub fn user_id(x: &Map<String, Value>) -> String {
    user_id_or(x, || crate::pyish::py_str_or_empty(&crate::identity::current_login_id(&crate::plan_live::login_values)))
}

/// [`user_id`] の、本文に無いときの名乗りを渡す版（書込役は頼んだ端末の人にする）。
pub fn user_id_or(x: &Map<String, Value>, login: impl FnOnce() -> String) -> String {
    said(x, &["user_id", "userId", "updated_by", "更新者ID"]).unwrap_or_else(login).chars().take(50).collect()
}

/// 操作した端末の名前（本文の指定 → 渡された PC 名・Python の `request_pc_name`）。
pub fn pc_name_or(x: &Map<String, Value>, pc: &str) -> String {
    said(x, &["pc_name", "pcName", "端末名"]).unwrap_or_else(|| pc.to_string()).chars().take(80).collect()
}

/// 本文が名乗った名前。ブラウザの相手の名乗りはサーバーが決めた物だけを使う（本文でほかの人になりすませない・§9.835）。
fn said(x: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    if crate::peer::now().is_some() {
        return None;
    }
    keys.iter().map(|k| x.get(*k).map(crate::pyish::py_str_or_empty).unwrap_or_default().trim().to_string()).find(|v| !v.is_empty())
}

/// 「分」の欄の答え（空は`None`）。**読めない字はここで断る**——「25分」を字のまま入れると、その停止を含む設備の
/// 予定が1件も開けなくなる（§9.898）。書く口はどれもここを通す。
pub fn minutes_of(v: &Value) -> Result<Option<f64>, String> {
    let n = match v {
        Value::Null => return Ok(None),
        Value::String(t) if t.trim().is_empty() => return Ok(None),
        Value::String(t) => t.trim().parse::<f64>().ok(),
        other => other.as_f64(),
    };
    n.filter(|n| n.is_finite() && *n >= 0.0).map(Some).ok_or_else(|| {
        let word = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        format!("分は 0 以上の数だけで入れてください（{word}）。")
    })
}

pub fn int_of(v: &Value) -> Result<i64, String> {
    match v {
        // Python の `int(12.5)` は 12（小数は切り捨てる）。
        Value::Number(n) => {
            n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).ok_or_else(|| format!("invalid literal for int() with base 10: '{n}'"))
        }
        Value::String(s) => s.trim().parse::<i64>().map_err(|_| format!("invalid literal for int() with base 10: '{s}'")),
        other => Err(format!("int() argument must be a string or a number, not '{}'", crate::pyish::py_str_or_empty(other))),
    }
}

pub fn blank(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null)) || v.is_some_and(|v| v.as_str() == Some(""))
}

/// 読む口が使うマスタの接続（SQL 関数つき）。まだファイルが無ければ空の DB（作らない・表が無い物として読む）。
pub fn open_master() -> Result<Connection, Fail> {
    let path = crate::datasource::dbs()
        .map(|d| d.master_path.clone())
        .ok_or_else(|| Fail::Value("マスタの置き場がまだ決まっていません。".into()))?;
    let c = if path.exists() { Connection::open(path)? } else { Connection::open_in_memory()? };
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    sqlfn::register(&c)?;
    Ok(c)
}

/// 読む前に表をそろえる（そろっていれば触らない）。作ったときだけ true。用意できなければログに残し、在るぶんだけ読む。
pub fn ready(c: &Connection, table: &TableDef, ensure: impl FnOnce(&Connection) -> Result<bool, Fail>) -> Result<bool, Fail> {
    prepare(c, &table.table, table.is_ready(c)?, ensure)
}

/// [`ready`] の、そろっているかを呼び手が答える版（種・目印まで見る表のため）。
pub fn prepare(c: &Connection, table: &str, done: bool, ensure: impl FnOnce(&Connection) -> Result<bool, Fail>) -> Result<bool, Fail> {
    if done {
        return Ok(false);
    }
    Ok(tx(c, || ensure(c)).unwrap_or_else(|e| {
        let text = format!("表を用意できません（在るぶんだけ読みます）: {table}: {e}");
        crate::mirror_service::app_log(crate::mirror_state::Level::Warning, &text);
        false
    }))
}

/// 書込の結果。画面へ知らせる字（共有へ書き出せなかったとき）は`notice`で運ぶ。
pub struct Wrote<T> {
    pub value: Result<T, Fail>,
    pub notice: String,
}

/// 門 → 書込サイクル → マスタを開いて書く。断りは 403。
pub fn write<T>(endpoint: &str, uid: &str, f: impl FnOnce(&Connection) -> Result<T, Fail>) -> Result<Wrote<T>, Reply> {
    write_in("masters", endpoint, uid, f)
}

/// この端末がその書込をしてよいか。断るなら答え（403・切断なら理由つき）。[`write`] は自分で確かめるので、書く前に長い確かめをする口だけが先に呼ぶ。
pub fn denied(blueprint: &str, endpoint: &str) -> Option<Reply> {
    crate::master_guard::live("POST", blueprint, endpoint).map(refusal)
}

/// 門の断りを答えの形へ。
pub fn refusal(d: crate::master_guard::Denied) -> Reply {
    let mut v = json!({"error": d.error});
    if !d.revoked.is_null() {
        v["revoked"] = d.revoked;
    }
    Reply::json(d.status, &v)
}

/// [`write`] の、ブループリントを指す版（設定系マスタは`schedule`の口・§9.748）。
pub fn write_in<T>(blueprint: &str, endpoint: &str, uid: &str, f: impl FnOnce(&Connection) -> Result<T, Fail>) -> Result<Wrote<T>, Reply> {
    if let Some(r) = denied(blueprint, endpoint) {
        return Err(r);
    }
    let (login, pc) = crate::plan_live::me();
    let Some(path) = crate::datasource::dbs().map(|d| d.master_path.clone()) else {
        return Err(error_reply(503, "unavailable", "マスタの置き場がまだ決まっていません。"));
    };
    let run = || -> Result<T, Fail> {
        let c = Connection::open(&path)?;
        c.busy_timeout(std::time::Duration::from_secs(10))?;
        sqlfn::register(&c)?;
        f(&c)
    };
    match crate::master_write::run(&login, &pc, uid, run) {
        Ok(done) => Ok(Wrote { value: done.value, notice: done.notice }),
        // 他の端末が更新中・共有を読めない（409・503）
        Err(e @ crate::master_cycle::Fail::Held { .. }) => Err(Reply::json(409, &json!({"error": e.to_string()}))),
        Err(e) => Err(Reply::json(503, &json!({"error": e.to_string()}))),
    }
}

/// 書込の結果を Python と同じ形で答える（`ValueError` は 400・ほかは 500・成功は 200）。
pub fn reply(r: Result<Wrote<Value>, Reply>, fail: &str) -> Reply {
    let w = match r {
        Err(denied) => return denied,
        Ok(w) => w,
    };
    let mut out = match w.value {
        Ok(v) => Reply::json(200, &v),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"error": m})),
        // `fail`が空なら例外の字だけ。
        Err(e) if fail.is_empty() => Reply::json(500, &json!({"error": e.to_string()})),
        Err(e) => Reply::json(500, &json!({"error": format!("{fail}: {e}")})),
    };
    if !w.notice.is_empty() {
        out.headers.push(("X-WL-Master-Notice".into(), crate::statics::url_quote(&w.notice)));
    }
    out
}

/// 1つの書込を1つの取引で挟む（成功したら確定・失敗したら全部戻す）。
pub fn tx<T>(c: &Connection, f: impl FnOnce() -> Result<T, Fail>) -> Result<T, Fail> {
    c.execute_batch("BEGIN IMMEDIATE")?;
    match f() {
        Ok(v) => {
            c.execute_batch("COMMIT")?;
            Ok(v)
        }
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// 状態コードを自分で決める書込の答え（409 の断りなど）。
pub struct Out {
    pub status: u16,
    pub body: Value,
}

/// [`reply`] の、状態コードを書き手が決める版（失敗の形は同じ）。
pub fn reply_with(r: Result<Wrote<Out>, Reply>, fail: &str) -> Reply {
    let w = match r {
        Err(denied) => return denied,
        Ok(w) => w,
    };
    let mut out = match w.value {
        Ok(o) => Reply::json(o.status, &o.body),
        Err(Fail::Value(m)) => Reply::json(400, &json!({"error": m})),
        Err(e) => Reply::json(500, &json!({"error": format!("{fail}: {e}")})),
    };
    if !w.notice.is_empty() {
        out.headers.push(("X-WL-Master-Notice".into(), crate::statics::url_quote(&w.notice)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 入れ子の上限（128段）をすり抜ける本文でスタックを使い切ると、窓ごと落ちる（受け止められない・§9.865）。
    /// 製品の exe は Tauri の都合で serde_json の `raw_value` が効いているので、試験も同じ機能で回す（`[dev-dependencies]`）。
    #[test]
    fn 入れ子を隠した本文でも落ちずに答える() {
        let mut nested = "1".to_string();
        for _ in 0..400 {
            let text = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120)).replace('\\', "\\u005c").replace('"', "\\u0022");
            nested = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
        }
        assert!((nested.len() as u64) < crate::http_door::LAN.body, "受け口が読む大きさ: {}", nested.len());
        let ask = Ask { method: "POST", path: "", query: "", headers: Vec::new(), body: nested.as_bytes() };
        let _ = body_of(&ask); // 断っても読めてもよい。落ちないことだけを見る
    }
}
