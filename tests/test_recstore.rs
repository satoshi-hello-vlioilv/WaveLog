//! 測定記録（`Web測定バックアップ`）の書き手（§9.776・口も Rust は§9.811）。
//!
//! 画面の口から保存・入れ直し・削除をして、残った行を確かめる。守ること: 入れ直しても「始めた人・端末・日時」が残る（画面が送れば
//! そちらが勝つ）／更新者は常にこの端末／前の版が作った表には列を足し、残っていた行は変えない／必須が足りない・権限が無いときは断る／
//! 大きな日本語の本文が欠けない。どのファイルへ書くか（設備ごと・付け替え・手元への落とし）は `test_recsplit` が見る。

use crate::app::App;
use crate::kit::{head, Net, Temp};
use crate::records::{rows, seed};
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PC: &str = "RS-PC";

/// 記録 `id` の、見たい列だけ。
fn pick(all: &[BTreeMap<String, Value>], id: &str, columns: &[&str]) -> Vec<Value> {
    let row = all.iter().find(|r| r["記録ID"] == id);
    columns.iter().map(|c| row.map_or(Value::Null, |r| r[*c].clone())).collect()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("recstore");
    let file = dir.at("pc/db/records.sqlite3");
    seed(&file, "old", "LS1", "完了"); // 監査の列がまだ無い、前の版の表
    let was = rows(&file)[0].clone();
    let mut a = App::new(dir.at("pc"), &[("pc_name", PC)]);
    a.mode("edit");
    let save = |a: &mut App, more: Value| {
        let mut x = json!({"id": "a", "equipment": "LS4", "lotNo": "L1", "status": "編集中", "codec": "delimiter-v1", "payload": "p1", "user_id": "u1"});
        x.as_object_mut().expect("記録").extend(more.as_object().expect("足す物").clone());
        x.as_object_mut().expect("記録").retain(|_, v| !v.is_null());
        a.post("/api/measurement/backup", x).0
    };
    let started = ["登録者ID", "登録端末名", "登録日時"];
    let who = ["更新者ID", "更新端末名"];

    let code = save(&mut a, json!({"created_by": "starter", "created_pc": "PC-S", "created_at": "2026-01-01 00:00:00", "updated_at_iso": "2026-01-01T00:00:00Z"}));
    let all = rows(&file);
    let old = &all[1];
    let kept = was.iter().all(|(k, v)| old[k] == *v) && old["更新者ID"].is_null();
    t.rec("前の版の表へ書くと列を足し、残っていた行は変えない", code == 200 && kept, format!("{old:?}"));
    let got = pick(&all, "a", &["設備", "ロット番号", "状態", "圧縮形式", "ペイロード", "更新時刻ISO"]);
    t.rec("送った中身がそのまま入る", got == ["LS4", "L1", "編集中", "delimiter-v1", "p1", "2026-01-01T00:00:00Z"], format!("{got:?}"));
    t.rec("始めた人・端末・日時は、画面が送った値", pick(&all, "a", &started) == ["starter", "PC-S", "2026-01-01 00:00:00"], "");
    t.rec("更新者はこの端末", pick(&all, "a", &who) == ["u1", PC], format!("{:?}", pick(&all, "a", &who)));

    save(&mut a, json!({"payload": "p2", "created_by": "", "created_pc": "", "created_at": "", "user_id": "u2"}));
    let all = rows(&file);
    let same = pick(&all, "a", &started) == ["starter", "PC-S", "2026-01-01 00:00:00"] && pick(&all, "a", &["ペイロード", "更新者ID"]) == ["p2", "u2"];
    t.rec("入れ直し: 始めた人を送らなくても前の値が残り、更新者だけが変わる", same && all.len() == 2, "");
    save(&mut a, json!({"payload": "p4", "created_by": "   ", "created_pc": "  "}));
    t.rec("空白だけの始めた人は、無いものとして扱う", pick(&rows(&file), "a", &started)[0] == "starter", "");
    save(&mut a, json!({"payload": "p3", "created_by": "other", "created_pc": "PC-O", "created_at": "2026-02-02 00:00:00"}));
    let got = pick(&rows(&file), "a", &started);
    t.rec("入れ直し: 画面が別の始めた人を送れば、それが勝つ", got == ["other", "PC-O", "2026-02-02 00:00:00"], format!("{got:?}"));

    save(&mut a, json!({"id": "b"}));
    let got = pick(&rows(&file), "b", &started[..2]);
    t.rec("最初の保存: 始めた人を送らなければ、この端末", got == ["u1", PC], format!("{got:?}"));
    save(&mut a, json!({"id": "c", "inspectionNo": "I1", "castingNo": "C1", "status": "完了", "codec": "x"}));
    let got = pick(&rows(&file), "c", &["検査番号", "鋳造番号", "状態", "圧縮形式"]);
    t.rec("検査番号・鋳造番号・状態・形式を送れる", got == ["I1", "C1", "完了", "x"], format!("{got:?}"));
    save(&mut a, json!({"id": "d", "updated_at_iso": "y".repeat(60)}));
    t.rec("更新時刻は40字で切る", pick(&rows(&file), "d", &["更新時刻ISO"]) == ["y".repeat(40)], "");
    save(&mut a, json!({"id": "e", "status": null, "codec": null}));
    t.rec("状態と形式を送らなければ、編集中・delimiter-v1", pick(&rows(&file), "e", &["状態", "圧縮形式"]) == ["編集中", "delimiter-v1"], "");
    let big = "汚れ位置・発見設備".repeat(17_000);
    save(&mut a, json!({"id": "f", "payload": big}));
    t.rec("大きな日本語の本文（約460KB）が欠けない", pick(&rows(&file), "f", &["ペイロード"]) == [big.as_str()], "");

    let (code, j) = a.post("/api/measurement/backup/delete", json!({"ids": ["a", "zz"]}));
    let left: Vec<String> = rows(&file).iter().map(|r| r["記録ID"].as_str().unwrap_or("").into()).collect();
    t.rec("削除: 渡した記録IDだけ消え、無いIDは数えない", code == 200 && j["deleted"] == 1 && left == ["b", "c", "d", "e", "f", "old"], left.join(" "));
    let one = a.post("/api/measurement/backup/delete", json!({"id": "b"})).1;
    t.rec("削除: 1件だけ`id`でも消せる", one["deleted"] == 1, one.to_string());

    // 消した跡（§9.878）: 写しを持つほかの PC が「届いていない」と読んで送り直さないための印
    let marks = |a: &mut App| {
        let mut v = a.get("/api/measurement/backup/summary")["deleted"].as_array().cloned().unwrap_or_default();
        v.sort_by_key(|d| d["id"].to_string());
        v
    };
    let ids = |v: &[Value]| v.iter().map(|d| d["id"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join(" ");
    let m = marks(&mut a);
    let first = m.first().cloned().unwrap_or_default();
    t.rec("消した記録は、一覧の答えの`deleted`で名乗る（無かった記録IDは入らない）", ids(&m) == "a b", ids(&m));
    t.rec("誰がどの端末で・どの版を消したかを言い、中身は運ばない", first["pc"] == PC && first["at"] != "" && first["sharedOnly"] == false && first.get("payload").is_none(), first.to_string());
    let one = a.get("/api/measurement/backup/get?id=a");
    t.rec("1件を引いても、消した跡が付く", one["item"].is_null() && one["deleted"][0]["id"] == "a", one.to_string());
    save(&mut a, json!({"id": "g", "updated_at_iso": "2026-03-01T00:00:00Z"}));
    let late = a.post("/api/measurement/backup/delete", json!({"ids": ["g"], "notAfter": "2026-02-01T00:00:00Z"})).1;
    t.rec("後からの消し直しで残した新しい記録に、跡を付けない", late["deleted"] == 0 && ids(&marks(&mut a)) == "a b", late.to_string());
    a.post("/api/measurement/backup/delete", json!({"ids": ["g"], "sharedOnly": true}));
    let m = marks(&mut a);
    let g = m.last().cloned().unwrap_or_default();
    t.rec("共有からだけ外した記録は、そう名乗る", g["id"] == "g" && g["sharedOnly"] == true && g["record_updated_at"] == "2026-03-01T00:00:00Z", g.to_string());
    save(&mut a, json!({"id": "g"}));
    t.rec("同じ記録を保存し直したら、跡は消える", ids(&marks(&mut a)) == "a b", ids(&marks(&mut a)));
    a.post("/api/measurement/backup/delete", json!({"ids": ["g"]}));

    for (miss, x) in [
        ("id,lotNo,payload", json!({})),
        ("payload", json!({"id": "x", "lotNo": "L"})),
        ("id", json!({"id": "  ", "lotNo": "L", "payload": "p"})),
    ] {
        let got = a.post("/api/measurement/backup", x);
        t.rec(&format!("必須が足りないと400で名指しする（{miss}）"), got == (400, json!({"error": format!("必須項目不足: {miss}")})), head(&got.1.to_string(), 200));
    }

    let was = rows(&file);
    let drop = |a: &mut App| a.post("/api/measurement/backup/delete", json!({"id": "c"})).0;
    a.mode("view");
    let codes = [save(&mut a, json!({"id": "v"})), drop(&mut a)];
    t.rec("閲覧モードでは保存も削除も断る（何も変わらない）", codes == [403, 403] && rows(&file) == was, format!("{codes:?}"));
    a.mode("schedule");
    let codes = [save(&mut a, json!({"id": "v"})), drop(&mut a)];
    t.rec("スケジュールモードでは保存は断り、削除はできる", codes == [403, 200], format!("{codes:?}"));
}
