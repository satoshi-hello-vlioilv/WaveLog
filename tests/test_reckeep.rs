//! 別の PC が書いた記録を、知らないまま消さない（§9.867）。
//!
//! 記録IDはロットから決まるので、2台で同じロットを測ると同じ ID の行になる。保存は同じ ID の行と入れ替わる——**送った側が知らない版**なら、
//! 入れ替える前にその行を控え（`Web測定の控え`）へ移す。物差し: 相手の中身が置き場のどこかに残っているか（残すべき所は残す）と、
//! 自分の続き・相手から引き継いだ続きでは控えを作らないこと（控えが積もると、本当の行き違いが埋もれる）。

use crate::app::App;
use crate::kit::{Net, Temp};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::Path;

/// 入力を始めた時刻（2台が別々に始めた）。
const A0: &str = "2026-03-01T00:00:01.000Z";
const B0: &str = "2026-03-01T00:00:02.000Z";

/// 控えの行（`(記録ID, ペイロード, 書いた端末, 取って代わった端末)`）。表が無ければ空。
fn kept(file: &Path) -> Vec<(String, String, String, String)> {
    let Ok(c) = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY) else { return Vec::new() };
    let Ok(mut st) = c.prepare("SELECT [記録ID],[ペイロード],[更新端末名],[取って代わった端末] FROM [Web測定の控え] ORDER BY [控えた日時],[ペイロード]")
    else {
        return Vec::new();
    };
    let got = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).expect("控え");
    got.collect::<Result<_, _>>().expect("控え")
}

/// 1件保存する。`at`＝その版の更新時刻、`born`＝入力を始めた時刻、`base`＝送る側が最後に知った共有の版（`None`＝言わない・前の版の画面）。
fn save(a: &mut App, id: &str, eq: &str, body: &str, at: u32, born: &str, base: Option<u32>) -> Value {
    let iso = |n: u32| format!("2026-03-01T00:{n:02}:00.000Z");
    let mut x = json!({"id": id, "lotNo": "L1", "equipment": eq, "status": "編集中", "payload": body, "created_at": born, "updated_at_iso": iso(at)});
    if let Some(n) = base {
        x["base_updated_at"] = json!(iso(n));
    }
    let (code, j) = a.post("/api/measurement/backup", x);
    assert!(code == 200 && j["ok"] == true, "保存できない: {code} {j}");
    j
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("reckeep");
    let share = dir.at("share");
    std::fs::create_dir_all(&share).expect("共有");
    let place = share.to_string_lossy().to_string();
    let pc = |name: &str| {
        let mut a = App::new(dir.at(name), &[("records_share_dir", &place), ("pc_name", name)]);
        a.mode("edit");
        a
    };
    let (mut a, mut b) = (pc("PC-A"), pc("PC-B"));
    let (f4, f5) = (share.join("LS4/records.sqlite3"), share.join("LS5/records.sqlite3"));
    let has = |file: &Path, id: &str, body: &str| kept(file).iter().any(|k| k.0 == id && k.1 == body);

    // ---- 残すべき所
    save(&mut a, "blank", "LS4", "Aの完了", 10, A0, None);
    let j = save(&mut b, "blank", "LS4", "Bの空", 20, B0, None);
    t.rec("相手の記録を知らずに、同じロットを始めから測った: 相手の記録が残る", has(&f4, "blank", "Aの完了"), format!("{:?}", kept(&f4)));
    t.rec("保存した画面へ、誰のいつの記録を控えたかを答える", j["kept"][0]["pc"] == "PC-A" && j["kept"][0]["at"] == "2026-03-01T00:10:00.000Z", j.to_string());

    save(&mut a, "open", "LS4", "A1", 10, A0, None);
    save(&mut b, "open", "LS4", "Bの続き", 20, A0, Some(10));
    save(&mut a, "open", "LS4", "Aの画面から", 30, A0, Some(10));
    t.rec("引き継いだ先で進んだのに、開いたままの元の画面から保存した: 進んだぶんが残る", has(&f4, "open", "Bの続き"), format!("{:?}", kept(&f4)));

    save(&mut a, "late", "LS4", "A1", 10, A0, None);
    save(&mut b, "late", "LS4", "Bの続き", 30, A0, Some(10));
    save(&mut a, "late", "LS4", "送れずにいた分", 20, A0, Some(10));
    t.rec("送れずにいた古い版が後から届いた: 新しいほうが残る", has(&f4, "late", "Bの続き"), format!("{:?}", kept(&f4)));

    save(&mut a, "other", "LS4", "LS4の記録", 10, A0, None);
    save(&mut b, "other", "LS5", "LS5の記録", 20, B0, None);
    t.rec("別の設備で始めから測った: 片付ける前の設備の記録が残る", has(&f5, "other", "LS4の記録"), format!("{:?}", kept(&f5)));

    // ---- 控えを作らない所
    let was = (kept(&f4).len(), kept(&f5).len());
    save(&mut a, "mine", "LS4", "1", 10, A0, None);
    save(&mut a, "mine", "LS4", "2", 20, A0, Some(10));
    save(&mut a, "mine", "LS4", "3", 30, A0, None);
    save(&mut a, "mine", "LS5", "設備を直した", 40, A0, Some(30));
    save(&mut b, "mine", "LS5", "引き継いだ", 50, A0, Some(40));
    save(&mut b, "mine", "LS5", "引き継いだ2", 60, A0, Some(50));
    save(&mut a, "mine", "LS5", "前の版の画面で引き継いだ", 70, A0, None);
    let j = save(&mut a, "mine", "LS5", "続き", 80, A0, Some(70));
    let now = (kept(&f4).len(), kept(&f5).len());
    t.rec("自分の続き・設備の付け替え・引き継いだ続きでは、控えを作らない", now == was && j.get("kept").is_none(), format!("{was:?} → {now:?} {j}"));

    // ---- 積もらない・一覧に混ざらない・消しても残る
    for n in 0..4 {
        save(&mut b, "open", "LS4", &format!("B{n}"), 31 + n * 2, A0, Some(20));
        save(&mut a, "open", "LS4", &format!("A{n}"), 32 + n * 2, A0, Some(30));
    }
    let who: Vec<String> = kept(&f4).into_iter().filter(|k| k.0 == "open").map(|k| format!("{}:{}", k.2, k.1)).collect();
    t.rec("2台が交互に保存しても（元の版が古い画面）、控えは端末ごとに最新の1つ", who.len() == 2 && who.contains(&"PC-B:B3".into()), format!("{who:?}"));
    let list = a.get("/api/measurement/backup/summary");
    let n = list["items"].as_array().into_iter().flatten().filter(|x| x["id"] == "open").count();
    t.rec("一覧には、いまの1件だけが出る", n == 1, n.to_string());
    a.post("/api/measurement/backup/delete", json!({"ids": ["blank"]}));
    t.rec("記録を消しても、控えは残る（消したのは後の記録のほうで、控えは別の PC の物）", has(&f4, "blank", "Aの完了"), "");

    // ---- いまの記録の前の版は、控えに残さない（§9.871）。画面は送れるたびに元の版を改める
    save(&mut a, "turns", "LS4", "A1", 10, A0, None);
    save(&mut b, "turns", "LS4", "B1", 11, B0, None);
    for n in 1..4u32 {
        save(&mut a, "turns", "LS4", &format!("A{}", n + 1), 10 + n * 2, A0, Some(8 + n * 2));
        save(&mut b, "turns", "LS4", &format!("B{}", n + 1), 11 + n * 2, B0, Some(9 + n * 2));
    }
    let who: Vec<String> = kept(&f4).into_iter().filter(|k| k.0 == "turns").map(|k| k.1).collect();
    t.rec("2台が交互に続きを保存: 控えは相手の最新だけ（いまの記録の前の版を「入れ替わり」と知らせない）", who == ["A4"], format!("{who:?}"));
    save(&mut a, "same", "LS4", "A1", 10, A0, None);
    save(&mut b, "same", "LS4", "B1", 20, B0, None);
    save(&mut a, "same", "LS4", "測り直し", 30, "2026-03-01T00:25:00.000Z", Some(10));
    t.rec("始めた時刻が違えば続きではないので、前の版も残す", has(&f4, "same", "A1") && has(&f4, "same", "B1"), format!("{:?}", kept(&f4)));

    // ---- 見て、戻す（§9.868）
    let of = |a: &mut App, q: &str| a.get(&format!("/api/measurement/backup/kept{q}"))["items"].as_array().cloned().unwrap_or_default();
    let all = of(&mut b, "");
    let ids: std::collections::BTreeSet<&str> = all.iter().filter_map(|k| k["id"].as_str()).collect();
    t.rec("控えの一覧に、消した記録の控えも別の設備の控えも出る（中身は運ばない）", ids == ["blank", "late", "open", "other", "same", "turns"].into() && all.iter().all(|k| k.get("payload").is_none()), format!("{all:?}"));
    // ---- 人が消した記録も控えとして開ける（§9.880）。いまの記録に戻ったら出さない
    save(&mut a, "erased", "LS4", "消した中身", 10, A0, None);
    let none = of(&mut b, "?id=erased");
    a.post("/api/measurement/backup/delete", json!({"ids": ["erased"]}));
    let heads = of(&mut b, "");
    let head = heads.iter().find(|k| k["id"] == "erased");
    let gone = of(&mut b, "?id=erased");
    t.rec("消した記録は、いつ・どの端末で消したかと中身を添えて控えの側に出る（一覧では中身を運ばない）", none.is_empty() && gone.len() == 1 && gone[0]["payload"] == "消した中身" && gone[0]["deletedPc"] == "PC-A" && gone[0]["deletedAt"].as_str().is_some_and(|v| v.len() >= 19) && head.is_some_and(|h| h["deletedAt"] == gone[0]["deletedAt"] && h.get("payload").is_none()), format!("{none:?} {gone:?}"));
    save(&mut a, "erased", "LS4", "測り直し", 20, A0, None);
    // 空の記録を消した跡は控えに出さない（§9.881）。画面が確かめた版と違えば、中身を残す
    let at = |n: u32| format!("2026-03-01T00:{n:02}:00.000Z");
    for id in ["blank-same", "blank-moved"] {
        save(&mut a, id, "LS4", "中身", 10, A0, None);
    }
    a.post("/api/measurement/backup/delete", json!({"ids": ["blank-same", "blank-moved"], "blanks": {"blank-same": at(10), "blank-moved": at(9)}}));
    let (same, moved) = (of(&mut b, "?id=blank-same"), of(&mut b, "?id=blank-moved"));
    let marks = a.get("/api/measurement/backup/summary")["deleted"].as_array().into_iter().flatten().filter(|d| d["id"].as_str().is_some_and(|i| i.starts_with("blank-"))).count();
    t.rec("空と確かめた版は控えに出さず跡だけ残す・その後に書かれた版なら中身を残す", same.is_empty() && moved.len() == 1 && moved[0]["payload"] == "中身" && marks == 2, format!("{same:?} {moved:?} {marks}"));
    t.rec("測り直したら、消した記録として出さない", of(&mut b, "?id=erased").is_empty(), "");
    let one = of(&mut b, "?id=late");
    t.rec("1つの記録の控えは、誰が・いつ・何と入れ替わったかと中身を言う", one.len() == 1 && one[0]["payload"] == "Bの続き" && one[0]["pc"] == "PC-B" && one[0]["replacedPc"] == "PC-A" && one[0]["keptAt"].as_str().is_some_and(|v| v.len() >= 19), format!("{one:?}"));
    let restore = |a: &mut App, id: &str, eq: &str, body: &str, pc: &str, from: u32, at: u32, born: &str| {
        let iso = |n: u32| format!("2026-03-01T00:{n:02}:00.000Z");
        let (code, j) = a.post("/api/measurement/backup", json!({"id": id, "lotNo": "L1", "equipment": eq, "status": "編集中", "payload": body, "created_at": born,
            "updated_at_iso": iso(at), "restored": {"pc": pc, "at": iso(from)}}));
        assert!(code == 200, "戻せない: {code} {j}");
    };
    let bodies = |file: &Path, id: &str| kept(file).into_iter().filter(|k| k.0 == id).map(|k| k.1).collect::<Vec<_>>();
    restore(&mut a, "late", "LS4", "Bの続き（戻した）", "PC-B", 30, 40, A0);
    t.rec("戻すと、自分が書いた版と入れ替わるときも控えに残り、戻した控えは無くなる", bodies(&f4, "late") == ["送れずにいた分"], format!("{:?}", bodies(&f4, "late")));
    let live = |a: &mut App, id: &str| a.get(&format!("/api/measurement/backup/get?id={id}"))["item"]["payload"].clone();
    t.rec("戻した版が、いまの記録になる", live(&mut b, "late") == "Bの続き（戻した）", live(&mut b, "late").to_string());
    restore(&mut a, "late", "LS4", "送れずにいた分", "PC-A", 20, 50, A0);
    t.rec("もう1度戻すと、元に戻る（控えは積もらない）", bodies(&f4, "late") == ["Bの続き（戻した）"], format!("{:?}", bodies(&f4, "late")));
    restore(&mut b, "other", "LS4", "LS4の記録", "PC-A", 10, 50, A0);
    t.rec("別の設備のファイルに在る控えも戻せる（控えも記録も1つずつ）", bodies(&f4, "other") == ["LS5の記録"] && bodies(&f5, "other").is_empty() && live(&mut a, "other") == "LS4の記録", format!("{:?} {:?}", bodies(&f4, "other"), bodies(&f5, "other")));
    restore(&mut b, "blank", "LS4", "Aの完了", "PC-A", 10, 50, A0);
    t.rec("消した記録も、控えから戻せる", bodies(&f4, "blank").is_empty() && live(&mut a, "blank") == "Aの完了", "");

    // ---- 見比べて決めた印
    let open_marks = |a: &mut App, id: &str| of(a, &format!("?id={id}")).iter().map(|k| k["settledAt"] == "").collect::<Vec<_>>();
    t.rec("入れ替えた人は決めた人なので、控えに移った側は「確かめた」になる", open_marks(&mut a, "late") == [false], "");
    t.rec("前提: まだ誰も見比べていない控えは「確かめていない」", open_marks(&mut a, "open") == [true, true], "");
    let mine = |a: &mut App, n: usize| of(a, "?id=open").iter().take(n).map(|k| json!({"pc": k["pc"], "at": k["at"]})).collect::<Vec<_>>();
    let first = mine(&mut a, 1);
    let (code, j) = a.post("/api/measurement/backup/kept/settle", json!({"id": "open", "seen": first}));
    t.rec("画面が見せていない控えには印を付けない（見比べているあいだに増えた物の知らせを消さない）", code == 200 && j["settled"] == 1 && open_marks(&mut b, "open").iter().filter(|o| **o).count() == 1, j.to_string());
    let (code, _) = a.post("/api/measurement/backup/kept/settle", json!({"id": "open"}));
    t.rec("何を見たかを言わない印は断る", code == 400, code.to_string());
    let both = mine(&mut a, 9);
    let (code, j) = a.post("/api/measurement/backup/kept/settle", json!({"id": "open", "seen": both}));
    t.rec("「いまの記録のまま」と決めると、その記録の控えだけに印が付く（控えは消えない）", code == 200 && j["settled"] == 1 && open_marks(&mut b, "open") == [false, false], j.to_string());
    save(&mut b, "open", "LS4", "Bがまた入れ替えた", 58, A0, Some(20));
    t.rec("その後また別の PC と入れ替わったら、もう1度知らせる", open_marks(&mut a, "open").contains(&true), format!("{:?}", open_marks(&mut a, "open")));
    a.mode("view");
    let (code, _) = a.post("/api/measurement/backup/kept/settle", json!({"id": "open", "seen": []}));
    t.rec("閲覧モードでは印を付けられない", code == 403, code.to_string());
    // v2.756.0 が作った表（印の列が無い）
    Connection::open(&f4).and_then(|c| c.execute_batch("ALTER TABLE [Web測定の控え] DROP COLUMN [確かめた日時]")).expect("列を外す");
    let n = of(&mut b, "?id=open").len();
    t.rec("印の列が無い、前の版の控えも読める", n > 0, n.to_string());

    // ---- 送れずにいた分を、いまの記録を動かさずに控えへ入れる（§9.874）
    a.mode("edit");
    let aside = |a: &mut App, id: &str, body: &str, at: &str| {
        let x = json!({"id": id, "lotNo": "L1", "equipment": "LS5", "status": "編集中", "payload": body, "created_at": A0, "updated_at_iso": at, "aside": true});
        a.post("/api/measurement/backup", x)
    };
    save(&mut b, "aside", "LS4", "Bの新しい版", 30, A0, None);
    let (c1, j1) = aside(&mut a, "aside", "Aの未送信1", "2026-03-01T00:10:00.000Z");
    let (c2, _) = aside(&mut a, "aside", "Aの未送信2", "2026-03-01T00:11:00.000Z");
    let live = |id: &str| -> String {
        let c = Connection::open_with_flags(&f4, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("開く");
        c.query_row("SELECT [ペイロード]||'／'||[更新端末名] FROM [Web測定バックアップ] WHERE [記録ID]=?", [id], |r| r.get(0)).unwrap_or_default()
    };
    let rows: Vec<_> = kept(&f4).into_iter().filter(|k| k.0 == "aside").collect();
    let want = ("aside".to_string(), "Aの未送信2".to_string(), "PC-A".to_string(), "PC-B".to_string());
    t.rec("送れずにいた分だけが控えに入る（同じ PC の前の控えとは入れ替わる）", c1 == 200 && c2 == 200 && j1["aside"] == true && rows == [want], format!("{c1} {c2} {rows:?}"));
    t.rec("いまの記録は、相手の新しい版のまま動かない", live("aside") == "Bの新しい版／PC-B", live("aside"));
    let (c3, j3) = aside(&mut a, "nobody", "Aの未送信", "2026-03-01T00:10:00.000Z");
    t.rec("いまの記録が無ければ、控えたと言わない", c3 == 503 && kept(&f4).iter().all(|k| k.0 != "nobody"), format!("{c3} {j3}"));
}
