//! アクセスモードの書込の門（§9.678・§9.808・§9.811）。
//!
//! 門は「どのまとまり（Blueprint 名）の・どの口か」の字で判定し、**表に無いまとまりは素通し**になる。だから載せ忘れた口は、断られるのでなく
//! **閲覧モードから書ける**ようになる——そして静かで、誰も気づかない。製品の口の表（`routes::ROUTES`）の書く口（GET 以外）を**全部**、
//! 3つのモードで押し、門が断る口をここに書いた顔ぶれと突き合わせる。口を足して載せ忘れれば、足した口の名前で落ちる。
//!
//! 本文は、入力の検めを通って門まで届くだけの項目を1つの組で送る（門より先に「IDがありません」で断られると、門を見たことにならない）。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::{json, Value};
use wavelog_core::routes::ROUTES;

/// 門の断り。ほかの 403（権限の個別の判定）と区別する。
const REFUSED: &str = "現在のモードでは、この操作は実行できません。";

/// 閲覧モードでも通す口。マスタも記録も変えない物（読むだけ・この端末の控え・在席・編集権を返す・写し直す）だけを、理由つきで載せる。
const VIEW_OK: [(&str, &str); 37] = [
    ("/api/browsers/ask", "ブラウザの申し込み（窓からは断る）"),
    ("/api/servers/go", "設備のサーバーへ移る行き先を聞くだけ（窓からは断る）"),
    ("/api/servers/hand", "設備のサーバーどうしの受け渡し（合言葉が要る）"),
    ("/api/browsers/allow", "ブラウザの許可（サーバー役の PC の人なら、どのモードでも）"),
    ("/api/browsers/refuse", "ブラウザの許可（同じ）"),
    ("/api/browsers/remove", "ブラウザの許可（同じ）"),
    ("/api/app/shortcut", "この端末の起動アイコン"),
    ("/api/app/shortcut/decline", "この端末の起動アイコン"),
    ("/api/demo", "抜けるのはどのモードでも"),
    ("/api/terminal/records/get", "この端末の控え"),
    ("/api/terminal/records/put", "この端末の控え"),
    ("/api/terminal/records/delete", "この端末の控え"),
    ("/api/terminal/settings", "この端末の控え"),
    ("/api/measurement/records/recopy", "写し直すだけ"),
    ("/api/measurement/record-dates", "読むだけ"),
    ("/api/access-mode", "モードを決める口そのもの"),
    ("/api/heartbeat", "在席"),
    ("/api/presence/disconnect", "在席（権限区分で断る）"),
    ("/api/presence/allow", "在席（権限区分で断る）"),
    ("/api/presence/forget", "在席（権限区分で断る）"),
    ("/api/operation-choice-master/used", "使った印（測定の側で数える）"),
    ("/api/dashboard/query", "読むだけ"),
    ("/api/dashboard/fields", "読むだけ"),
    ("/api/schedule/sync-now", "写し直すだけ"),
    ("/api/schedule/keep/wake", "見回りを起こすだけ（書くかは見回りが決める）"),
    // 編集権を持ったまま閲覧モードへ移った端末が返せないと、ほかの端末から「編集中」と見え続ける（§9.211）。返せるのは自分の分だけ
    ("/api/schedule/session/release", "自分の編集権を返す"),
    ("/api/schedule/owner-probe", "確かめるだけ"),
    ("/api/data-source-master/probe", "確かめるだけ"),
    ("/api/table/export-xlsx", "読むだけ"),
    ("/api/query-join-master/probe", "確かめるだけ"),
    ("/api/query-join/resolve", "読むだけ"),
    ("/api/db-mirror/refresh", "写し直すだけ"),
    ("/api/rne-extract/run", "元データを抽出し直すだけ（§9.50）"),
    ("/api/app/update/say", "窓の画面の返事だけ（§9.843）"),
    ("/api/servers/update", "データを書かない。頼めるかは区分で断る（§9.843）"),
    ("/api/servers/update/peer", "サーバーどうしの口。合言葉で断る（§9.843）"),
    ("/__core/status", "読むだけ"),
];

/// 編集モードで断る口（予定を足す・消すのはスケジュールモードだけ）。
const EDIT_NO: [&str; 4] = ["/api/schedule/plan/add", "/api/schedule/plan/delete", "/api/schedule/plan/batch", "/api/schedule/owner-take"];

/// スケジュールモードで断る口の頭（この下は全部、編集モードだけ）。
const SCHEDULE_NO: [&str; 18] = [
    "/api/app/update/",
    "/api/logs/",
    "/api/cleanup/",
    "/api/master-table/",
    "/api/storage-layout/",
    "/api/path-config-master",
    "/api/data-source-master",
    "/api/query-join-master",
    "/api/access-permission-master",
    "/api/equipment-master",
    "/api/masters/equipgroups",
    "/api/roll-master",
    "/api/choice-link-master",
    "/api/report-block-master",
    "/api/operation-choice-master",
    "/api/operation-item-master",
    "/api/column-preset-master",
    "/api/bladeset",
];
/// 頭が上に当たらない、編集モードだけの口。
const SCHEDULE_NO_ONE: [&str; 5] = ["/api/browsers/door", "/api/measurement/backup", "/api/measurement/backup/kept/settle", "/api/measurement/choice-usage", "/api/schedule/plan/start"];
/// 刃組のうち、スケジュールモードの端末が書く物（条の設計と、組んだ記録）。
const SCHEDULE_BLADE: [&str; 2] = ["/api/bladeset/strip-design", "/api/bladeset/history"];

fn view_ok(path: &str) -> bool {
    VIEW_OK.iter().any(|(p, _)| *p == path)
}

fn schedule_no(path: &str) -> bool {
    let head = |list: &[&str]| list.iter().any(|h| path.starts_with(h));
    SCHEDULE_NO_ONE.contains(&path) || (head(&SCHEDULE_NO) && !head(&SCHEDULE_BLADE) && !view_ok(path))
}

/// そのモードで、門が断るはずの口か。
fn refused(mode: &str, path: &str) -> bool {
    match mode {
        "edit" => EDIT_NO.contains(&path),
        "view" => !view_ok(path),
        _ => schedule_no(path),
    }
}

/// どの口でも入力の検めを通る1組。知らない項目を断る口（この端末の設定）へは空で送る。
fn body(path: &str) -> Value {
    if path == "/api/demo" || path.starts_with("/api/app/shortcut") {
        return json!({});
    }
    json!({"id": 1, "ids": [1], "name": "網", "oldName": "網", "newName": "網2", "from": "網", "to": "網2", "group": "網", "target": "list:NET",
           "equipment": "網", "rows": [], "items": [{"id": 1}], "order": ["a"], "body": {}, "layout": {}, "panels": [], "label": "網",
           "kind": "作業", "value": "網", "minutes": 5, "reasonId": 1, "stopId": 1, "scope": "me", "parent": "網", "child": "網2", "col": "網", "key": "NET",
           "filters": [{"column": "a", "op": "eq", "value": "1"}], "sorts": [{"column": "a", "dir": "asc"}], "fileBase64": "AA=="})
}

pub fn run(t: &mut Net) {
    let doors: Vec<(&str, &str)> = ROUTES.iter().filter(|r| r.method != "GET").map(|r| (r.method, r.path)).collect();
    t.rec("前提: 書く口を数えられる", doors.len() > 150, format!("{}本", doors.len()));
    let gone: Vec<String> = VIEW_OK.iter().map(|x| x.0).chain(EDIT_NO).filter(|p| !p.starts_with("/__") && !doors.iter().any(|d| d.1 == *p)).map(String::from).collect();
    t.none("顔ぶれに載せた口は、どれも実在する", &gone, 5);

    for mode in ["edit", "view", "schedule"] {
        let dir = Temp::new("modeguard");
        let mut a = App::new(dir.at("a"), &[]);
        a.mode(mode);
        a.settled();
        a.get("/api/operation-choice-master"); // 選択肢の種は、最初に読んだときに入る
        let before = a.master_text();
        let (mut leak, mut shut, mut n) = (vec![], vec![], 0);
        for (method, path) in &doors {
            let (code, j) = a.call(method, &path.replace("{id}", "1").replace("{table}", "x"), body(path));
            let hit = code == 403 && j["error"] == REFUSED;
            n += usize::from(hit);
            match (hit, refused(mode, path)) {
                (false, true) => leak.push(format!("{method} {path} → {code} {}", j["error"])),
                (true, false) => shut.push(format!("{method} {path}")),
                _ => {}
            }
        }
        t.none(&format!("{mode}: 断るべき口を、門が全部断る（{n}本）"), &leak, 5);
        t.none(&format!("{mode}: 通すべき口を、門が断らない"), &shut, 5);
        if mode == "view" {
            let after = a.master_text();
            let lines = |x: &str| x.lines().map(String::from).collect::<Vec<_>>();
            let (old, new) = (lines(&before), lines(&after));
            let differ: Vec<String> = new.iter().filter(|l| !old.contains(l)).chain(old.iter().filter(|l| !new.contains(l))).cloned().collect();
            t.rec("前提: マスタの中身を読めている", old.len() > 100, format!("{}行", old.len()));
            t.none("閲覧モードでは、全部の口を押してもマスタは1行も変わらない", &differ, 5);
        }
    }
}
