//! 画面の網のサーバーが使う、まっさらな置き場を1つ作る（§9.825）。`wavelog-nets --home <作る場所>`。
//!
//! 部品（画面・起動の並び・版）はリポジトリへのリンク、`db`・`config`・この PC の作業場所（`local/`）は毎回新しい物。種は製品の口から
//! 入れる（表の形をここへ書き写さない）。ランナーは、出来たばかりの中身を控えて1本ごとに戻す（`tests/lib/server.sh`）。

use crate::app::App;
use crate::kit::{root, until};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const EQUIPMENT: [&str; 4] = ["テスト設備A", "テスト設備B", "テスト設備C", "テスト設備D"];
/// 予定に入れる仕掛の行 (設備, 本数, 何本目から)。設計設備が合うロットだけ（§9.637）。
const PLAN: [(&str, u32, u32); 2] = [("テスト設備A", 40, 0), ("テスト設備B", 6, 40)];
/// 作る。読み取り専用の元データ（仕掛・品質・実績）はリポジトリの物をそのまま読む。
pub fn make(home: &str) {
    let home = PathBuf::from(home);
    assert!(!home.exists(), "{} がもう在ります（消してから呼ぶ）", home.display());
    let fixture = root().join("db/test_fixture");
    link_parts(&home);
    let share = home.join("share/schedule.sqlite3");
    std::fs::create_dir_all(home.join("share")).expect("共有の置き場");
    std::fs::copy(fixture.join("share/schedule.sqlite3"), &share).expect("検証用の予定");
    seed_plan(&share, &fixture.join("sikalotnow_test.sqlite3"));

    let file = |name: &str| fixture.join(name).to_string_lossy().into_owned();
    let conf = [
        ("sikalotnow_path", file("sikalotnow_test.sqlite3")),
        ("sikalotdef_path", file("sikalotdef_test.sqlite3")),
        ("sikalotact_path", file("sikalotact_test.sqlite3")),
        ("schedule_share_path", share.to_string_lossy().into_owned()),
    ];
    let mut a = App::new(home, &conf.each_ref().map(|(k, v)| (*k, v.as_str())));
    a.settled();
    let on = Sql::Integer(1);
    a.row(&[
        ("スケジュール可否", on.clone()),
        ("現場段取り可否", on),
        ("現場段取り対象設備", Sql::Text(EQUIPMENT[0].into())),
        ("権限区分", Sql::Text("開発者".into())),
    ]);
    a.mode("edit");
    // 画面が最初に触ったときに作られる表を、先に作らせる。後から作られると、控えへ戻したときに「作った」と覚えているアプリの前から表が消える
    for r in wavelog_core::routes::ROUTES.iter().filter(|r| r.method == "GET") {
        a.call("GET", r.path, Value::Null); // 引数の要る口は 400 で断られるだけ
    }
    drop_startup_joins(&a.master());
    seed_master(&mut a);
    // 完了突合の1件は、実績の元が在る端末の起動が作る
    a.conf("__finish_join_migrated__", None);
    a.restart();
    let made = |c: Connection| c.query_row("SELECT COUNT(*) FROM [クエリ結合マスタ]", [], |r| r.get::<_, i64>(0)).is_ok_and(|n| n == 1);
    assert!(until(|| made(a.master())), "完了突合が出来ない");
}

/// `db`・`config` のほかは、リポジトリの直下の物をそのまま見せる。
fn link_parts(home: &Path) {
    std::fs::create_dir_all(home.join("config")).expect("置き場");
    for e in std::fs::read_dir(root()).expect("リポジトリの直下").flatten() {
        if e.file_name() != "db" && e.file_name() != "config" {
            std::os::unix::fs::symlink(e.path(), home.join(e.file_name())).expect("リンク");
        }
    }
    for e in std::fs::read_dir(root().join("config")).into_iter().flatten().flatten().filter(|e| e.file_name() != "local.json") {
        std::os::unix::fs::symlink(e.path(), home.join("config").join(e.file_name())).expect("リンク");
    }
}

/// 予定の種: 仕掛の先頭から順に。画面から入れたときと同じ形（残仕掛設備ｺｰｽを明細に持つ＝作業可否を行だけで判定できる）。
fn seed_plan(share: &Path, work: &Path) {
    let c = Connection::open(share).expect("共有の予定");
    c.execute("ATTACH DATABASE ? AS src", [work.to_string_lossy()]).expect("仕掛");
    c.execute_batch("DELETE FROM [作業予定]; DELETE FROM sqlite_sequence WHERE name='作業予定'").expect("空へ");
    for (equipment, count, from) in PLAN {
        c.execute(
            "INSERT INTO [作業予定] ([設備名],[表示順],[種別],[ロット番号],[検査番号],[鋳造番号],[予定名称],[明細JSON],[状態],[有効],\
             [登録者ID],[更新者ID],[登録日時],[更新日時]) \
             SELECT ?1, row_number() OVER (ORDER BY [ロット番号]), '作業', [ロット番号], [検査番号], [鋳造番号], '', \
             json_object('lotNo',[ロット番号],'castingNo',[鋳造番号],'mfgMaterial',[製造材質],'mfgTemper',[製造調質],\
             'purposeName',[用途名],'residualCourse',[残仕掛設備ｺｰｽ],'残仕掛設備ｺｰｽ',[残仕掛設備ｺｰｽ]), \
             '予定', -1, 'fixture', 'fixture', datetime('now'), datetime('now') \
             FROM src.[仕掛] ORDER BY [ロット番号] LIMIT ?2 OFFSET ?3",
            rusqlite::params![equipment, count, from],
        )
        .expect("予定の種");
    }
}

fn put(a: &mut App, path: &str, body: Value) {
    let (code, j) = a.post(&format!("/api/{path}"), body);
    assert!((200..300).contains(&code), "{path}: {code} {j}");
}

fn seed_master(a: &mut App) {
    for (i, name) in EQUIPMENT.iter().enumerate() {
        put(a, "equipment-master", json!({"name": name, "order": (i + 1) * 10, "user_id": "fixture"}));
    }
    let segment =
        |(name, start, end, shift): (&str, &str, &str, Value)| json!({"name": name, "start": start, "end": end, "dayOffset": shift});
    let day =
        [("1直", "07:00", "15:00", Value::Null), ("2直", "15:00", "23:00", Value::Null), ("3直", "23:00", "07:00", json!(-1))].map(segment);
    put(
        a,
        "schedule/shift-pattern-master",
        json!({"name": "交替勤務(1,2,3直)", "equipment": EQUIPMENT, "segments": day, "user_id": "fixture"}),
    );
    let people: Vec<String> = (1..30).map(|i| format!("作業者{i:02}")).collect();
    let gauges = |v: [&str; 3]| v.map(String::from).to_vec();
    for (name, values) in [
        ("オペレータ", people),
        ("スプール", gauges(["大", "中", "小"])),
        ("板厚測定器", gauges(["マイクロメータ", "ノギス", "非接触"])),
        ("板幅測定器", gauges(["ノギス", "スケール", "非接触"])),
    ] {
        for (i, value) in values.iter().enumerate() {
            put(a, "operation-choice-master", json!({"name": name, "value": value, "order": (i + 1) * 10, "user_id": "fixture"}));
        }
    }
    for (category, name, minutes) in [("段取り", "段取り替え", 45), ("", "刃の研磨", 30), ("", "清掃", 15)] {
        let body = json!({"equipment": EQUIPMENT[0], "category": category, "name": name, "standardMinutes": minutes, "user_id": "fixture"});
        put(a, "schedule/stop-reason-master", body);
    }
    // 役割「実績」の元。設定の `sikalotact_path` を読むので、RNE は名乗らない（名乗ると「今すぐ抽出」が元のファイルを探しに行く）
    let actual = json!({"key": "SIKALOTACT", "label": "実績", "purpose": "実績", "table": "実績", "preferred": "実績", "order": 30, "user_id": "fixture"});
    put(a, "data-source-master", actual);
}

/// 起動が1度だけ登録する、実績の置き場と BOX 実績の完了突合を外す（目印は残るので作り直されない）。画面の網は「完了突合は1件・
/// 社内の共有は無い」所から始まる。登録そのものは `test_boxactual` が見る。
fn drop_startup_joins(c: &Connection) {
    let rows = [("クエリ結合マスタ", "migrate:box-actual"), ("データソースマスタ", "migrate:actual-folder")];
    let gone = rows.map(|(table, by)| c.execute(&format!("DELETE FROM [{table}] WHERE [登録者ID]=?"), [by]).expect("起動の登録"));
    assert!(gone == [1, 1], "起動が登録した行が違う: {gone:?}");
}
