//! ロールマスタの Excel 持ち出し・取り込みと、まとめて消す・入れ替える（§9.240・§9.246・§9.251・§9.257）。
//!
//! 見分け方（6つの鍵）・見出し・飛ばす理由の1つ1つは `roll.rs` の単体の試験が、Excel が吐く形は `xlsx_read.rs` の試験が見る。ここは画面と
//! 同じ口で、**書き出す → 直す → 下見 → 取り込む** を通す: 無効の行も先頭ゼロも往復で消えない／鍵の列（径・接触面・備考）を書き直した行は
//! 上書きでなく追加と言う／下見は1件も書かず、言った件数と実際が同じ／読めない行があるあいだは入れ替えない／消す範囲に既定を持たない。

use crate::app::{url, App};
use crate::kit::{Net, Temp};
use serde_json::{json, Value};
use wavelog_core::xlsx::write_sheet;
use wavelog_core::xlsx_read::read_sheet;

const ROLL: &str = "/api/roll-master";
const A: &str = "テスト設備A";
const B: &str = "テスト設備B";

pub fn run(t: &mut Net) {
    let dir = Temp::new("rollio");
    let mut a = App::new(dir.at("a"), &[]);
    a.mode("edit");
    for name in [A, B, "テスト設備C"] {
        a.post("/api/equipment-master", json!({"name": name}));
    }
    for (eq, name, more) in [
        (A, "R1", json!({"diaMax": 250, "diaMin": 200, "refNo": "007", "entryPos": "入側"})),
        (B, "R1", json!({"diaMax": 100})),
        (A, "使わない", json!({"diaMax": 111, "enabledText": "無効"})),
    ] {
        add(&mut a, eq, name, more);
    }
    let head = export(t, &mut a);
    import(t, &mut a, &head);
    keys(t, &mut a, &head);
    refuse(t, &mut a, &head);
    replace(t, &mut a, &head);
    wipe(t, &mut a);
}

fn add(a: &mut App, eq: &str, name: &str, more: Value) {
    let mut b = json!({"equipment": eq, "name": name});
    b.as_object_mut().expect("本文").extend(more.as_object().expect("値").clone());
    let (code, j) = a.post(ROLL, b);
    assert!(code == 200, "ロール {name}: {j}");
}

/// 登録してあるロール（名前で絞る・空なら全部）。
fn rolls(a: &mut App, name: &str) -> Vec<Value> {
    a.get(ROLL)["items"].as_array().into_iter().flatten().filter(|x| name.is_empty() || x["name"] == name).cloned().collect()
}

/// 書き出したファイル（見出しが先頭）。
fn sheet(a: &mut App, path: &str) -> (String, Vec<Vec<String>>) {
    let j = a.get(path);
    let bytes: Vec<u8> = j["file"].as_array().into_iter().flatten().map(|b| b.as_u64().expect("1バイト") as u8).collect();
    let rows = read_sheet(&bytes, 1000).unwrap_or_else(|e| panic!("書き出したファイル: {}", e.0)).rows;
    (j["name"].as_str().unwrap_or("").to_string(), rows)
}

fn export(t: &mut Net, a: &mut App) -> Vec<String> {
    let (name, rows) = sheet(a, "/api/roll-master/export");
    t.rec("書き出しは、名前の付いた添付で届く", name.starts_with("attachment") && name.ends_with(".xlsx"), &name);
    let head = rows[0].clone();
    let at = |h: &str| head.iter().position(|x| x == h).unwrap_or_else(|| panic!("見出し {h}"));
    let of = |eq: &str, name: &str, h: &str| {
        let hit = rows.iter().find(|r| r[at("設備名")] == eq && r[at("ロール名")] == name);
        hit.and_then(|r| r.get(at(h)).cloned()).unwrap_or_default()
    };
    t.rec("内部の番号の列は運ばない", !head.iter().any(|h| h.contains("ID")), head.join("・"));
    let kept = of(A, "使わない", "有効") == "無効" && of(A, "R1", "基準番号") == "007" && of(B, "R1", "ロール径MAX") == "100.0";
    t.rec("無効の行も・先頭ゼロも・設備違いの同じ名前も書き出す", kept, format!("{:?}", rows));
    let (_, one) = sheet(a, &url("/api/roll-master/export", &[("equipment", B)]));
    t.rec("設備を決めると、その設備だけ書き出す", one.len() == 2 && one[1][at("設備名")] == B, one.len().to_string());
    head
}

/// 書き出した見出しの形の行（決めた列だけ値を持つ）。
type Line<'a> = &'a [(&'a str, &'a str)];

/// 取り込む（`more` は `apply`・`replace`）。
fn send(a: &mut App, head: &[String], lines: &[Line], more: Value) -> (i64, Value) {
    let cell = |l: Line, h: &str| json!(l.iter().find(|(k, _)| *k == h).map_or("", |(_, v)| *v));
    let rows: Vec<Vec<Value>> = lines.iter().map(|l| head.iter().map(|h| cell(l, h)).collect()).collect();
    let names: Vec<Value> = head.iter().map(|h| json!(h)).collect();
    let file = write_sheet(&names, &rows, None, "ロール").unwrap_or_else(|_| panic!("試しのファイル"));
    let mut b = json!({"fileBase64": base64(&file)});
    b.as_object_mut().expect("本文").extend(more.as_object().expect("指定").clone());
    a.post("/api/roll-master/import", b)
}

fn base64(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let four = |c: &[u8]| {
        let n = c.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - c.len()));
        (0..4).map(|i| if i <= c.len() { SET[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' }).collect::<String>()
    };
    data.chunks(3).map(four).collect()
}

fn count(j: &Value) -> [i64; 2] {
    ["add", "update"].map(|k| j[k].as_i64().unwrap_or(-1))
}

fn import(t: &mut Net, a: &mut App, head: &[String]) {
    let lines: [Line; 2] = [
        &[("設備名", A), ("ロール名", "R1"), ("ロール径MAX", "250"), ("ロール径MIN", "200"), ("基準番号", "008")],
        &[("設備名", A), ("ロール名", "新しい"), ("ロール径MAX", "300")],
    ];
    let before = rolls(a, "");
    let (code, dry) = send(a, head, &lines, json!({}));
    let told = code == 200 && dry["dryRun"] == true && count(&dry) == [1, 1];
    t.rec("何も言わない取り込みは下見（追加1・上書き1と言い、1件も書かない）", told && rolls(a, "") == before, dry.to_string());
    let (code, done) = send(a, head, &lines, json!({"apply": true}));
    let one = rolls(a, "R1").into_iter().find(|x| x["equipment"] == A).unwrap_or_default();
    let ok = code == 200 && done["saved"] == 2 && one["refNo"] == "008" && rolls(a, "新しい").len() == 1;
    t.rec("取り込むと、下見の件数のとおりに入る", ok, done.to_string());
    t.rec("別の設備の同じ名前には触らない", rolls(a, "R1").iter().any(|x| x["equipment"] == B && x["diaMax"] == 100.0), "");
}

/// 鍵の列（接触面・径・備考）が違えば別のロール（§9.246・§9.257）。
fn keys(t: &mut Net, a: &mut App, head: &[String]) {
    let lines: [Line; 5] = [
        &[("設備名", A), ("ロール名", "面"), ("接触面", "上"), ("ロール径MAX", "101"), ("基準番号", "1")],
        &[("設備名", A), ("ロール名", "面"), ("接触面", "下"), ("ロール径MAX", "101"), ("基準番号", "2")],
        &[("設備名", A), ("ロール名", "面"), ("接触面", "上下"), ("ロール径MAX", "101"), ("基準番号", "3")],
        &[("設備名", A), ("ロール名", "面"), ("接触面", "上"), ("ロール径MAX", "999"), ("基準番号", "4")],
        &[("設備名", A), ("ロール名", "面"), ("接触面", "上"), ("ロール径MAX", "101"), ("備考", "予備"), ("基準番号", "5")],
    ];
    let (_, first) = send(a, head, &lines, json!({"apply": true}));
    let mut refs: Vec<String> = rolls(a, "面").iter().map(|x| x["refNo"].as_str().unwrap_or("").to_string()).collect();
    refs.sort();
    t.rec("接触面・径・備考のどれかが違えば、別のロールとして残る", count(&first) == [5, 0] && refs == ["1", "2", "3", "4", "5"], format!("{refs:?}"));
    let (_, again) = send(a, head, &lines, json!({"apply": true}));
    t.rec("同じファイルをもう一度取り込んでも増えない", count(&again) == [0, 5] && rolls(a, "面").len() == 5, again.to_string());
    let short: Vec<String> = ["設備名", "ロール名", "基準番号"].map(String::from).to_vec();
    let (_, j) = send(a, &short, &[&[("設備名", A), ("ロール名", "面"), ("基準番号", "NG")]], json!({"apply": true}));
    let kept = rolls(a, "面").iter().all(|x| x["refNo"] != "NG");
    t.rec("鍵の列の無いシートは、どれを直すか決められない行を書かない", j["saved"] == 0 && kept, j["skipped"].to_string());
    add(a, A, "未分類", json!({"diaMax": 10}));
    let (_, j) = send(a, head, &[&[("設備名", A), ("ロール名", "未分類"), ("接触面", "上"), ("ロール径MAX", "10")]], json!({"apply": true}));
    let now = rolls(a, "未分類");
    t.rec("接触面が空の行には書き足す（二重にしない）", count(&j) == [0, 1] && now.len() == 1 && now[0]["contactFace"] == "上", j.to_string());
}

fn refuse(t: &mut Net, a: &mut App, head: &[String]) {
    let before = rolls(a, "");
    let bad: [Line; 5] = [
        &[("ロール名", "x")],
        &[("設備名", "存在しない設備"), ("ロール名", "x")],
        &[("設備名", A)],
        &[("設備名", A), ("ロール名", "x"), ("ロール径MAX", "あいう")],
        &[("設備名", A), ("ロール名", "x"), ("ロール径MAX", "100"), ("ロール径MIN", "200")],
    ];
    let (_, j) = send(a, head, &bad, json!({}));
    let list = j["skipped"].as_array().cloned().unwrap_or_default();
    let told = list.iter().all(|x| x["row"].is_i64() && x["why"].as_str().is_some_and(|w| !w.is_empty()));
    t.rec("読めない行は、行番号と理由をつけて全部返す", list.len() == 5 && told, j["skipped"].to_string());
    let (none, _) = send(a, &["よくわからない列".to_string()], &[], json!({}));
    let (junk, j) = a.post("/api/roll-master/import", json!({"fileBase64": base64(b"not a zip")}));
    let (empty, _) = a.post("/api/roll-master/import", json!({}));
    let why = j["error"].as_str().unwrap_or("").to_string();
    t.rec("見出しの違う・Excel でない・無いファイルは断る", [none, junk, empty] == [400; 3] && why.contains("xlsx"), why);
    t.rec("断ったあいだ、1件も変わっていない", rolls(a, "") == before, "");
}

/// ファイルの内容そのものに入れ替える（§9.251）。
fn replace(t: &mut Net, a: &mut App, head: &[String]) {
    let keep: Line = &[("設備名", A), ("ロール名", "R1"), ("ロール径MAX", "250"), ("ロール径MIN", "200"), ("基準番号", "入替")];
    let bad: [Line; 2] = [keep, &[("設備名", "居ない設備"), ("ロール名", "x")]];
    let before = rolls(a, "");
    let (_, dry) = send(a, head, &bad, json!({"replace": "file"}));
    let (code, _) = send(a, head, &bad, json!({"replace": "file", "apply": true}));
    t.rec("読めない行があるあいだは、入れ替えない", !dry["blocked"].is_null() && code == 400 && rolls(a, "") == before, dry["blocked"].to_string());
    let gone = before.iter().filter(|x| x["equipment"] == A).count() as i64 - 1;
    let (_, dry) = send(a, head, &[keep], json!({"replace": "file"}));
    let (_, done) = send(a, head, &[keep], json!({"replace": "file", "apply": true}));
    let left: Vec<(String, String)> = rolls(a, "").iter().map(|x| (x["equipment"].to_string(), x["refNo"].to_string())).collect();
    let ok = gone > 3 && dry["removeCount"] == gone && done["removed"] == gone;
    t.rec("入れ替えで消える件数は、下見と同じ", ok, format!("{gone} {} {}", dry["removeCount"], done["removed"]));
    let want = [(format!("{A:?}"), "\"入替\"".to_string()), (format!("{B:?}"), "\"\"".to_string())];
    t.rec("残るのは、ファイルの行と、ファイルに無い設備の行だけ", left == want, format!("{left:?}"));
}

/// まとめて消す（§9.251）。
fn wipe(t: &mut Net, a: &mut App) {
    let all = |more: Value| ("/api/roll-master/delete-all", more);
    let post = |a: &mut App, (path, b): (&str, Value)| a.post(path, b);
    let (code, dry) = post(a, all(json!({"scope": "all"})));
    let named = dry["names"].as_array().is_some_and(|n| n.len() == 2) && dry["byEquipment"].as_array().is_some_and(|n| n.len() == 2);
    t.rec("何も言わない全削除は下見（名前と設備ごとの数を言い、消さない）", code == 200 && dry["dryRun"] == true && named && rolls(a, "").len() == 2, dry.to_string());
    let (none, _) = post(a, all(json!({"apply": true})));
    let (lost, _) = post(a, all(json!({"scope": "equipment", "apply": true})));
    t.rec("範囲や設備を選んでいなければ、消さずに断る", [none, lost] == [400, 400] && rolls(a, "").len() == 2, format!("{none} {lost}"));
    // 設備の入っていない行（前の版が移し損ねた物）は、ファイルで表せないので入れ替えでは消えず、名指しで消せる
    let c = a.master();
    c.execute("INSERT INTO [ロールマスタ] ([設備名],[ロール名],[ロール径MAX],[有効]) VALUES ('','設備なし',77,-1)", []).expect("前の版の行");
    drop(c);
    let (_, j) = post(a, all(json!({"scope": "equipment", "equipment": B, "apply": true})));
    let left: Vec<String> = rolls(a, "").iter().map(|x| x["equipment"].as_str().unwrap_or("").to_string()).collect();
    t.rec("設備を1つ選ぶと、その設備のロールだけが消える", left.len() == 2 && !left.contains(&B.to_string()), j["message"].to_string());
    let (_, j) = post(a, all(json!({"scope": "equipment", "equipment": "", "apply": true})));
    t.rec("設備の入っていない行も、名指しで消せる", rolls(a, "設備なし").is_empty() && rolls(a, "").len() == 1, j["message"].to_string());
}
