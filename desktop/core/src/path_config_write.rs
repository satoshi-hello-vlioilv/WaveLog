//! パス設定マスタとデータソースマスタを画面から書く側（§9.805。前は `backend/routes/path_config.py` の POST）。
//! 答える側は [`crate::path_config_read`]。起動のときの一度きりの書込（種・引き継ぎ）はまだ Python（`db_access.bootstrap`）。
//!
//! 守ること:
//!   * **送られてこなかった項目は触らない**。一部だけを送る保存で、残りの設定を消さない（§9.192・§9.212）。空は「既定へ戻す」
//!   * 個別の読み先（`<キー>_path`）は、登録された行のぶんだけ受ける（任意の鍵を書けるようにしない）
//!   * 役割（仕掛・品質・実績・スケジュール）は1件ずつ。2件目は、いま付いている行を言って断る
//!   * 画面が送り返す「効いている値」（`readMode`）を保存値に混ぜない（名称を直しただけで読み方が焼き付く・§9.250）
//!   * データソースの削除は無効にするだけ（行は残す）

use crate::datasource::{self, normalize_file_pattern, normalize_purpose, override_key, EQUIPMENT_TOKEN, PURPOSE_WORK, TABLE};
use crate::master_http::{blank, body_of, int_of, reply, tx, user_id, write_in};
use crate::pyish::{py_str_or_empty, py_strip, truthy};
use crate::report_block::set_path_config;
use crate::table_def::{Fail, TableDef};
use crate::{Ask, Reply};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

/// 選ぶ設定（鍵・画面での呼び名・選べる値）。
const CHOICES: [(&str, &str, &[&str]); 9] = [
    ("sikalot_source", "参照データの取得元", &["network", "local"]),
    ("rne_extract_enabled", "RNE抽出の定期実行", &["auto", "on", "off"]),
    ("db_mirror_enabled", "共有DBの写し", &["auto", "on", "off"]),
    ("db_mirror_update", "写しの更新", &["auto", "manual"]),
    ("schedule_watch_enabled", "共有スケジュールの見張り", &["auto", "on", "off"]),
    ("schedule_owner_enabled", "共有スケジュールの書き込み役", &["on", "off"]),
    ("schedule_session_block", "編集セッションで操作を止める", &["on", "off"]),
    ("schedule_source_sync", "元データが変わったときの扱い", &["auto", "confirm"]),
    ("cleanup_auto_enabled", "不要ファイルの定期掃除", &["on", "off"]),
];
/// 数の設定（鍵・画面での呼び名・下限）。
const NUMBERS: [(&str, &str, i64); 12] = [
    ("rne_extract_interval_sec", "RNE抽出間隔(秒)", 60),
    ("db_mirror_interval_sec", "共有DBの写しを見に行く間隔(秒)", 10),
    ("records_backup_export_interval_sec", "測定データの複製を見に行く間隔(秒)", 30),
    ("schedule_lock_ttl_sec", "スケジュールロックの有効期限(秒)", 1),
    ("schedule_lock_verify_delay_ms", "ロック確認までの待機時間(ミリ秒)", 0),
    ("schedule_watch_interval_sec", "共有スケジュールの変化を見る間隔(秒)", 5),
    ("schedule_watch_pause_sec", "取り込んだあと休む時間(秒)", 0),
    ("schedule_owner_port", "持ち主の受け口のポート", 1025),
    ("schedule_owner_ttl_sec", "持ち主の目印の有効期限(秒)", 30),
    ("cleanup_interval_sec", "不要ファイルの掃除の間隔(秒)", 300),
    ("cleanup_keep_days", "掃除で残す日数", 1),
    ("cleanup_keep_generations", "掃除で残す世代数", 1),
];
/// 字の設定（置き場・呼び名）。
const TEXTS: [&str; 9] = [
    "records_backup_export_path",
    "schedule_share_path",
    "records_share_dir",
    "rne_assets_dir",
    "rne_conf_path",
    "pc_name",
    // 起動アイコンの名前と絵の前の置き場（いまは この PC の控えが正・§9.568）
    "shortcut_name",
    "shortcut_icon",
    "update_dir",
];
const BLUEPRINT: &str = "path_config";

/// 画面から保存できる設定の鍵の全部。
pub(crate) fn keys() -> impl Iterator<Item = &'static str> {
    CHOICES.iter().map(|x| x.0).chain(NUMBERS.iter().map(|x| x.0)).chain(TEXTS)
}

fn text_of(x: &Map<String, Value>, k: &str) -> String {
    x.get(k).map(py_str_or_empty).map(|s| py_strip(&s).to_string()).unwrap_or_default()
}

// ---------------------------------------------------------------- パス設定
/// 送られてきた項目だけを検めて、書く値にする。断りは全部まとめて1つの文で言う。
fn settings_of(x: &Map<String, Value>) -> Result<Vec<(String, String)>, Fail> {
    let mut out: Vec<(String, String)> = vec![];
    let mut errors: Vec<String> = vec![];
    for (key, label, allowed) in CHOICES.iter().filter(|(k, _, _)| x.contains_key(*k)) {
        let v = text_of(x, key);
        if v.is_empty() || allowed.contains(&v.as_str()) {
            out.push(((*key).into(), v));
        } else {
            errors.push(format!("{label}は「{}」のいずれかを指定してください。", allowed.join("」「")));
        }
    }
    out.extend(TEXTS.iter().filter(|k| x.contains_key(**k)).map(|k| ((*k).to_string(), text_of(x, k))));
    for (key, label, min) in NUMBERS.iter().filter(|(k, _, _)| x.contains_key(*k)) {
        // 数の 0 は「空」ではない（下限で断る）
        let raw = match &x[*key] {
            Value::Number(n) => n.to_string(),
            v => py_strip(&py_str_or_empty(v)).to_string(),
        };
        match (raw.is_empty(), crate::pyish::py_int_str(&raw)) {
            (true, _) => out.push(((*key).into(), String::new())),
            (_, None) => errors.push(format!("{label}は整数で入力してください。")),
            (_, Some(n)) if n < *min => errors.push(format!("{label}は{min}以上で入力してください。")),
            (_, Some(n)) => out.push(((*key).into(), n.to_string())),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(Fail::Value(errors.join(" / ")))
    }
}

/// パス設定を保存する。
pub fn save_settings(c: &Connection, x: &Map<String, Value>, uid: &str) -> Result<(), Fail> {
    let mut updates = settings_of(x)?;
    // **今マスタにある行**を見る（足したばかりのデータソースの読み先を黙って捨てない）
    for s in datasource::data_source_rows(c, false)? {
        let k = override_key(&s.key);
        if x.contains_key(&k) {
            let v = text_of(x, &k);
            updates.push((k, v));
        }
    }
    updates.iter().try_for_each(|(k, v)| set_path_config(c, k, v, uid))
}

/// `POST /api/path-config-master`。
pub fn settings_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write_in(BLUEPRINT, "path_config.path_config_master_update", &uid, |c| {
        tx(c, || save_settings(c, &x, &uid)).map(|()| {
            json!({"ok": true, "updated_by": uid,
                   "message": "パス設定を保存しました。参照データの読み込み先・共有パスの変更はサーバー再起動後に反映されます。抽出間隔・ロック関連の設定は再起動不要で次回から反映されます。"})
        })
    });
    reply(r, "パス設定保存失敗")
}

// ---------------------------------------------------------------- データソース
fn def() -> TableDef {
    const COLUMNS: [(&str, &str); 15] = [
        ("キー", "TEXT"),
        ("表示名", "TEXT"),
        ("RNEファイル", "TEXT"),
        ("抽出テーブル", "TEXT"),
        ("出力ファイル", "TEXT"),
        ("共有パス", "TEXT"),
        ("既定テーブル", "TEXT"),
        ("表示順", "INTEGER"),
        ("有効", "INTEGER"),
        ("役割", "TEXT"),
        ("読み方", "TEXT"),
        ("一覧表示", "INTEGER"),
        // 前の版が持っていた突合の設定。いまはクエリ結合マスタの1行が持ち、ここは一度きりの引き継ぎの材料（書かない・§9.367）
        ("突合キー", "TEXT"),
        ("ロット識別JSON", "TEXT"),
        ("ファイル名の型", "TEXT"),
    ];
    TableDef::new(TABLE, "ソースID", &COLUMNS, "[表示順],[キー]").expect("列の宣言")
}

/// 表をそろえる。役割の列が無かった前の版の表には、今までどおり動く役割を補う（§9.87）。
pub(crate) fn ensure(c: &Connection) -> Result<(), Fail> {
    let d = def();
    let old = d.exists(c)? && !crate::master::columns(c, TABLE)?.iter().any(|n| n == "役割");
    d.ensure(c)?;
    if old {
        for s in datasource::default_sources() {
            c.execute(&format!("UPDATE [{TABLE}] SET [役割]=?1 WHERE [キー]=?2"), params![s.purpose, s.key])?;
        }
        if holder(c, PURPOSE_WORK, None)?.is_empty() {
            // キーを変えてある環境: 表示順が先頭の有効な行を「仕掛」とみなす（役割が空のままだと測定も予定も始められない）
            c.execute(
                &format!("UPDATE [{TABLE}] SET [役割]=?1 WHERE [ソースID]=(SELECT [ソースID] FROM [{TABLE}] WHERE [有効]<>0 ORDER BY [表示順],[キー] LIMIT 1)"),
                [PURPOSE_WORK],
            )?;
        }
    }
    // 旧い呼び名を残すと、役割の重なりを見る問い合わせがその行を見落とす（§9.193）
    c.execute(&format!("UPDATE [{TABLE}] SET [役割]=?1 WHERE [役割]='作業'"), [PURPOSE_WORK])?;
    Ok(())
}

/// その役割がいま付いている行のキー（`except` の行は除く）。無ければ空。
fn holder(c: &Connection, purpose: &str, except: Option<i64>) -> Result<String, Fail> {
    let sql = format!("SELECT [キー] FROM [{TABLE}] WHERE [役割]=?1 AND [有効]<>0 AND [ソースID]<>?2");
    let k = c.query_row(&sql, params![purpose, except.unwrap_or(-1)], |r| r.get::<_, Option<String>>(0)).optional()?;
    Ok(k.flatten().unwrap_or_default())
}

/// 送られてきた1行を検めて、キーと書く列にする。`now` は今の行（送っていない項目は今の値を残す）。
fn row_of(c: &Connection, x: &Map<String, Value>, key: &str, now: Option<&Map<String, Value>>) -> Result<Map<String, Value>, Fail> {
    let refuse = |t: String| Err(Fail::Value(t));
    let or = |v: String, other: &str| if v.is_empty() { other.to_string() } else { v };
    let kept = |k: &str| now.and_then(|r| r.get(k)).map(py_str_or_empty).unwrap_or_default();
    let purpose = normalize_purpose(&text_of(x, "purpose"));
    let raw = text_of(x, "filePattern");
    let pattern = normalize_file_pattern(&raw);
    if !raw.is_empty() && pattern.is_empty() {
        return refuse(format!(
            "ファイル名の型「{raw}」を読めません。設備名の入る所に {EQUIPMENT_TOKEN} を1つだけ書き、.sqlite3 などの拡張子で終えてください（例: 実績_{{設備}}.sqlite3）。"
        ));
    }
    if !purpose.is_empty() {
        let id = now.and_then(|r| r.get("ソースID")).and_then(Value::as_i64);
        let taken = holder(c, &purpose, id)?;
        if !taken.is_empty() {
            return refuse(format!(
                "役割「{purpose}」は既に「{taken}」に付いています。1つの役割は1件だけです。先にそちらを「その他」へ変えてください。"
            ));
        }
    }
    let order = match x.get("order").filter(|v| truthy(v)) {
        None => 0,
        Some(v) => int_of(v).map_err(|_| Fail::Value("表示順は整数で入力してください。".into()))?,
    };
    // 読み方: 明に選んだ物だけを保存する。`readMode` は解決の結果なので、選べる2つだけを受ける
    let shown = text_of(x, "readMode");
    let mode = if x.contains_key("mode") {
        text_of(x, "mode")
    } else if shown == datasource::MODE_SHARE || shown == datasource::MODE_RNE {
        shown
    } else {
        kept("読み方")
    };
    // 一覧に出すか。役割「仕掛」だけは隠せない（測定も予定も、あの一覧から始まる）
    let hide = match x.get("listed") {
        Some(Value::Bool(b)) => !b,
        Some(Value::Number(n)) => n.as_f64() == Some(0.0),
        _ => ["出さない", "非表示", "false", "0", "no"].contains(&text_of(x, "listed").as_str()),
    };
    let vals = json!({
        "キー": key, "表示名": or(text_of(x, "label"), key), "RNEファイル": text_of(x, "rne"), "抽出テーブル": or(text_of(x, "table"), "仕掛"),
        "出力ファイル": text_of(x, "output"), "共有パス": text_of(x, "share"), "既定テーブル": text_of(x, "preferred"), "表示順": order,
        "有効": if text_of(x, "enabled") == "無効" { 0 } else { -1 }, "役割": purpose, "読み方": datasource::read_mode_value(&mode),
        "一覧表示": if hide && purpose != PURPOSE_WORK { 0 } else { -1 },
        "ファイル名の型": if x.contains_key("filePattern") { pattern } else { kept("ファイル名の型") },
    });
    Ok(vals.as_object().cloned().unwrap_or_default())
}

/// 1行を登録・更新する。`id` があればその行（キーも付け替えられる）、無ければキーで探して在れば更新。→ (行の番号, キー, 新しく作ったか)
pub fn save_source(c: &Connection, x: &Map<String, Value>, uid: &str, id: Option<i64>) -> Result<(i64, String, bool), Fail> {
    let refuse = |t: &str| Err(Fail::Value(t.into()));
    let key = text_of(x, "key").to_uppercase();
    if key.is_empty() || key.chars().count() > 40 || !key.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        return refuse("キーは半角英数と _ で1〜40文字にしてください（一覧のURLに使うため）。");
    }
    if key == "MASTER" {
        return refuse("MASTER はマスタDB自身に予約されています。別のキーにしてください。");
    }
    ensure(c)?;
    let d = def();
    let same_key = d.fetch(c, "[キー]=?", &[json!(key)], None)?.into_iter().next();
    let now = match id {
        None => same_key,
        Some(id) => {
            let Some(row) = d.get(c, &json!(id))? else { return refuse("指定のデータソースが見つかりません。") };
            if same_key.is_some_and(|r| r["ソースID"] != json!(id)) {
                return refuse(&format!("キー「{key}」は別のデータソースが使っています。"));
            }
            Some(row)
        }
    };
    let vals = row_of(c, x, &key, now.as_ref())?;
    let (id, made) = match &now {
        Some(row) => {
            d.update(c, &row["ソースID"], &vals, uid)?;
            (row["ソースID"].as_i64().unwrap_or(0), false)
        }
        None => (d.insert(c, &vals, uid)?, true),
    };
    // 直接の指定（<キー>_path）は、画面が送ったときだけ書く
    if x.contains_key("overridePath") {
        set_path_config(c, &override_key(&key), &text_of(x, "overridePath"), uid)?;
    }
    Ok((id, key, made))
}

/// 無効にする（行は残す）。番号かキーで指す。→ キー
pub fn disable_source(c: &Connection, x: &Map<String, Value>, uid: &str) -> Result<String, Fail> {
    let key = text_of(x, "key").to_uppercase();
    let by_id = !blank(x.get("id"));
    if !by_id && key.is_empty() {
        return Err(Fail::Value("削除対象がありません。".into()));
    }
    ensure(c)?;
    let d = def();
    let row = if by_id {
        d.get(c, &json!(int_of(&x["id"]).map_err(Fail::Value)?))?
    } else {
        d.fetch(c, "[キー]=?", &[json!(key)], None)?.into_iter().next()
    };
    let Some(row) = row else { return Err(Fail::Value("指定のデータソースが見つかりません。".into())) };
    d.update(c, &row["ソースID"], &Map::from_iter([("有効".to_string(), json!(0))]), uid)?;
    Ok(if key.is_empty() { py_str_or_empty(&row["キー"]) } else { key })
}

fn save_post(ask: &Ask, endpoint: &str, by_id: bool, fail: &str, message: &str) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write_in(BLUEPRINT, endpoint, &uid, |c| {
        let id = match (by_id, blank(x.get("id"))) {
            (false, _) => None,
            (_, true) => return Err(Fail::Value("更新対象IDがありません。".into())),
            _ => Some(int_of(&x["id"]).map_err(Fail::Value)?),
        };
        tx(c, || save_source(c, &x, &uid, id))
            .map(|(id, key, made)| json!({"ok": true, "id": id, "key": key, "registered": made, "updated_by": uid, "message": message}))
    });
    reply(r, fail)
}

/// `POST /api/data-source-master`（登録。キーが在れば更新）。
pub fn source_post(ask: &Ask) -> Reply {
    let m = "保存しました。読み込み先の切り替えはサーバー再起動後に反映されます。";
    save_post(ask, "path_config.data_source_master_save", false, "データソース保存失敗", m)
}

/// `POST /api/data-source-master/update`（番号で指すので、キーそのものを付け替えられる）。
pub fn source_update_post(ask: &Ask) -> Reply {
    let m = "保存しました。キー・表示名・読み込み先の変更はサーバー再起動後に反映されます。";
    save_post(ask, "path_config.data_source_master_update", true, "データソース更新失敗", m)
}

/// `POST /api/data-source-master/delete`。
pub fn source_delete_post(ask: &Ask) -> Reply {
    let x = match body_of(ask) {
        Ok(x) => x,
        Err(r) => return r,
    };
    let uid = user_id(&x);
    let r = write_in(BLUEPRINT, "path_config.data_source_master_delete", &uid, |c| {
        tx(c, || disable_source(c, &x, &uid)).map(
            |key| json!({"ok": true, "key": key, "updated_by": uid, "message": "無効にしました。一覧から消えるのはサーバー再起動後です。"}),
        )
    });
    reply(r, "データソース削除失敗")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().expect("本文").clone()
    }

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        c
    }

    /// 読む側の一覧へ入れ忘れると、保存はできるのに画面の欄が空のまま（「保存されていない」と読まれる・§9.258）。
    #[test]
    fn 保存できる設定は全部_画面へ返る() {
        let missing: Vec<&str> = keys().filter(|k| !crate::path_config_read::is_shown(k)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn 役割の列が無い前の版の表でも_仕掛が決まる() {
        const OLD: &str = "CREATE TABLE [データソースマスタ] ([ソースID] INTEGER PRIMARY KEY AUTOINCREMENT, [キー] TEXT, [表示名] TEXT, [表示順] INTEGER, [有効] INTEGER)";
        let work = |rows: &[(&str, i64)]| {
            let c = conn();
            c.execute(OLD, []).unwrap();
            for (k, o) in rows {
                c.execute("INSERT INTO [データソースマスタ] ([キー],[表示順],[有効]) VALUES (?1,?2,-1)", params![k, o]).unwrap();
            }
            ensure(&c).unwrap();
            ensure(&c).unwrap(); // 2度目は何も変えない
            (holder(&c, PURPOSE_WORK, None).unwrap(), holder(&c, datasource::PURPOSE_QUALITY, None).unwrap())
        };
        assert_eq!(work(&[("SIKALOTNOW", 20), ("SIKALOTDEF", 10)]), ("SIKALOTNOW".into(), "SIKALOTDEF".into()));
        assert_eq!(work(&[("B", 20), ("A", 10)]), ("A".into(), String::new()), "表示順の先頭を仕掛とみなす");
    }

    #[test]
    fn 途中で断ったら_1つも書かない() {
        let c = conn();
        save_settings(&c, &obj(json!({"cleanup_keep_days": "9"})), "u").unwrap();
        let e = save_settings(&c, &obj(json!({"cleanup_keep_days": "3", "sikalot_source": "x", "schedule_owner_port": "80"})), "u")
            .unwrap_err();
        assert!(e.to_string().contains("参照データの取得元") && e.to_string().contains("1025以上"), "断りは全部まとめて言う: {e}");
        let v: String =
            c.query_row("SELECT [設定値] FROM [パス設定マスタ] WHERE [設定キー]='cleanup_keep_days'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "9");
    }
}
