//! 同じロットを見分ける決まり（ロットの見分け方・§9.612）。
//!
//! 利用者の指示: 「過去の完了ロットと同じ番号が来たら同じロットナンバーを表示できない可能性もあるので条件も、ロット番号、鋳造番号、
//! 製造材質、BOX番号といった組み合わせかつ複数回同一工程を通るものでも正しくスケジューリングで区別できるようにしたい」。
//! 答え: 「区別の列も設定で選ぶ」（鍵の列の組と、回数を見分ける列の両方を設定で選ぶ）。
//!
//! 物差し（**直す前にも同じ材料で測った**・前の値は §9.612）:
//!  L1. 同じロットを2回目に組んだ予定は、1回目の測定の記録で「完了」にならない（予定のまま）
//!  L2. 2回目の記録が来たら、1回目の予定は1回目の記録・2回目の予定は2回目の記録に当たる（1件の記録は1本の予定にだけ）
//!  L3. 既定は ロット番号・鋳造番号・製造材質
//!  L4. 鍵の列はデータソース（役割「仕掛」）の行で変えられる（BOX番号を足す・区別の列を足す）
//!  L5. 鍵は書き方の違いを同じと読む（全角・半角・大小・前後の空白）・区別の列の値が違えば別の回
//!  L6. 予定の行は鍵（`lotKey`）を持ち、仕掛一覧の行（`__lotKey`）も同じ1箇所で作る（画面は鍵を作らない）
//!  L7. 変える口: 役割「仕掛」の行の1列へ書く・閲覧モードでは断る・既定と同じなら空で残す

use crate::app::App;
use crate::kit::{Net, Temp};
use crate::plan_lab::{lot, mins, now, record, stamp, Lab};
use chrono::NaiveDateTime;
use serde_json::{json, Map, Value};
use wavelog_core::lot_identity::{key_of, parse};

const EQ: &str = "見分け試験設備";
const DEFAULT: [&str; 3] = ["ロット番号", "鋳造番号", "製造材質"];
const PATH: &str = "/api/schedule/lot-identity";

fn row(v: Value) -> Map<String, Value> {
    v.as_object().cloned().expect("行")
}

fn key(v: Value, conf: &Value) -> String {
    key_of(&row(v), &parse(conf))
}

/// 作った時刻も持つ記録（50分の作業）。
fn made(id: &str, start: NaiveDateTime) -> Value {
    let mut r = record(id, "LX", start, Some(start + mins(50)), EQ);
    let mut p: Value = serde_json::from_str(r["payload"].as_str().unwrap_or("")).expect("記録の中身");
    p["createdAt"] = json!(crate::plan_lab::iso(start));
    r["payload"] = json!(p.to_string());
    r
}

pub fn run(t: &mut Net) {
    rows(t);
    door(t);
}

fn rows(t: &mut Net) {
    let now = now();
    let (first, second) = (now - mins(3 * 24 * 60), now - mins(5 * 60)); // 1回目を組んだ・2回目を組んだ
    let lab = Lab::new(EQ, now, "");
    let of = |k: &str, at| lot(k, "LX").with("登録日時", stamp(at));
    let c = lab.plan("l1", &[of("A1", first), of("A2", second)]);
    let r1 = made("r1", first + mins(120));

    let by = c.expand_with(now, std::slice::from_ref(&r1));
    let got = (by.state("A1"), by.state("A2"));
    t.rec("L1: 同じロットの2回目の予定は、1回目の記録で完了にならない（予定のまま）", got == ("完了", "予定"), format!("{got:?}"));

    let both = c.expand_with(now, &[r1, made("r2", second + mins(60))]);
    let got = [&both["A1"]["actualRecordId"], &both["A2"]["actualRecordId"]];
    t.rec("L2: 1回目の予定は1回目の記録・2回目の予定は2回目の記録に当たる", got == ["r1", "r2"], format!("{got:?}"));

    let ident = parse(&Value::Null);
    let plain = ident.keys == DEFAULT && ident.pass.is_empty() && ident.is_default;
    t.rec("L3: 見分け方の既定は ロット番号・鋳造番号・製造材質", plain, format!("{:?} {:?}", ident.keys, ident.pass));

    let raw = json!({"keys": ["ロット番号", "鋳造番号", "製造材質", "BOX番号"], "pass": ["前工程実績_作業終了_日付"]});
    let conf = parse(&raw);
    let kept = json!({"keys": conf.keys, "pass": conf.pass}) == raw;
    t.rec("L4: 鍵の列に BOX番号・区別の列を足せる（並びを保つ）", kept, format!("{:?} {:?}", conf.keys, conf.pass));
    let one = |lot: &str, cast: &str, bx: &str, day: &str| {
        key(json!({"ロット番号": lot, "鋳造番号": cast, "製造材質": "A5052", "BOX番号": bx, "前工程実績_作業終了_日付": day}), &raw)
    };
    let (a, b) = (one("ｌｘ１ ", "c1", "B7", "2026-10-01"), one("LX1", "C1", "B7", "2026-10-01"));
    t.rec("L5: 全角・半角・大小・前後の空白の違いは同じロット", a == b && !a.is_empty(), format!("{a} ／ {b}"));
    let (c_, d) = (one("LX1", "C1", "B7", "2026-10-14"), one("LX1", "C1", "B8", "2026-10-01"));
    t.rec("L5: 区別の列（前工程の終了日）が違えば別の回・BOX番号が違えば別のロット", b != c_ && b != d, format!("{b} ／ {c_} ／ {d}"));
    let half = parse(&json!({"pass": ["前工程実績_作業終了_日付"]}));
    let ok = half.keys == DEFAULT && half.pass.len() == 1 && !half.is_default;
    t.rec("L4: 区別の列だけ決めたら、鍵は既定のまま・「既定」とは言わない", ok, format!("{:?} {:?} {}", half.keys, half.pass, half.is_default));
    let bad = parse(&json!("壊れた{"));
    t.rec("L4: 読めない設定は既定へ倒し、理由を言う", bad.keys == DEFAULT && !bad.note.is_empty(), &bad.note);

    let plan = by["A2"]["lotKey"].as_str().unwrap_or("");
    t.rec("L6: 予定の行は鍵（lotKey）を持つ", !plan.is_empty(), plan);
    let keys = [
        json!({"ロット番号": "ｌｘ", "鋳造番号": "ｃlx", "製造材質": " a5052"}),
        json!({"ﾛｯﾄ番号": "LX", "CYNO": "CLX", "LTA": "A5052"}),
        json!({"ロット番号": ""}),
    ]
    .map(|r| key(r, &Value::Null));
    t.rec(
        "L6: 仕掛の行の鍵（一覧の応答の __lotKey）は予定の行と同じ作り方（別名の列でも同じ・ロット番号が空なら鍵なし）",
        keys[0] == plan && keys[1] == plan && keys[2].is_empty(),
        format!("{keys:?}"),
    );
}

/// 役割「仕掛」の行に残った値と、だれが変えたか。
fn saved(app: &App) -> (String, String) {
    let sql = "SELECT COALESCE([ロット識別JSON],''),COALESCE([更新者ID],'') FROM [データソースマスタ] WHERE [役割]='仕掛'";
    app.master().query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).expect("仕掛の行")
}

/// L7: 画面の口（1台ぶんのアプリを実際に起こす）。
fn door(t: &mut Net) {
    let dir = Temp::new("lotident");
    let mut app = App::new(dir.at("pc"), &[]);
    app.mode("edit");
    let g = app.get(PATH);
    t.rec(
        "L7: 決めていなければ既定を答え、変えられる端末だと言う",
        g["identity"] == json!({"keys": DEFAULT, "pass": [], "note": "", "isDefault": true})
            && g["defaults"] == json!(DEFAULT)
            && g["canSet"] == true
            && g["deniedReason"] == "",
        g.to_string(),
    );
    app.mode("schedule"); // 作業スケジュールの画面から変える
    let want = json!({"keys": ["ロット番号", "BOX番号"], "pass": ["前工程実績_作業終了_日付"]});
    let mut body = want.clone();
    body["user_id"] = json!("taro");
    let (code, p) = app.post(PATH, body);
    let mut full = want.clone();
    (full["note"], full["isDefault"]) = (json!(""), json!(false));
    let now = app.get(PATH)["identity"].clone();
    t.rec("L7: スケジュールモードから変えられ、すぐ効く", code == 200 && p["identity"] == full && now == full, p.to_string());
    let kept = saved(&app);
    let same = serde_json::from_str::<Value>(&kept.0).ok() == Some(want);
    t.rec("L7: 役割「仕掛」の行の1列に、だれが変えたかと一緒に残る", same && kept.1 == "taro", format!("{kept:?}"));
    app.mode("view");
    let (code, p) = app.post(PATH, json!({"keys": ["X"]}));
    t.rec("L7: 閲覧モードでは断り、書かない", code == 403 && saved(&app) == kept, format!("{code} {p}"));
    app.mode("edit");
    let (code, p) = app.post(PATH, json!({"keys": []})); // 送られてこない項目が在っても止まらない
    let empty = saved(&app).0.is_empty();
    t.rec("L7: 空で保存すると既定へ戻る（空で残す）", code == 200 && p["identity"]["isDefault"] == true && empty, p.to_string());
}
