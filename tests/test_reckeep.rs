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
    t.rec("2台が交互に保存しても、控えは端末ごとに最新の1つ", who.len() == 2 && who.contains(&"PC-B:B3".into()), format!("{who:?}"));
    let list = a.get("/api/measurement/backup/summary");
    let n = list["items"].as_array().into_iter().flatten().filter(|x| x["id"] == "open").count();
    t.rec("一覧には、いまの1件だけが出る", n == 1, n.to_string());
    a.post("/api/measurement/backup/delete", json!({"ids": ["blank"]}));
    t.rec("記録を消しても、控えは残る（消したのは後の記録のほうで、控えは別の PC の物）", has(&f4, "blank", "Aの完了"), "");
}
