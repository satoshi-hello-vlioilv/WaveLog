//! 測定データは設備ごとに1ファイル（§9.258・書くのも読むのも Rust・§9.811）。
//!
//! 共有スペースを正とする運用では、壊れる条件は実質ひとつ——**同じファイルを2台の PC が変えること**（クラウド同期には本物のファイル
//! ロックが無い）。測定端末は1設備に1台なので、設備ごとのファイルへ分けると、その条件が**構造として**消える。固定すること: 置き場が
//! 未設定なら今までどおり手元の1本／設備が違えば別のファイル・綴りのゆれは同じファイル・使えない字を落としても衝突しない／旧い置き場も
//! 一緒に見る／付け替えると前のファイルから消え、2か所に在っても1件だけ出る／消すのは持っているファイルだけ／置き場へ届かなくても
//! 測定は止まらない（手元へ保存し、読める）。

use crate::app::App;
use crate::kit::{head, Net, Temp};
use crate::records::{held, ids, seed};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn save(a: &mut App, id: &str, equipment: &str, payload: &str) -> PathBuf {
    let x = json!({"id": id, "lotNo": format!("L-{id}"), "equipment": equipment, "payload": payload});
    let (code, j) = a.post("/api/measurement/backup", x);
    assert!(code == 200 && j["ok"] == true, "保存できない: {code} {j}");
    PathBuf::from(j["meas_path"].as_str().expect("書いた先"))
}

fn delete(a: &mut App, body: Value) -> (i64, Value) {
    a.post("/api/measurement/backup/delete", body)
}

fn listed(a: &mut App) -> Vec<String> {
    ids(&a.get("/api/measurement/backup/summary"))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("recsplit");
    let mut a = App::new(dir.at("pc"), &[]);
    a.mode("edit");
    let local = a.at("db/records.sqlite3");
    let at = save(&mut a, "OLD-1", "LS4", "x");
    t.rec("未設定なら手元の1本へ書く", at == local && held(&local) == ["OLD-1"], at.display().to_string());

    // 設備ごとに分かれる／ゆれは同じ
    let share = dir.at("share");
    std::fs::create_dir_all(&share).expect("共有");
    a.conf("records_share_dir", Some(&share.to_string_lossy()));
    a.restart();
    a.mode("edit");
    t.rec("まだ1件も分けていなくても、手元の記録が見える", listed(&mut a) == ["OLD-1"], "");
    let p4 = save(&mut a, "NEW-4", "LS4", "x");
    t.rec("置き場の下は<設備>/records.sqlite3", p4 == share.join("LS4/records.sqlite3"), p4.display().to_string());
    t.rec("作ったばかりの設備のファイルの記録が、保存した直後の一覧に出る", listed(&mut a) == ["NEW-4", "OLD-1"], "");
    let p5 = save(&mut a, "NEW-5", "LS5", "x");
    t.rec("設備が違えば別のファイル（増えた設備もすぐ見える）", p5 != p4 && listed(&mut a) == ["NEW-4", "NEW-5", "OLD-1"], "");
    let same: BTreeSet<PathBuf> = ["LS4", "ＬＳ４", " ls4 "].iter().map(|eq| save(&mut a, "S", eq, "x")).collect();
    t.rec("全角/半角・大小文字のゆれは同じファイル", same == BTreeSet::from([p4.clone()]), format!("{same:?}"));
    let nobody = save(&mut a, "NOBODY", "", "x");
    t.rec("設備を名乗らない記録も捨てずに置き場を持つ", nobody.parent().is_some_and(|p| p.ends_with("_未設定")), "");
    let odd: BTreeSet<PathBuf> = ["A/B", "A:B", "A*B", "A?B"].iter().map(|eq| save(&mut a, &format!("B{eq}"), eq, "x")).collect();
    let inside = odd.iter().all(|p| p.ancestors().nth(2) == Some(&share));
    t.rec("使えない文字を落としても別の設備は別のファイル（置き場の外へ出ない）", odd.len() == 4 && inside, format!("{odd:?}"));
    t.rec("旧い置き場（手元の1本）の記録も消えない", listed(&mut a).contains(&"OLD-1".into()), "");

    // 付け替え・二重
    let moved = save(&mut a, "NEW-4", "LS5", "moved");
    let gone = !held(&p4).contains(&"NEW-4".into()) && held(&p5).contains(&"NEW-4".into());
    t.rec("設備を付け替えると、前の設備のファイルから消える", moved == p5 && gone, format!("{:?} {:?}", held(&p4), held(&p5)));
    let marks = a.get("/api/measurement/backup/summary")["deleted"].clone();
    t.rec("付け替えの片付けは「消した」跡にしない", marks == json!([]), marks.to_string());
    seed(&local, "NEW-4", "LS4", "完了"); // 振り分けの途中（元にも移した先にもある状態）
    let one = a.get("/api/measurement/backup/get?id=NEW-4")["item"]["payload"].clone();
    let count = listed(&mut a).iter().filter(|x| *x == "NEW-4").count();
    t.rec("同じ記録が2か所にあっても1件だけ、新しいほうが出る", count == 1 && one == "moved", one.to_string());

    // 持っているファイルだけを書く
    let shot = || -> Vec<(String, Vec<u8>, std::time::SystemTime)> {
        let files = std::fs::read_dir(&share).expect("共有").flatten().map(|d| d.path().join("records.sqlite3")).filter(|p| p.exists());
        let one = |p: PathBuf| (p.display().to_string(), std::fs::read(&p).expect("中身"), p.metadata().and_then(|m| m.modified()).expect("時刻"));
        files.map(one).collect()
    };
    let before = shot();
    let got = delete(&mut a, json!({"ids": ["NEW-4", "無い記録"]}));
    let both = got == (200, json!({"ok": true, "deleted": 2, "requested": 2})) && !listed(&mut a).contains(&"NEW-4".into());
    t.rec("消すと、在った2か所の両方から消える", both, format!("{got:?}"));
    let touched: Vec<String> = shot().into_iter().zip(before).filter(|(a, b)| a != b).map(|(a, _)| a.0).collect();
    t.rec("持っていない設備のファイルは1バイトも書かない", touched == [p5.display().to_string()], format!("{touched:?}"));
    let got = delete(&mut a, json!({"id": "無い記録"}));
    t.rec("どこにも無い記録IDは成功（0件）", got == (200, json!({"ok": true, "deleted": 0, "requested": 1})), format!("{got:?}"));
    let got = delete(&mut a, json!({"ids": [" ", null]}));
    t.rec("記録IDが無ければ断る", got == (400, json!({"error": "削除対象IDがありません。"})), format!("{got:?}"));

    // 消し切れたと言えないときは「成功」と言わない（§9.846）。消せる所からは消す
    let unsettled = |got: &(i64, Value)| got.0 == 503 && got.1["kind"] == "unsettled" && got.1["error"].as_str().is_some_and(|w| !w.is_empty());
    save(&mut a, "TWO", "LS4", "x");
    save(&mut a, "ELSE", "LS5", "x");
    let broken = share.join("LS9/records.sqlite3");
    std::fs::create_dir_all(broken.parent().expect("親")).expect("フォルダ");
    std::fs::write(&broken, "broken".repeat(2000)).expect("壊れたファイル");
    a.restart(); // 設備フォルダの一覧の覚えを捨てる
    a.mode("edit");
    let got = delete(&mut a, json!({"ids": ["TWO"]}));
    t.rec("在る所から消せた記録は、確かめられないファイルが他に在っても成功", got.0 == 200 && got.1["deleted"] == 1, format!("{got:?}"));
    let got = delete(&mut a, json!({"ids": ["どこにも見えない"]}));
    t.rec("確かめられないファイルが在り、どこにも見つからない記録は「消した」と言わない", unsettled(&got), head(&format!("{got:?}"), 300));
    std::fs::remove_dir_all(broken.parent().expect("親")).expect("片付け");
    seed(&p4, "ELSE", "LS4", "完了");
    let c = rusqlite::Connection::open(&p4).expect("開く");
    c.execute_batch("CREATE TRIGGER stop BEFORE DELETE ON [Web測定バックアップ] BEGIN SELECT RAISE(ABORT,'消せない'); END").expect("引き金");
    let got = delete(&mut a, json!({"ids": ["ELSE"]}));
    let rest = (held(&p4).contains(&"ELSE".into()), held(&p5).contains(&"ELSE".into()));
    t.rec("1つのファイルで消せなくても、残りのファイルからは消し、消し切れていないと言う", unsettled(&got) && rest == (true, false), format!("{rest:?} {}", head(&got.1.to_string(), 200)));
    c.execute_batch("DROP TRIGGER stop").expect("引き金を外す");
    drop(c);
    let away = dir.at("share-away");
    std::fs::rename(&share, &away).expect("置き場が見えなくなる");
    a.restart();
    a.mode("edit");
    let got = delete(&mut a, json!({"ids": ["ELSE"]}));
    std::fs::rename(&away, &share).expect("置き場が戻る");
    t.rec("置き場そのものが見えないときも「消した」と言わない", unsettled(&got) && held(&p4).contains(&"ELSE".into()), head(&format!("{got:?}"), 300));

    // 後で消し直すときは、消した時より新しい記録（同じロットを測り直した物）を消さない（§9.846）
    let at = |a: &mut App, id: &str, when: &str| a.post("/api/measurement/backup", json!({"id": id, "lotNo": id, "equipment": "LS4", "payload": "x", "updated_at_iso": when}));
    a.restart();
    a.mode("edit");
    at(&mut a, "OLDER", "2026-01-01T00:00:00.000Z");
    at(&mut a, "NEWER", "2026-01-03T00:00:00.000Z");
    let got = delete(&mut a, json!({"ids": ["OLDER", "NEWER"], "notAfter": "2026-01-02T00:00:00.000Z"}));
    let left = held(&p4);
    let ok = got.0 == 200 && got.1["deleted"] == 1 && !left.contains(&"OLDER".into()) && left.contains(&"NEWER".into());
    t.rec("消した時より新しい記録は残し、古い記録だけ消す", ok, format!("{got:?} {left:?}"));

    // 共有が読めなくても止まらない（フォルダを作れない置き場）
    let blocked = dir.at("blocked");
    std::fs::write(&blocked, "x").expect("邪魔な物");
    a.conf("records_share_dir", Some(&blocked.to_string_lossy()));
    a.restart();
    a.mode("edit");
    let at = save(&mut a, "KEEP", "LS4", "x");
    let seen = listed(&mut a);
    t.rec("置き場へ到達できなくても、手元へ保存して測定を止めない", at == local && seen == ["KEEP", "OLD-1"], format!("{seen:?}"));
    let log = a.log();
    let said = log.lines().find(|l| l.contains("測定データの置き場") && l.contains("保存します")).unwrap_or("");
    t.rec("手元へ落としたことと理由を記録へ残す", !said.is_empty(), head(said, 200));
}
