//! 専用の画面を持たないマスタを、マスタ管理の階層の中で見て直す（§9.249・§9.255・§9.778）。
//!
//! 固定すること: 専用タブの対応表が指す先は実在する（無いタブを指すと、その表はどこからも開けない）／移行済みの表は、測定画面を開いても
//! 作り直されない（利用者の報告「旧マスタは無ければ表示しない形にしたいです」）／触るのはマスタだけ／書けるのは自分の列だけ（主キー・
//! 監査列・知らない列は送っても効かない）で、送らない列は残る／消せる表は移行済みの物だけ／書けるのは編集モードだけ。

use crate::app::{url, App};
use crate::kit::{read, rx, Net, Temp};
use serde_json::{json, Value};
use wavelog_core::master_tables::{COVERED_BY, EDITED_FROM, RETIRED, SHORT_LABELS};

const HEAD: &str = "/api/master-table/";

fn door(table: &str, tail: &str) -> String {
    let coded = url("", &[("", table)]);
    format!("{HEAD}{}{tail}", coded.trim_start_matches("?="))
}

fn find(list: &Value, key: &str, value: &Value) -> Value {
    list.as_array().into_iter().flatten().find(|x| x[key] == *value).cloned().unwrap_or(Value::Null)
}

pub fn run(t: &mut Net) {
    lists(t);
    let dir = Temp::new("rawmaster");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    retired(t, &mut a);
    a.master()
        .execute_batch(
            "CREATE TABLE [網の表] ([ID] INTEGER PRIMARY KEY AUTOINCREMENT,[名前] TEXT NOT NULL,[数] INTEGER,[内容] TEXT,\
             [登録者ID] TEXT,[更新者ID] TEXT,[登録日時] DATETIME,[更新日時] DATETIME); \
             INSERT INTO [網の表] ([名前],[数],[内容]) VALUES ('もとの行',1,'あ'); \
             CREATE TABLE [網の鍵] ([設定キー] TEXT PRIMARY KEY,[設定値] TEXT);",
        )
        .expect("網の表");
    shape(t, &mut a);
    rows(t, &mut a);
    refused(t, &mut a);
}

/// 表の扱いを決める定数。
fn lists(t: &mut Net) {
    let js = read("static/js/master/master-defs.js");
    let hits = rx(r"\bkey:'([A-Za-z]\w*)'").all(&js);
    let tabs: Vec<&str> = hits.iter().map(|h| h.g(1)).collect();
    let lack: Vec<String> = COVERED_BY.iter().filter(|(_, tab)| !tabs.contains(tab)).map(|(n, tab)| format!("{n} → {tab}")).collect();
    t.none("対応表が指す専用タブは、どれも実在する", &lack, 5);
    let twice: Vec<String> = COVERED_BY.iter().filter(|(n, _)| RETIRED.iter().chain(EDITED_FROM).any(|(m, _)| m == n)).map(|x| x.0.into()).collect();
    t.none("専用タブのある表は、移行済み・別の画面の表と重ならない", &twice, 5);
    let long: Vec<String> = SHORT_LABELS.iter().filter(|(_, s)| s.chars().count() > 10).map(|x| x.1.into()).collect();
    t.none("左の一覧の呼び名は10字まで", &long, 5);
    let src = read("desktop/core/src/master_tables.rs");
    let product = src.split("#[cfg(test)]").next().unwrap_or("");
    let other: Vec<String> = ["source_path", "plan_prep", "work_dir", "schedule_"].iter().filter(|w| product.contains(**w)).map(|w| w.to_string()).collect();
    t.none("マスタのほかの DB へ向いた口が無い", &other, 5);
}

/// 移行済みの表。
fn retired(t: &mut Net, a: &mut App) {
    let names = |a: &App| -> Vec<&str> {
        let c = a.master();
        let has = |n: &str| wavelog_core::master::has_table(&c, n).expect("表の一覧");
        RETIRED.iter().map(|x| x.0).filter(|n| has(n)).collect()
    };
    let ctx = a.get("/api/measurement/context?lot=&equipment=");
    let types = ctx["burr_types"].as_array().map_or(0, Vec::len);
    t.rec("測定画面を開いても、移行済みの表は作られない（既定の選択肢は出る）", names(a).is_empty() && types >= 2, format!("{:?} {types}件", names(a)));
    let old = RETIRED[0].0;
    a.master().execute_batch(&format!("CREATE TABLE [{old}] ([ID] INTEGER PRIMARY KEY,[名前] TEXT);")).expect("前の版の表");
    let seen = |a: &mut App| find(&a.get(&format!("{HEAD}catalog"))["tables"], "table", &json!(old));
    let (was, (code, _)) = (seen(a), a.post(&door(old, "/drop"), json!({})));
    t.rec("前の版の表は一覧に「移行済み」と出て、表ごと消せる（消えたら出ない）", was["kind"] == "retired" && code == 200 && seen(a).is_null(), was["kind"].to_string());
}

/// 一覧が返す、表の作り。
fn shape(t: &mut Net, a: &mut App) {
    let cat = a.get(&format!("{HEAD}catalog"));
    let one = find(&cat["tables"], "table", &json!("網の表"));
    t.rec("知らない表も一覧に出る（ここで直せる・件数つき）", one["kind"] == "here" && one["rows"] == 1, format!("{} {}", one["kind"], one["rows"]));
    let marked = |table: &Value, k: &str| -> Vec<String> {
        let cols = table["schema"].as_array().into_iter().flatten();
        cols.filter(|c| c[k] == true).map(|c| c["name"].as_str().unwrap_or("").to_string()).collect()
    };
    let audit = ["登録者ID", "更新者ID", "登録日時", "更新日時"];
    let ok = marked(&one, "audit") == audit && marked(&one, "pk") == ["ID"] && marked(&one, "auto") == [&["ID"], &audit[..]].concat();
    t.rec("監査列・主キー・サーバーが埋める列の印が付く", ok, format!("{:?}", marked(&one, "auto")));
    let keyed = find(&cat["tables"], "table", &json!("網の鍵"));
    t.rec("利用者が決める鍵は「サーバーが埋める列」に数えない（数えると1行も足せない）", marked(&keyed, "auto").is_empty() && marked(&keyed, "pk") == ["設定キー"], "");
}

/// 足す・直す・消す。
fn rows(t: &mut Net, a: &mut App) {
    let list = |a: &mut App, table: &str| a.get(&door(table, ""))["items"].clone();
    let first = list(a, "網の表");
    t.rec("中身を行の番号つきで返す", first[0]["id"] == 1 && first[0]["名前"] == "もとの行", first[0].to_string());
    let body = json!({"名前": "足した行", "数": 5, "内容": "い", "ID": 999, "更新者ID": "なりすまし", "知らない列": "x", "user_id": "tester"});
    let (code, j) = a.post(&door("網の表", ""), body);
    let id = j["id"].clone();
    let row = find(&list(a, "網の表"), "id", &id);
    t.rec("足せる。主キーと監査列はサーバーが決める", code == 200 && row["ID"] == id && id != 999 && row["更新者ID"] == "tester", row.to_string());
    t.rec("登録日時・更新日時が入る", row["登録日時"].is_string() && row["更新日時"].is_string(), "");
    let (code, _) = a.post(&door("網の表", "/update"), json!({"id": id, "名前": "直した行"}));
    let row = find(&list(a, "網の表"), "id", &id);
    t.rec("直せる。送っていない列は残る", code == 200 && row["名前"] == "直した行" && row["内容"] == "い" && row["数"] == 5, row.to_string());
    let (code, _) = a.post(&door("網の表", "/delete"), json!({"id": id}));
    let (again, j) = a.post(&door("網の表", "/delete"), json!({"id": id}));
    let left = list(a, "網の表").as_array().map_or(0, Vec::len);
    t.rec("消せる。もう無い行は 404 で理由を言う", code == 200 && again == 404 && j["error"].is_string() && left == 1, j.to_string());
    let (code, _) = a.post(&door("網の鍵", ""), json!({"設定キー": "k1", "設定値": "v1"}));
    let row = list(a, "網の鍵")[0].clone();
    t.rec("利用者が決める鍵を送って1行足せる", code == 200 && row["設定キー"] == "k1" && row["設定値"] == "v1", row.to_string());
}

/// 断る。
fn refused(t: &mut Net, a: &mut App) {
    let why = |r: (i64, Value)| (r.0, r.1["error"].as_str().unwrap_or("").to_string());
    let (code, no) = why(a.call("GET", &door("sqlite_master", ""), Value::Null));
    t.rec("SQLite の中の表は扱わない", code == 400 && !no.is_empty(), no);
    let (code, no) = why(a.call("GET", &door("存在しない表", ""), Value::Null));
    t.rec("無い表は名指しで断る", code == 400 && no.contains("存在しない表"), no);
    // 数の列へ字（§9.899）。前は字のまま入り、その表を読む画面がつまずいた
    let (code, no) = why(a.post(&door("網の表", ""), json!({"名前": "字の数", "数": "二十"})));
    let rows = a.get(&door("網の表", ""))["items"].as_array().map_or(0, Vec::len);
    t.rec("数の列へ数でない字を足さない（列の名前と打った字を言う）", code == 400 && no.contains("「数」") && no.contains("二十") && rows == 1, no);
    let (code, no) = why(a.post(&door("網の表", "/update"), json!({"id": 1, "数": "1,5"})));
    t.rec("直すときも同じ", code == 400 && no.contains("1,5"), no);
    let (code, _) = a.post(&door("網の表", "/update"), json!({"id": 1, "数": "7"}));
    let row = a.get(&door("網の表", ""))["items"][0].clone();
    t.rec("数の形の字は、数として入る", code == 200 && row["数"] == 7, row.to_string());
    let (code, no) = why(a.post(&door("網の表", "/drop"), json!({})));
    let still = a.get(&door("網の表", ""))["items"].as_array().map_or(0, Vec::len);
    t.rec("移行済みでない表は、表ごとは消せない", code == 400 && still == 1, no);
    a.mode("view");
    let (code, _) = a.post(&door("網の表", ""), json!({"名前": "だめな行"}));
    let still = a.get(&door("網の表", ""))["items"].as_array().map_or(0, Vec::len);
    t.rec("閲覧モードでは書けない（見ることはできる）", code == 403 && still == 1, code.to_string());
}
