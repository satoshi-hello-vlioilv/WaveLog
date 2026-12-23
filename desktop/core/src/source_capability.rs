//! データソース1件が「この設定で何ができるか」（§9.163・§9.805。前は `backend/source_capability.py`）。**判定はここの1か所**。
//!
//! 役割を選んだだけでは、測定を開ける・予定へ入れられる・品質として結合できるかは決まらない（行にロット番号や設備名の列が
//! 無ければ、画面はその機能を出さない）。そこで実際にファイルを開いて確かめ、**できないときは必ず理由**を返す。読むだけ。
//! 共有が不調でも失敗にせず「確かめられなかった」と答える（マスタの画面ごと開けなくしない）。

use crate::datasource::{Dbs, Source, PURPOSE_QUALITY, PURPOSE_SCHEDULE, PURPOSE_WORK};
use crate::mirror_service::app_log;
use crate::mirror_state::Level;
use crate::query_join::{aliases_of, find_column};
use crate::tables::{self, norm_name};
use serde_json::{json, Map, Value};
use std::path::Path;

/// 分割（条割）は別名表でなく列名の接頭辞で見る（`static/js/measure/lot-split.js` と同じ）。
const SPLIT_PREFIXES: [&str; 6] = ["親子管理_子カード", "親子管理_子ｶｰﾄﾞ", "KOCARD", "コンマ5本分割_切断巾", "ｺﾝﾏ5本分割_切断巾", "K05W"];
/// 品質データの結合に要る3つのキーと、画面での呼び名。
const JOIN_KEYS: [(&str, &str); 3] = [("lotNo", "ロット番号"), ("castingNo", "鋳造番号"), ("mfgMaterial", "製造材質")];
/// 共有の予定のファイルの目印。
const PLAN_TABLE: &str = "作業予定";

fn feature(ok: bool, note: impl Into<String>, detail: impl Into<String>) -> Value {
    json!({"ok": ok, "note": note.into(), "detail": detail.into()})
}

fn no(note: impl Into<String>) -> Value {
    feature(false, note, "")
}

fn all(keys: &[&str], note: &str) -> Value {
    Value::Object(keys.iter().map(|k| ((*k).to_string(), no(note))).collect())
}

fn answer(key: &str, table: &str, columns: usize, error: &str, features: Value) -> Value {
    json!({"key": key, "table": table, "columnCount": columns, "error": error, "features": features})
}

/// 開いた結果（表の名前・その表の列・全部の表）。`note` は「開けたが表が無い」のとき。
struct Opened {
    table: String,
    columns: Vec<String>,
    names: Vec<String>,
    note: &'static str,
}

/// 実際に開いて、既定の表（無ければ先頭）の列を読む。**開く前に存在を確かめない**。
fn open(path: &Path, preferred: &str) -> Result<Opened, tables::Fail> {
    let c = tables::open_ro(path)?;
    let names = tables::table_names(&c)?;
    let Some(table) = names.iter().find(|n| *n == preferred).or(names.first()).cloned() else {
        return Ok(Opened {
            table: String::new(), columns: vec![], names, note: "ファイルは開けましたが、表が1つもありません。"
        });
    };
    let columns = tables::column_names(&c, &table)?;
    Ok(Opened { table, columns, names, note: "" })
}

/// 品質データ側で3つのキーの列が全部そろう表（既定の表を先に見る＝結合と同じ選び方）。無ければ足りない列。
fn quality_table(path: &Path, preferred: &str, names: &[String]) -> Result<Result<String, Vec<String>>, tables::Fail> {
    let c = tables::open_ro(path)?;
    let first = names.iter().filter(|n| *n == preferred);
    let mut lacking: Option<Vec<String>> = None;
    for t in first.chain(names.iter().filter(|n| *n != preferred)) {
        let Ok(columns) = tables::column_names(&c, t) else { continue }; // 読めない表は候補から外す
        let missing: Vec<String> =
            JOIN_KEYS.iter().filter(|(k, _)| find_column(&columns, aliases_of(k)).is_none()).map(|(_, w)| (*w).to_string()).collect();
        if missing.is_empty() {
            return Ok(Ok(t.clone()));
        }
        lacking.get_or_insert(missing);
    }
    Ok(Err(lacking.unwrap_or_else(|| JOIN_KEYS.iter().map(|(_, w)| (*w).to_string()).collect())))
}

/// 設備ごとのファイル（§9.595）: フォルダを一覧するだけで、ファイルは開かない。使い道は完了突合の相手だけ。
fn of_folder(s: &Source, folder: &Path) -> Value {
    let mut names: Vec<String> = tables::scan_pattern_folder(folder, &s.file_pattern).into_iter().map(|(_, equip, _)| equip).collect();
    names.sort();
    let error = match std::fs::read_dir(folder) {
        Err(e) => format!("フォルダ「{}」を一覧できません（{e}）", folder.display()),
        Ok(_) if names.is_empty() => format!("フォルダ「{}」に、型「{}」に合うファイルがありません。", folder.display(), s.file_pattern),
        Ok(_) => String::new(),
    };
    let finish = if names.is_empty() {
        no("型に合うファイルが無いので、まだ突き合わせられません。")
    } else {
        feature(true, format!("完了突合の相手に使えます（設備ごとに{}ファイル。顔ぶれは②の札）。", names.len()), "")
    };
    // 一覧として使えないことは1行で言う（測定・予定・結合も一覧が前提なので、同じ理由を並べない）
    let list = no("設備ごとのファイルなので、1つの一覧としては使えません（測定・予定・品質の結合も）。");
    let mut out = answer(&s.key, "", 0, &error, json!({"list": list, "finish": finish}));
    out["pattern"] = json!(s.file_pattern);
    out["files"] = json!(names);
    out
}

/// どの役割に効いているか。下書きは行が名乗る役割、登録済みは実際に効いている役割。
struct Role {
    work: bool,
    quality: bool,
    schedule: bool,
}

/// まだ保存していない下書きを、そのパスで確かめる（§9.168）。
pub fn of_draft(s: &Source, path: &Path) -> Value {
    if !s.file_pattern.is_empty() && s.active {
        return of_folder(s, path);
    }
    let role = Role { work: s.purpose == PURPOSE_WORK, quality: s.purpose == PURPOSE_QUALITY, schedule: s.purpose == PURPOSE_SCHEDULE };
    judge(s, path, &s.preferred, &role)
}

/// 登録済みの1件（読む場所は一覧と同じ写し・`cfg()`）。
pub fn of_saved(d: &Dbs, s: &Source) -> Value {
    if !s.active {
        let mut f = all(&["measure", "plan", "quality"], "無効のため確かめていません。");
        f["list"] = no("無効にしているので一覧に出ません。");
        return answer(&s.key, "", 0, "このデータソースは「無効」です。一覧にも抽出対象にも出ません。", f);
    }
    let Some(e) = d.entry(&s.key) else {
        const E: &str = "この端末ではまだ読み込み先が決まっていません。読み込み先はサーバー起動時に1回だけ決まるため、登録・変更のあとはサーバーを再起動してください。";
        return answer(&s.key, "", 0, E, all(&["list", "measure", "plan", "quality", "schedule"], "再起動するまで確かめられません。"));
    };
    if !s.file_pattern.is_empty() {
        return of_folder(s, Path::new(e["path"].as_str().unwrap_or("")));
    }
    let on = |purpose: &str| d.purpose_key(purpose) == Some(s.key.as_str());
    let role = Role { work: on(PURPOSE_WORK), quality: on(PURPOSE_QUALITY), schedule: on(PURPOSE_SCHEDULE) };
    match tables::cfg(&s.key) {
        Ok(cf) => judge(s, &cf.path, &cf.preferred, &role),
        Err(f) => unread(s, &f.msg),
    }
}

fn unread(s: &Source, why: &str) -> Value {
    app_log(Level::Warning, &format!("データソース「{}」の内容を確かめられませんでした: {why}", s.key));
    let f = all(&["list", "measure", "plan", "quality"], "読み込み先を確かめられなかったので分かりません。");
    answer(&s.key, "", 0, &format!("読み込み先を確かめられませんでした: {why}"), f)
}

fn judge(s: &Source, path: &Path, preferred: &str, role: &Role) -> Value {
    let o = match open(path, preferred) {
        Ok(o) => o,
        Err(f) => return unread(s, &f.msg),
    };
    let label = if s.label.is_empty() { &s.key } else { &s.label };
    let col = |k: &str| find_column(&o.columns, aliases_of(k));
    let (lot, equip) = (col("lotNo"), col("equipment"));
    let words = |k: &str| aliases_of(k).join("／");

    let list = if o.note.is_empty() {
        feature(true, format!("左メニュー「{label}」から開けます。"), format!("表「{}」の{}列を出します。", o.table, o.columns.len()))
    } else {
        no(o.note)
    };
    let measure = match (&lot, role.work) {
        (_, false) if s.purpose == PURPOSE_WORK => {
            no(format!("役割「{PURPOSE_WORK}」は別のデータソースに付いています（役割は1件だけです）。"))
        }
        (_, false) => no(format!("役割が「{PURPOSE_WORK}」ではありません。測定を開けるのは役割「{PURPOSE_WORK}」の1件だけです。")),
        (None, _) => {
            no(format!("ロット番号の列が見つかりません（探した名前: {}）。測定はロット番号を鍵にするため開けません。", words("lotNo")))
        }
        (Some(lot), _) => feature(
            true,
            format!("「{lot}」をロット番号として測定を開きます。"),
            if has_split(&o.columns) {
                "条割（分割）も出ます。"
            } else {
                "分割の列（親子管理_子カード／コンマ5本分割_切断巾）が無いので、条割は出ません。"
            },
        ),
    };
    let plan = match (&equip, &lot) {
        _ if !role.work => no(format!("役割「{PURPOSE_WORK}」のデータソースだけが予定へ投入できます。")),
        (None, _) => {
            no(format!("設備名の列が見つかりません（探した名前: {}）。どの設備の予定にするかを行から決められません。", words("equipment")))
        }
        (_, None) => no("ロット番号の列が見つかりません。予定の題名と実績の突き合わせに使うため必要です。"),
        (Some(equip), _) => feature(
            true,
            format!("スケジュールモードで「{equip}」の予定へ投入できます。"),
            col("residualCourse").map_or_else(
                || "残仕掛設備ｺｰｽの列が無いので、作業可否はすべて「?」のままになります。".to_string(),
                |r| format!("作業可否は「{r}」で判定します。"),
            ),
        ),
    };
    let quality = if role.quality {
        match quality_table(path, preferred, &o.names) {
            Ok(Ok(t)) => feature(
                true,
                format!("表「{t}」を、ロット番号・鋳造番号・製造材質で仕掛の一覧へ結合します。"),
                "これは既定の結合です。別のキー・別の相手で結合したいときはマスタ管理 > クエリ結合で登録します（役割が無いデータソースも相手にできます）。",
            ),
            Ok(Err(missing)) => no(format!("突合キーの列がすべて揃った表がありません（足りない列: {}）。", missing.join("・"))),
            Err(f) => no(format!("突合キーの列がすべて揃った表がありません（足りない列: 確かめられませんでした（{}））。", f.msg)),
        }
    } else {
        no("役割が「品質」ではありません。結合できるのは役割「品質」の1件だけです。")
    };
    let schedule = if !role.schedule {
        no(format!("役割が「{PURPOSE_SCHEDULE}」ではありません。予定の本体にできるのは1件だけです。"))
    } else if !o.note.is_empty() {
        no(o.note)
    } else if !o.names.iter().any(|n| n == PLAN_TABLE) {
        no(format!(
            "表「{PLAN_TABLE}」がありません（見つかった表: {}）。共有スケジュールDBを指しているか確かめてください。",
            o.names.join("・")
        ))
    } else {
        feature(
            true,
            format!("このファイルを共有スケジュール（{PLAN_TABLE}）として読み書きします。"),
            "共通設定の「共有スケジュールの置き場」を入れてある端末では、そちらが優先されます。",
        )
    };
    let mut features = Map::new();
    for (k, v) in [("list", list), ("measure", measure), ("plan", plan), ("quality", quality), ("schedule", schedule)] {
        features.insert(k.into(), v);
    }
    answer(&s.key, &o.table, o.columns.len(), o.note, Value::Object(features))
}

fn has_split(columns: &[String]) -> bool {
    let heads = SPLIT_PREFIXES.map(norm_name);
    columns.iter().map(|c| norm_name(c)).any(|c| heads.iter().any(|h| c.starts_with(h.as_str())))
}

/// 別名の表は1つ（結合・ロットの見分け方と同じ `lot_identity::FEATURE_ALIASES`）。ここで使う鍵が全部そこに在ることを確かめる。
#[cfg(test)]
mod tests {
    use crate::lot_identity::FEATURE_ALIASES;

    #[test]
    fn 使う別名は全部_表に在る() {
        for k in ["lotNo", "castingNo", "mfgMaterial", "equipment", "residualCourse"] {
            assert!(FEATURE_ALIASES.iter().any(|(n, a)| *n == k && !a.is_empty()), "{k}");
        }
    }
}
