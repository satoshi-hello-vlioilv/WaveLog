//! 操業データ選択肢マスタを書く口（`operation_choice.rs`・§9.759）と、測定画面を開くときの選択肢（§9.783）。
//!
//! 画面と同じ口で書き、表に残った行をそのまま見る:
//!  1. 登録: 名前・値は前後の空白を落とす・対象設備と親の値は重複を落とす（並びでも文字でも）・並びの既定はまとまりの最大＋10・
//!     同じ（名前，値）の2行目は作らず今の値を残す・空の名前／値は断る
//!  2. 更新: IDで直す・送っていない欄は今の値のまま・出さないにしても説明だけ直すと出さないまま
//!  3. まとまりの改名: 移動先に同じ値が在れば古いほうを消す・参照している項目の選択肢名も追従する
//!  4. まとまりの削除: 使っている項目があれば断る（409）・無ければ消せる
//!  5. 並べ替え: 渡した行だけ10刻みで書く（読めないIDは飛ばす）
//!  6. 使用回数: 在る値だけ数える（手打ちの値で行を作らない） ・ 7. 削除
//!  8. 表の用意: 空の表を作ると種が入る・何度呼んでも同じ
//!  9. 測定画面の選択肢: 元の6マスタの1度だけの移行（読めない表があるあいだは印を立てない・利用者が消した物を復活させない）

use crate::app::App;
use crate::kit::{Net, Temp};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;
use wavelog_core::operation_choice::{measure, SEEDS};

const DOOR: &str = "/api/operation-choice-master";
const ITEMS: &str = "/api/operation-item-master";
/// 1行を、見る列だけ並べた字にする。
const ROW: &str = "[値]||'|'||[表示順]||'|'||[有効]||'|'||COALESCE([説明],'')||'|'||COALESCE([よみ],'')||'|'||\
    COALESCE([対象設備],'')||'|'||COALESCE([親の値],'')||'|'||COALESCE([使用回数],0)";

fn column(c: &Connection, sql: &str, arg: &str) -> Vec<String> {
    let mut st = c.prepare(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
    let got = st.query_map([arg], |r| r.get::<_, Option<String>>(0)).expect("行");
    got.map(|v| v.expect("行").unwrap_or_default()).collect()
}

/// そのまとまりの行（値の順）。
fn rows(a: &App, group: &str) -> Vec<String> {
    column(&a.master(), &format!("SELECT {ROW} FROM [操業データ選択肢マスタ] WHERE [選択肢名]=? ORDER BY [値]"), group)
}

fn put(a: &mut App, group: &str, value: Value, more: Value) -> (i64, Value) {
    let mut b = json!({"name": group, "value": value});
    b.as_object_mut().expect("本文").extend(more.as_object().expect("足す値").clone());
    a.post(DOOR, b)
}

fn says((code, j): &(i64, Value), want: i64, word: &str) -> bool {
    *code == want && j["error"].as_str().is_some_and(|e| e.contains(word))
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("opchoice");
    let mut a = App::new(dir.at("pc"), &[]);
    a.mode("edit");
    register(t, &mut a);
    update(t, &mut a);
    groups(t, &mut a);
    order(t, &mut a);
    seeds(t, &dir.at("seed.sqlite3"));
    moved(t, &dir.at("old.sqlite3"));
}

/// 1. 登録
fn register(t: &mut Net, a: &mut App) {
    let more = json!({"reading": "やまだ", "equipment": "ラインA,ラインA、ラインB", "parentValue": ["X", "X", "Y"], "note": "メモ"});
    let (code, first) = put(a, " 担当 ", json!(" 山田 "), more);
    let got = rows(a, "担当");
    let ok = code == 200 && got == ["山田|10|-1|メモ|やまだ|ラインA,ラインB|X,Y|0"];
    t.rec("登録できる（空白を落とす・対象設備と親の値は重複を落とす）", ok, format!("{code} {got:?}"));
    let (code, again) = put(a, "担当", json!("山田"), json!({"note": "直した"}));
    let got = rows(a, "担当");
    let ok = code == 200 && again["id"] == first["id"] && got == ["山田|10|-1|直した|やまだ|ラインA,ラインB|X,Y|0"];
    t.rec("同じ（名前，値）は2行目を作らず今の値を残す（よみ・対象設備・親の値はそのまま）", ok, format!("{got:?}"));
    for v in ["鈴木", "佐藤", "高橋"] {
        put(a, "担当", json!(v), json!({}));
    }
    put(a, "担当", json!("田中"), json!({"equipment": "ラインA,*"}));
    put(a, "担当", json!(0), json!({}));
    let got: Vec<String> = rows(a, "担当").iter().map(|r| r.split('|').take(2).collect::<Vec<_>>().join(" ")).collect();
    let want = ["0 60", "佐藤 30", "山田 10", "田中 50", "鈴木 20", "高橋 40"];
    t.rec("並びの既定はまとまりの最大＋10・値が0でも文字として登録できる", got == want, format!("{got:?}"));
    let all = rows(a, "担当").contains(&"田中|50|-1|||*||0".to_string());
    t.rec("「すべての設備」が含まれれば * へ丸める", all, "");
    let (name, value) = (put(a, "  ", json!("x"), json!({})), put(a, "担当", json!(" "), json!({})));
    t.rec("空の名前は断る", says(&name, 400, "選択肢名"), format!("{name:?}"));
    t.rec("空の値は断る", says(&value, 400, "値を入力"), format!("{value:?}"));
}

/// 2. 更新
fn update(t: &mut Net, a: &mut App) {
    let id = id_of(a, "担当", "山田");
    let mut fix = |more: Value| {
        let mut b = json!({"id": id, "name": "担当", "value": "山田"});
        b.as_object_mut().expect("本文").extend(more.as_object().expect("足す値").clone());
        let code = a.post(&format!("{DOOR}/update"), b).0;
        (code, rows(a, "担当").into_iter().find(|r| r.starts_with("山田")).unwrap_or_default())
    };
    let got = fix(json!({"enabledText": "無効"}));
    let ok = got == (200, "山田|10|0|直した|やまだ|ラインA,ラインB|X,Y|0".into());
    t.rec("IDで無効にできる（呼び名・送っていない欄は残る）", ok, format!("{got:?}"));
    let got = fix(json!({"note": "説明だけ"}));
    let ok = got == (200, "山田|10|0|説明だけ|やまだ|ラインA,ラインB|X,Y|0".into());
    t.rec("説明だけ直しても出さないままになる", ok, format!("{got:?}"));
    let got = fix(json!({"order": "5"}));
    let ok = got == (200, "山田|5|0|説明だけ|やまだ|ラインA,ラインB|X,Y|0".into());
    t.rec("IDで並びを指定できる", ok, format!("{got:?}"));
    let no = a.post(&format!("{DOOR}/update"), json!({"name": "担当", "value": "x"}));
    t.rec("更新でIDなしは400", says(&no, 400, "更新対象IDがありません。"), format!("{no:?}"));
}

fn id_of(a: &App, group: &str, value: &str) -> i64 {
    let sql = "SELECT [選択肢ID] FROM [操業データ選択肢マスタ] WHERE [選択肢名]=? AND [値]=?";
    a.master().query_row(sql, [group, value], |r| r.get(0)).expect("選択肢の行")
}

/// 3・4. まとまりの改名と削除
fn groups(t: &mut Net, a: &mut App) {
    for (g, v) in [("元", "P"), ("元", "Q"), ("元", "R"), ("先", "Q"), ("先", "S")] {
        put(a, g, json!(v), json!({"note": g}));
    }
    let (code, item) = a.post(ITEMS, json!({"name": "使う項目", "type": "選択", "choice": "元"}));
    assert!(code == 200, "項目: {item}");
    let follow = |a: &App| column(&a.master(), "SELECT [選択肢名] FROM [操業データ項目マスタ] WHERE [項目名]=?", "使う項目").concat();
    let rename = |a: &mut App, from: &str, to: &str| a.post(&format!("{DOOR}/rename-group"), json!({"from": from, "to": to}));
    let (code, j) = rename(a, "元", "先");
    let got = rows(a, "先");
    let want = ["P|10|-1|元||||0", "Q|10|-1|先||||0", "R|30|-1|元||||0", "S|20|-1|先||||0"];
    let ok = code == 200 && j["moved"] == 2 && got == want && rows(a, "元").is_empty();
    t.rec("改名: 移動先に同じ値が在れば古いほうは消える（動かした行だけ数える）", ok, format!("{j} {got:?}"));
    t.rec("改名: 参照している項目の選択肢名も追従する", follow(a) == "先", follow(a));
    let (code, j) = rename(a, "先", "先");
    t.rec("改名: 同じ名前なら何もしない", code == 200 && j["moved"] == 0 && rows(a, "先") == want, j.to_string());
    let no = rename(a, "", "先");
    t.rec("改名: 空は400", no.0 == 400, format!("{no:?}"));

    let drop = |a: &mut App, name: &str| a.post(&format!("{DOOR}/delete-group"), json!({"name": name}));
    let no = drop(a, "先");
    let ok = says(&no, 409, "「先」は 1 件の項目が使っています（使う項目）") && rows(a, "先") == want;
    t.rec("削除: 使っている項目があれば断る（409・どの項目かを言う）", ok, format!("{no:?}"));
    a.post(&format!("{ITEMS}/delete"), json!({"id": item["id"]}));
    let (code, j) = drop(a, "先");
    t.rec("削除: 使われていなければ消せる", code == 200 && j["deleted"] == 4 && rows(a, "先").is_empty(), j.to_string());
    let no = drop(a, " ");
    t.rec("削除: 名前なしは400", no.0 == 400, format!("{no:?}"));
}

/// 5〜7. 並べ替え・使用回数・削除
fn order(t: &mut Net, a: &mut App) {
    let at = |a: &App| -> Vec<String> {
        let sql = "SELECT [値]||' '||[表示順]||' '||COALESCE([使用回数],0) FROM [操業データ選択肢マスタ] WHERE [選択肢名]=? ORDER BY [表示順],[値]";
        column(&a.master(), sql, "担当")
    };
    let ids = ["高橋", "鈴木", "佐藤"].map(|v| id_of(a, "担当", v));
    let (code, j) = a.post(&format!("{DOOR}/reorder"), json!({"ids": [ids[0], "x", ids[1], ids[2]]}));
    let got = at(a);
    let want = ["山田 5 0", "高橋 10 0", "鈴木 30 0", "佐藤 40 0", "田中 50 0", "0 60 0"];
    let ok = code == 200 && j["saved"] == 3 && got == want;
    t.rec("並べ替え: 渡した行だけ10刻み（読めないIDは飛ばしても位置は進む）", ok, format!("{j} {got:?}"));
    let no = a.post(&format!("{DOOR}/reorder"), json!({"ids": "x"}));
    t.rec("並べ替え: 並びが無ければ400", no.0 == 400, format!("{no:?}"));

    let mut used = |name: &str, value: &str| a.post(&format!("{DOOR}/used"), json!({"name": name, "value": value})).1["updated"].take();
    let got = [used("担当", "鈴木"), used("担当", "手打ちの値"), used("", "鈴木")];
    t.rec("使用回数: 在る値だけ数える（手打ちの値・名前なしは0）", got == [1, 0, 0], format!("{got:?}"));
    let now = at(a);
    let ok = now.len() == 6 && now.contains(&"鈴木 30 1".into());
    t.rec("使用回数: 手打ちの値で行を作らない", ok, format!("{now:?}"));

    let (code, j) = a.post(&format!("{DOOR}/delete"), json!({"id": ids[2]}));
    let ok = code == 200 && j["deleted"] == 1 && at(a).len() == 5 && !at(a).iter().any(|r| r.starts_with("佐藤"));
    t.rec("削除: 1行消せる", ok, j.to_string());
    let no = a.post(&format!("{DOOR}/delete"), json!({}));
    t.rec("削除: IDなしは400", no.0 == 400, format!("{no:?}"));
}

/// 8. 表の用意
fn seeds(t: &mut Net, path: &Path) {
    let made = [(); 2].map(|_| measure(path, "").map(|m| m.created).expect("選択肢の一式"));
    t.rec("表の用意: 空の表を作り、2度目は作らない", made == [true, false], format!("{made:?}"));
    let c = Connection::open(path).expect("用意した表");
    let got = column(&c, "SELECT [選択肢名]||' '||[値]||' '||[表示順]||' '||[有効] FROM [操業データ選択肢マスタ] WHERE ?='' ORDER BY [選択肢ID]", "");
    let one = |(name, vals): (&str, &[&str])| -> Vec<String> {
        vals.iter().enumerate().map(|(i, v)| format!("{name} {v} {} -1", (i + 1) * 10)).collect()
    };
    let want: Vec<String> = SEEDS.into_iter().flat_map(one).collect();
    t.rec("種の行が1組だけ入る", got == want && got.len() == 40, format!("{}行", got.len()));
}

/// 元の6マスタ（スプールは列が違って読めない）。
const OLD: &str = "
CREATE TABLE [オペレータマスタ]([オペレータID] INTEGER PRIMARY KEY,[氏名] TEXT,[ﾖﾐｶﾞﾅ] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [オペレータマスタ] VALUES(1,'山田','やまだ',20,NULL),(2,' 佐藤 ',NULL,10,-1),(3,'やめた人','',5,0),(4,'  ','',1,-1),(5,'山田','二人目',30,-1);
CREATE TABLE [オペレータ設備マスタ]([割当ID] INTEGER PRIMARY KEY,[オペレータID] INTEGER,[設備名] TEXT);
INSERT INTO [オペレータ設備マスタ]([オペレータID],[設備名]) VALUES(1,'LS4'),(5,'LS3'),(5,'ＬＳ３'),(5,' '),(2,'LS4');
CREATE TABLE [機器マスタ]([機器ID] INTEGER PRIMARY KEY,[機器名] TEXT,[測定区分] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [機器マスタ] VALUES(1,'MIC-1','板厚',10,-1),(2,'mic-1','板厚用',20,-1),(3,'NOGI','板幅 ',5,NULL),(4,'両用','板厚・板幅',1,-1),(5,'古い','板厚',1,0);
CREATE TABLE [内径種別マスタ]([内径ID] INTEGER PRIMARY KEY,[内径種別] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [内径種別マスタ] VALUES(1,'508',10,-1),(2,'406',5,-1);
CREATE TABLE [バリ揃えマスタ]([バリ揃えID] INTEGER PRIMARY KEY,[バリ揃え] TEXT,[表示順] INTEGER,[有効] INTEGER);
INSERT INTO [バリ揃えマスタ] VALUES(1,'上',10,-1),(2,'独自',20,-1);
CREATE TABLE [スプール種別マスタ]([スプールID] INTEGER PRIMARY KEY,[別の名前] TEXT);";

/// 9. 測定画面の選択肢（元の6マスタの1度だけの移行・欄ごとの選べる値）
fn moved(t: &mut Net, path: &Path) {
    let c = Connection::open(path).expect("前の版のマスタ");
    c.execute_batch(OLD).expect("元の6マスタ");
    let open = || measure(path, "LS4").expect("選択肢の一式");
    // 使わない機器・人・空の名前は写さない。同じ名前の2人は1つの値になり、よみと設備は後の行の物。機器は大文字小文字を区別しない
    let want = |spool: Value| {
        json!({"operator": ["佐藤", "山田"], "operatorForEquipment": ["佐藤"], "thicknessGauge": ["両用", "MIC-1"], "widthGauge": ["両用", "NOGI"],
               "innerDiameter": ["406", "508"], "spool": spool, "burr": ["上バリ揃え", "上", "下バリ揃え", "独自", "指定なし"],
               "coilStop": ["内巻両面テープ", "指定なし"]})
    };
    let m = open();
    let ok = !m.migrated && m.choices == want(json!([]));
    t.rec("移行: 読めない元表（列が違う）があるあいだは印を立てず、在るぶんは写す（設備で絞った顔ぶれも）", ok, m.choices.to_string());
    let who = column(&c, &format!("SELECT {ROW} FROM [操業データ選択肢マスタ] WHERE [選択肢名]=? ORDER BY [表示順]"), "オペレータ");
    let ok = who == ["佐藤|10|-1|||LS4||0".to_string(), "山田|30|-1||二人目|LS3||0".to_string()];
    t.rec("移行: よみと、割り当てられた設備も写す（同じ名前の2人は後の行の物）", ok, format!("{who:?}"));
    let fields = column(&c, "SELECT [組み込みキー]||' '||[選択肢名] FROM [操業データ項目マスタ] WHERE [組み込みキー]=?", "thicknessGauge");
    t.rec("移行: 組み込みの欄へまとまり名を張る", fields == ["thicknessGauge 板厚測定器"], format!("{fields:?}"));
    c.execute_batch(
        "DROP TABLE [スプール種別マスタ]; CREATE TABLE [スプール種別マスタ]([種別名] TEXT,[表示順] INTEGER,[有効] INTEGER);
         INSERT INTO [スプール種別マスタ] VALUES('紙管',1,-1);",
    )
    .expect("元表を直す");
    let m = open();
    let ok = m.migrated && m.choices == want(json!(["紙管"]));
    t.rec("移行: 直ったら続きから写して印を立てる", ok, m.choices.to_string());
    c.execute("DELETE FROM [操業データ選択肢マスタ] WHERE [選択肢名]='オペレータ'", []).expect("全部消す");
    let m = open();
    let ok = !m.migrated && m.choices["operator"] == json!([]);
    t.rec("移行は1度だけ（利用者が全部消した選択肢を復活させない）", ok, m.choices["operator"].to_string());
}
