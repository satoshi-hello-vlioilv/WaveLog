//! 設備ごとの実績ファイルで突き合わせ、作業時間を登録して完了へ（§9.595・§9.596・§9.605）。
//!
//! 利用者の指示: 「実績_LS4.sqlite3といったような、『実績_＊＊＊.sqlite3』の＊＊＊が設備名となるファイルを検索設備名が一致するものを
//! 突合せ対象とし、『ﾛｯﾄ番号』、『鋳造番号』、『BOX番号』をキーとして突合せを行い…『BOX実績_作業開始_日付』と『BOX実績_作業終了_日付』を
//! 使って作業時間を登録し、完了データへ移行する仕組みに変更したい。」（元のデータは過去1カ月ぶんだけ。当たったらこちらで保持する）
//! 答え: BOX番号は仕掛にある／完了は「実績に当たったら」（仕掛に残っていても）／残すのは当たった行だけ／日付の列は時刻まで持つ。
//!
//! 固定すること:
//!  1. ファイル名の型（`実績_{設備}.sqlite3`）の読み方・設備名の切り出し（全角・半角のゆれを吸収）
//!  2. **設備名が一致するファイルだけ**を突き合わせる（別の設備のファイルに同じロットがあっても当てない）
//!  3. 「実績に当たったら」の定義は**仕掛に残っていても完了**、開始・終了の時刻が作業時間になる
//!  4. 明細に無い突合キー（BOX番号）は**いまの仕掛の行**から補う
//!  5. 時刻が読めない・逆転しているときは作業時間にしない（時刻の入力を求める側へ倒す）
//!  6. 残す形（`[実績JSON]`）に開始・条件が入り、読み戻すと同じ答えになる
//!  7. 定義の保存は**送らなかった鍵を消さない**・完了突合でない行には効かない設定を残さない
//!  8. 一度きりの登録（データソース・定義）は、何度起こしても1件
//!  9. できることの判定がフォルダを1つの表として開かない
//!
//! 最後に**物差し**（実績のある予定のうち、時刻つきで完了になった数）。

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::plan_lab::{lot, now, Lab};
use rusqlite::{params_from_iter, Connection};
use serde_json::{json, Value};
use std::path::Path;
use wavelog_core::datasource::normalize_file_pattern;
use wavelog_core::finish_columns::finish_column_names;
use wavelog_core::tables::{equipment_of_file, scan_pattern_folder};

const WK: &str = "T_WIP_BOX";
const AK: &str = "T_ACT_BOX";
const PATTERN: &str = "実績_{設備}.sqlite3";
const START: &str = "BOX実績_作業開始_日付";
const END: &str = "BOX実績_作業終了_日付";
const WEIGHT: &str = "BOX実績_重量";
const JOINS: &str = "/api/query-join-master";

fn make_db(path: &Path, table: &str, columns: &[&str], rows: &[&[&str]]) {
    let c = Connection::open(path).expect("一時の表");
    c.execute_batch(&format!("CREATE TABLE [{table}] ([{}])", columns.join("],["))).expect("一時の表");
    let add = format!("INSERT INTO [{table}] VALUES ({})", vec!["?"; columns.len()].join(","));
    rows.iter().for_each(|r| assert!(c.execute(&add, params_from_iter(*r)).is_ok(), "行 {r:?}"));
}

/// 仕掛（L1・L2・L5 は残っている）と、設備ごとの実績のフォルダ。
fn files(wip: &Path, folder: &Path) {
    make_db(wip, "仕掛", &["ロット番号", "鋳造番号", "BOX番号"], &[&["L1", "C1", "B1"], &["L2", "C2", "B2"], &["L5", "C5", "B5"]]);
    std::fs::create_dir_all(folder).expect("実績のフォルダ");
    let heads = ["ﾛｯﾄ番号", "鋳造番号", "BOX番号", START, END, WEIGHT];
    let rows: [&[&str]; 5] = [
        &["L1", "C1", "B1", "2026/10/01 08:00:00", "2026/10/01 09:30:00", "512"],
        &["L3", "C3", "B3", "2026-10-02 10:00", "2026-10-02 11:15", "498"],
        &["L5", "C5", "B5", "2026/10/03 13:05:00", "2026/10/03 13:50:00", "505"],
        // 時刻が逆転（作業時間にしない）
        &["L7", "C7", "B7", "2026/10/04 10:00:00", "2026/10/04 09:00:00", "500"],
        // 同じ鍵の2行目（§9.596）。「最初の1件を使う」なら上の L1 の時刻、「空にする」なら当てない
        &["L1", "C1", "B1", "2026/10/09 15:00:00", "2026/10/09 16:00:00", "999"],
    ];
    make_db(&folder.join("実績_ＬＳ４.sqlite3"), "BOX実績", &heads, &rows); // 設備名は全角（型の読み方が吸収すること）
    // 別の設備のファイル。L2 は LS4 の予定にあるが、こちらにしか無い（当ててはいけない）
    let other: [&[&str]; 1] = [&["L2", "C2", "B2", "2026/10/01 08:00:00", "2026/10/01 08:30:00", "500"]];
    make_db(&folder.join("実績_LS5.sqlite3"), "BOX実績", &heads, &other);
    make_db(&folder.join("実績_.sqlite3"), "BOX実績", &heads, &[]); // 設備名が空（数えない）
    std::fs::write(folder.join("メモ.txt"), "型に合わない").expect("メモ");
}

/// 完了突合の定義（`more` は差し替え）。
fn def(more: Value) -> Value {
    let keys = [("ロット番号", "ﾛｯﾄ番号"), ("鋳造番号", "鋳造番号"), ("BOX番号", "BOX番号")].map(|(l, r)| json!({"left": l, "right": r}));
    let base = json!({"id": -1, "name": "BOX実績突合（網）", "purpose": "完了突合", "left": WK, "leftTable": "", "right": AK, "rightTable": "",
                      "keys": keys, "columns": [], "prefix": "", "finishColumn": END, "startColumn": START, "finishWhen": "hit"});
    with(&base, more)
}

fn with(base: &Value, more: Value) -> Value {
    let mut out = base.clone();
    more.as_object().into_iter().flatten().for_each(|(k, v)| out[k] = v.clone());
    out
}

fn without(base: &Value, keys: &[&str]) -> Value {
    let mut out = base.clone();
    out.as_object_mut().expect("定義").retain(|k, _| !keys.contains(&k.as_str()));
    out
}

/// 予定1行（番号 `n` のロット。`L1`・`C1`・`B1` のようにそろえる）を展開した答え。
struct Ask<'a> {
    lab: &'a Lab,
    n: u32,
    knows_box: bool,
    equipment: &'a str,
    state: &'a str,
    stored: Value,
    defs: Vec<Value>,
}

impl Ask<'_> {
    fn go(self) -> Value {
        let (no, cast) = (format!("L{}", self.n), format!("C{}", self.n));
        let mut detail = json!({"lotNo": no, "castingNo": cast, "mfgMaterial": ""});
        if self.knows_box {
            detail["BOX番号"] = json!(format!("B{}", self.n));
        }
        let row = lot("X", &no).with("鋳造番号", cast).with("状態", self.state).with("実績JSON", self.stored).with("設備名", self.equipment);
        self.lab.give("defs", json!(self.defs));
        self.lab.plan("box", &[row.with("明細JSON", detail.to_string())]).expand_on(self.equipment, self.lab.now, &[])["X"].clone()
    }
}

/// 番号 `n` のロットを LS4 で、定義の差し替えだけして聞く。
fn ask(lab: &Lab, n: u32, more: Value) -> Value {
    base(lab, n, more).go()
}

fn base(lab: &Lab, n: u32, more: Value) -> Ask<'_> {
    Ask { lab, n, knows_box: true, equipment: "LS4", state: "予定", stored: Value::Null, defs: vec![def(more)] }
}

fn times(e: &Value) -> [&str; 2] {
    ["startAt", "endAt"].map(|k| e["actual"][k].as_str().unwrap_or(""))
}

fn names(v: &Value) -> Vec<&str> {
    let mut out: Vec<&str> = v.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
    out.sort_unstable();
    out
}

fn brief(e: &Value) -> String {
    json!({"state": e["state"], "actual": e["actual"], "source": e["actualSource"], "reason": e["missingReason"]}).to_string()
}

pub fn run(t: &mut Net) {
    let dir = Temp::new("boxactual");
    let (wip, folder) = (dir.at("wip.sqlite3"), dir.at("実績"));
    files(&wip, &folder);
    let lab = Lab::new("LS4", now(), "");
    lab.give("sources", json!({WK: {"path": wip, "preferred": "仕掛"}, AK: {"path": folder, "pattern": PATTERN, "preferred": ""}}));
    lab.give("work", json!(WK));
    pattern(t, &lab, &folder);
    matching(t, &lab);
    keeping(t, &lab);
    registering(t, &dir, &folder);
}

/// 1: ファイル名の型。
fn pattern(t: &mut Net, lab: &Lab, folder: &Path) {
    let got = ["実績_｛設備｝.sqlite3", "実績.sqlite3", "実績_{設備}_{設備}.sqlite3", "実績_{設備}.txt", "sub/実績_{設備}.sqlite3"].map(normalize_file_pattern);
    t.rec("型は {設備} を1つと DB の拡張子を持つものだけ（全角の括弧も読む）", got == [PATTERN, "", "", "", ""], format!("{got:?}"));
    let got = ["実績_LS4.sqlite3", "実績_ＬＳ４.SQLITE3", "実績_.sqlite3", "仕掛_LS4.sqlite3"].map(|n| equipment_of_file(PATTERN, n));
    t.rec("ファイル名から設備名を切り出す（大小・全角半角を吸収）", got == ["LS4", "LS4", "", ""], format!("{got:?}"));
    let mut got: Vec<String> = scan_pattern_folder(folder, PATTERN).into_iter().map(|f| f.0).collect();
    got.sort();
    t.rec("フォルダの中の型に合うファイルだけ数える（設備ごとに1つ）", got == ["LS4", "LS5"], format!("{got:?}"));
    let p = Ask { equipment: "LS9", ..base(lab, 1, json!({})) }.go();
    let why = p["missingReason"].as_str().unwrap_or("");
    t.rec(
        "設備のファイルが無ければ当てず、見つかった設備まで言う",
        p["state"] == "予定" && !p["actualSource"].is_object() && why.contains("LS4") && why.contains("LS5"),
        why,
    );
    let p = Ask { equipment: "ｌｓ４", ..base(lab, 1, json!({})) }.go();
    t.rec("設備名のゆれ（半角・小文字）でも、その設備の1ファイルに当たる", p["state"] == "完了", brief(&p));
}

/// 2〜5: 突き合わせ。
fn matching(t: &mut Net, lab: &Lab) {
    let plain = |n| ask(lab, n, json!({}));
    let done = |p: &Value| p["state"] == "完了";
    let p1 = plain(1);
    t.rec(
        "仕掛に残っていても、実績に当たれば完了（実績に当たったら）",
        done(&p1) && p1["finishWhen"] == "hit" && p1["missingFromWork"].is_null(),
        brief(&p1),
    );
    t.rec(
        "開始・終了の時刻が作業時間になる（分にそろえ、出どころは実績データ）",
        times(&p1) == ["2026-10-01T08:00", "2026-10-01T09:30"] && p1["actual"]["endFrom"] == "実績データ",
        brief(&p1),
    );
    t.rec("当たった行の値を持ち帰る（相手の全列）", p1["actualSource"][WEIGHT] == "512", brief(&p1));
    let p2 = plain(2);
    t.rec(
        "別の設備のファイルにだけあるロットには当てない（仕掛にあるので予定のまま）",
        p2["state"] == "予定" && p2["missingFromWork"] == false && !p2["actualSource"].is_object(),
        brief(&p2),
    );
    let p3 = plain(3);
    t.rec(
        "仕掛から消えたロットも当たれば完了・時刻つき（書式の違う日時も読む）",
        done(&p3) && times(&p3) == ["2026-10-02T10:00", "2026-10-02T11:15"],
        brief(&p3),
    );
    let p5 = Ask { knows_box: false, ..base(lab, 5, json!({})) }.go();
    t.rec("明細に BOX番号 が無ければ、いまの仕掛の行から補って当てる", done(&p5) && times(&p5)[1] == "2026-10-03T13:50", brief(&p5));
    let p7 = plain(7);
    let asks = |p: &Value| done(p) && times(p) == ["", ""] && p["timesNeeded"] == true;
    t.rec("終わりが始まりより前の時刻は作業時間にしない（完了にはする）", asks(&p7) && p7["actualSource"].is_object(), brief(&p7));
    let p8 = plain(8);
    t.rec("仕掛から消えて実績にも無いロットは今までどおり（完了・時刻は人が入れる）", asks(&p8) && !p8["actualSource"].is_object(), brief(&p8));
    let p = Ask { state: "取消", ..base(lab, 1, json!({})) }.go();
    t.rec("計画者が確定した取消は動かさない", p["state"] == "取消" && !p["actualSource"].is_object(), brief(&p));
    let p = ask(lab, 1, json!({"multi": "blank"}));
    t.rec(
        "「空にする」なら同じ鍵が2件ある行には当てない（予定のまま・理由を言う）",
        p["state"] == "予定" && !p["actualSource"].is_object() && p["missingReason"].as_str().unwrap_or("").contains("2件"),
        brief(&p),
    );
    // いまの予定で試す（内訳の数え方）は `join_master.rs` の試験表が見る（§9.786）。

    let timed = [&p1, &p3, &p5, &p7].iter().filter(|p| done(p) && !times(p).contains(&"")).count();
    let wrong = usize::from(done(&p2));
    t.rec(
        "物差し: 時刻の読める3件は全部時刻つきで完了・取り違え0件",
        timed == 3 && wrong == 0,
        format!("実績のある予定 4件のうち時刻つきで完了 {timed}件（時刻が逆転して登録しない 1件）・別の設備へ取り違え {wrong}件"),
    );
}

/// 6・10: 残す形と、予定へ残す値（§9.605）。
fn keeping(t: &mut Net, lab: &Lab) {
    // 形を作るのは `schedule_keep::take()`（単体の試験が見る）。ここは、その形を読み戻すと同じ答えになること。
    let p1 = ask(lab, 1, json!({}));
    let pay = json!({"values": p1["actualSource"], "finishedAt": p1["finishedAt"], "startedAt": p1["startedAt"], "joinName": p1["finishedBy"],
                     "finishWhen": p1["finishWhen"]});
    let kept = Ask { stored: json!(pay.to_string()), defs: vec![], ..base(lab, 1, json!({})) }.go();
    let same = ["state", "startedAt", "finishedAt", "finishWhen", "doneReason"].iter().all(|k| kept[k] == p1[k]);
    t.rec(
        "残す形に開始・完了・条件が入り、読み戻すと同じ（相手から消えても完了・時刻つきのまま）",
        same && kept["actualSourceSaved"] == true && kept["actualSource"][WEIGHT] == "512" && times(&kept) == times(&p1),
        brief(&kept),
    );
    let p = ask(lab, 3, json!({"take": "times"}));
    t.rec(
        "「開始・終了の時刻だけ」なら予定へ残す値は2列だけ（相手の列は6）",
        names(&p["actualSource"]) == [END, START] && !times(&p).contains(&""),
        brief(&p),
    );
    let some = json!({"take": "some", "columns": [WEIGHT]});
    let p = ask(lab, 3, some.clone());
    let mut want = [START, END, WEIGHT];
    want.sort_unstable();
    t.rec("「選んだ列も残す」は選んだ列に作業時間の2列をいつも足す（外せない）", names(&p["actualSource"]) == want, brief(&p));
    let heads = |more: Value| finish_column_names(&[def(more)]);
    let got = [heads(json!({"take": "times"})), heads(json!({})), heads(with(&some, json!({"prefix": "実績_"})))];
    let want = [vec![START.to_string(), END.into()], vec![], [START, END, WEIGHT].map(|n| format!("実績_{n}")).to_vec()];
    t.rec("残す値の名前は内容欄の候補になる（「すべて」は当たった行から拾う）", got == want, format!("{got:?}"));
}

/// 画面が読む、その結合の定義。
fn join(app: &mut App, find: impl Fn(&Value) -> bool) -> Vec<Value> {
    app.get(JOINS)["items"].as_array().into_iter().flatten().filter(|d| find(d)).cloned().collect()
}

/// 7〜9: 定義とデータソースの登録・できること（1台ぶんのアプリを起こして、画面の口で）。
fn registering(t: &mut Net, dir: &Temp, folder: &Path) {
    let mut app = App::new(dir.at("pc"), &[]);
    app.mode("edit");
    let j = app.post(JOINS, with(&def(json!({})), json!({"name": "網の定義", "enabled": "有効"}))).1;
    let id = j["id"].clone();
    // 直して、読み直した形（`x` に無い鍵は送らない）
    let save = |app: &mut App, x: Value| -> Value {
        if !x.is_null() {
            app.post(&format!("{JOINS}/update"), with(&x, json!({"id": id, "enabled": "有効"})));
        }
        join(app, |d| d["id"] == id).pop().unwrap_or(Value::Null)
    };
    let one = save(&mut app, Value::Null);
    let has = |d: &Value| d["startColumn"] == START && d["finishWhen"] == "hit";
    t.rec("定義は開始日時列と完了の条件を保存する", has(&one), one.to_string());
    let got = save(&mut app, without(&one, &["startColumn", "finishWhen"]));
    t.rec("送らなかった開始日時列・完了の条件は消えない（古い画面の保存）", has(&got), got.to_string());
    let got = save(&mut app, with(&one, json!({"purpose": ""})));
    let plain = got["purpose"] != "完了突合" && got["startColumn"] == "" && got["finishWhen"] == "gone";
    t.rec("完了突合でない行には開始日時列・条件を残さない", plain, got.to_string());

    let got = save(&mut app, with(&one, json!({"take": "times", "columns": [WEIGHT]})));
    t.rec("「時刻だけ」で保存すると列の並びは持たない", got["take"] == "times" && got["columns"] == json!([]), got.to_string());
    let got = save(&mut app, without(&got, &["take"]));
    t.rec("送らなかった「残す値」は消えない（古い画面の保存）", got["take"] == "times", got.to_string());
    let got = save(&mut app, with(&one, json!({"take": "some", "columns": []})));
    t.rec("「選んだ列も残す」で列を1つも選ばなければ「時刻だけ」として保存する", got["take"] == "times", got.to_string());
    let some = save(&mut app, with(&one, json!({"take": "some", "columns": [WEIGHT]})));
    t.rec("「選んだ列も残す」は列の並びを持つ", some["take"] == "some" && some["columns"] == json!([WEIGHT]), some.to_string());
    let got = save(&mut app, with(&some, json!({"purpose": ""})));
    t.rec("完了突合でない行は「残す値」を持たない（すべて）", got["take"] == "all", got.to_string());

    // 起動のたびに種をまく。3回起こしても1件（2回目からは何もしない）
    app.restart();
    app.restart();
    let list = app.get("/api/data-source-master");
    let rows: Vec<&Value> = list["items"].as_array().into_iter().flatten().filter(|r| r["filePattern"].as_str().is_some_and(|p| !p.is_empty())).collect();
    let share = r"\\Nlmsrvngy03\Read\【New】実績";
    t.rec(
        "実績の置き場は一度だけ登録（型・置き場・一覧に出さない）",
        rows.len() == 1 && rows[0]["key"] == "BOXACT" && rows[0]["filePattern"] == PATTERN && rows[0]["share"] == share && rows[0]["listed"] == false,
        format!("{rows:?}"),
    );
    let made = join(&mut app, |d| d["name"].as_str().is_some_and(|n| n.starts_with("BOX実績突合")));
    let ok = made.len() == 1 && {
        let (d, want) = (&made[0], def(json!({})));
        let pair = |d: &Value| d["keys"].as_array().into_iter().flatten().map(|k| [k["left"].clone(), k["right"].clone()]).collect::<Vec<_>>();
        d["right"] == "BOXACT" && pair(d) == pair(&want) && has(d) && d["finishColumn"] == END && d["take"] == "times"
    };
    t.rec("BOX実績の完了突合は一度だけ（3つの鍵・開始と終了の列・実績に当たったら）", ok, format!("{made:?}"));

    for d in &made {
        app.post(&format!("{JOINS}/delete"), json!({"id": d["id"]}));
    }
    app.restart();
    let back = join(&mut app, |d| d["name"].as_str().is_some_and(|n| n.starts_with("BOX実績突合")));
    t.rec("利用者が消した完了突合は、起こし直しても戻らない", !made.is_empty() && back.is_empty(), format!("{back:?}"));

    // 下見（全部の設備のファイルを読む・時刻の内訳・残す値の見本）は `join_master` の試験表が見る（§9.786）。
    let body = json!({"key": AK, "label": "網", "filePattern": PATTERN, "overridePath": folder});
    let cap = app.post("/api/data-source-master/probe", body).1["capability"].clone();
    t.rec(
        "できることの判定はフォルダを一覧するだけ（一覧には使えない・完了突合に使える）",
        cap["files"] == json!(["LS4", "LS5"]) && cap["features"]["list"]["ok"] == false && cap["features"]["finish"]["ok"] == true,
        cap.to_string(),
    );
}
