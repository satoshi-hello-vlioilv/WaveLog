//! 権限区分「設備作業者」とマスタ編集の段（§9.322）・表示列の編集の段（§9.512）。
//!
//! 利用者の指示: ①権限区分に**設備作業者**を足す。測定の実績登録はできるが、マスタ類は表示せず触れない。ただし測定画面からの間接登録は
//! 許す。②**マスタ編集**（非表示／閲覧のみ／部分的編集可／編集可）を足す。③**権限区分以上の権限は付与できない**。④区分の変更は
//! **より上位の人から**だけで、自分の区分は自分で触れない。全部の組合せは試験表（`roles`・`edit_levels`）が見るので、ここは決まりを
//! 1行ずつ名指しし、動いているアプリが本当にその判定を通っていることと、列の欠けた古いマスタでも権限を読めることを見る。

use crate::app::App;
use crate::kit::{Net, Temp};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};
use wavelog_core::access_repo::permission_flags;
use wavelog_core::edit_levels::{
    column_edit_can, column_edit_check, master_edit_can, master_edit_cap, master_edit_check, master_edit_effective, master_edit_options,
    master_write_check, master_write_scope, normalize_column_edit, COLUMN_FULL, COLUMN_NONE, COLUMN_SELF, MASTER_FULL as FULL,
    MASTER_HIDDEN as HIDE, MASTER_PARTIAL as PART, MASTER_VIEW as VIEW,
};
use wavelog_core::roles::{default_permission_flags, normalize_role, role_can, role_change_decide, role_rank, DEVELOPER, MAINTAINER, OPERATOR, USER};

fn v(s: &str) -> Value {
    json!(s)
}

/// その区分・段の端末が、その書く口（`束.名前`）を通れるか。
fn write(role: &str, level: &str, door: &str) -> (bool, String) {
    let blueprint = door.split('.').next().unwrap_or("");
    master_write_check(&v(role), &v(level), &v(blueprint), &v(door))
}

fn levels(t: &mut Net) {
    let rank = |r: &str| role_rank(&v(r));
    let order = rank(OPERATOR) < rank(USER) && rank(USER) < rank(MAINTAINER) && rank(MAINTAINER) < rank(DEVELOPER);
    t.rec("区分は4つで、設備作業者がいちばん下", order, "");
    t.rec("知らない綴り・空欄は一般ユーザー", ["", "工長"].iter().all(|x| normalize_role(&v(x)) == USER), "");
    let only = master_edit_options(&v(OPERATOR));
    t.rec("設備作業者の上限は「非表示」（マスタ類は出さない）", master_edit_cap(&v(OPERATOR)) == HIDE && only == [HIDE], only.join("・"));
    let rest = [DEVELOPER, MAINTAINER, USER].iter().all(|r| master_edit_cap(&v(r)) == FULL);
    t.rec("残る3区分の上限は「編集可」（触っていない端末の見え方を変えない）", rest, "");
    let real = |role: &str, saved: &str| master_edit_effective(&v(role), &v(saved));
    t.rec("保存値が上限を超えても、効くのは上限まで", real(OPERATOR, FULL) == HIDE && real(USER, PART) == PART, "");
    t.rec("空欄の保存値は「編集可」（登録の無い端末と同じ）", real(USER, "") == FULL, "");

    let can = |level: &str, action: &str, scope: &str| master_edit_can(&v(level), action, &v(scope));
    let want = [(HIDE, [false; 3]), (VIEW, [true, false, false]), (PART, [true, true, false]), (FULL, [true; 3])];
    let bad = want.iter().filter(|(l, w)| [can(l, "open", "field"), can(l, "write", "field"), can(l, "write", "admin")] != *w);
    t.none("4段が「開く／現場のマスタへ書く／管理のマスタへ書く」を言い分ける", &bad.map(|(l, _)| l.to_string()).collect::<Vec<_>>(), 4);
}

fn doors(t: &mut Net) {
    let no = write(USER, PART, "masters.access_permission_master_update");
    t.rec("部分的編集可は、現場のマスタだけ書ける", write(USER, PART, "masters.operation_item_register").0 && !no.0, no.1);
    let admin = ["path_config", "master_tables", "cleanup", "rne"].iter().all(|b| master_write_scope(&v(b), &v(&format!("{b}.x"))) == "admin");
    t.rec("共通設定・データ接続・掃除・生データは管理のマスタ", admin, "");
    // 閉じると、閲覧のみの端末で列幅ひとつ直せなくなる
    let look = ["column_layout_master_save", "display_rule_master_save", "filter_preset_register", "sort_preset_register", "list_view_master_save", "schedule_content_master_save"];
    let shut: Vec<String> = look.iter().filter(|e| !write(USER, VIEW, &format!("masters.{e}")).0).map(|e| e.to_string()).collect();
    t.none("画面の見せ方（列・絞り込み・並べ替え）は段の対象外", &shut, 6);
    let inline = write(OPERATOR, HIDE, "masters.operation_choice_register").0 && !write(OPERATOR, HIDE, "masters.operation_choice_delete").0;
    t.rec("測定画面からの間接登録だけは段を素通りする", inline && role_can(&v(OPERATOR), "choice:inline-add", &v("")), "");
    t.rec("知らないマスタの口も既定で塞がる（新しいマスタで黙って穴が空かない）", !write(USER, VIEW, "masters.this_endpoint_does_not_exist").0, "");
    let other = write(OPERATOR, HIDE, "measurement.backup").0 && write(OPERATOR, HIDE, "schedule.plan_add").0;
    t.rec("マスタ以外には掛からない（測定・作業予定）", other, "");
}

fn grants(t: &mut Net) {
    let no = master_edit_check(&v(OPERATOR), &v(FULL));
    let fine = master_edit_check(&v(OPERATOR), &v(HIDE)).0 && master_edit_check(&v(USER), &v(FULL)).0;
    t.rec("設備作業者に「編集可」は与えられない（理由を書く）・上限までなら通る", !no.0 && no.1.contains("上限") && fine, no.1);
    let give = |me: &str, to: &str| role_can(&v(me), "role:grant", &v(to));
    let below = give(USER, OPERATOR) && !give(USER, USER) && !give(MAINTAINER, MAINTAINER) && give(MAINTAINER, USER);
    t.rec("与えられるのは自分より下位だけ（同格は不可）", below, "");
    t.rec("開発者だけは制限なし（開発者の行を誰も直せない行き止まりを作らない）", give(DEVELOPER, DEVELOPER), "");
    t.rec("設備作業者は誰の区分も変えられない", ![DEVELOPER, MAINTAINER, USER, OPERATOR].iter().any(|r| give(OPERATOR, r)), "");

    let none = default_permission_flags();
    let first = |has_admin: bool| {
        let (login, pc, id) = (v("nobody"), v("PC-X"), Value::Null);
        role_change_decide(&none, || has_admin, (&login, &pc), &v(USER), &v(DEVELOPER), (&id, &v("someone"), &v("PC-Y")))
    };
    let (open, shut) = (first(false), first(true));
    t.rec("管理者が1人も居なければ最初の開発者を作れ、1人でも居ればその道は閉じる", open.0 && !shut.0, shut.1);
}

/// 読み取り専用の接続で、あとの版で足した列が無いマスタ。利用者の報告「開発者権限なのに、スケジュールモードへの切り替えができなく
/// なりました」——1列でも無いと失敗して、**黙って既定（スケジュール不可・一般ユーザー）**へ倒れていた。
fn old_master(t: &mut Net) {
    let later: [(&str, Value); 6] = [
        ("スケジュール可否", json!(1)),
        ("現場段取り可否", json!(0)),
        ("現場段取り対象設備", json!("")),
        ("権限区分", json!(DEVELOPER)),
        ("マスタ編集", json!(FULL)),
        ("表示列編集", json!(COLUMN_FULL)),
    ];
    let mut bad = Vec::new();
    for miss in std::iter::once("欠けなし").chain(later.iter().map(|(k, _)| *k)) {
        let c = Connection::open_in_memory().expect("古いマスタ");
        let have: Vec<&(&str, Value)> = later.iter().filter(|(k, _)| *k != miss).collect();
        let columns: String = have.iter().map(|(k, _)| format!(",[{k}]")).collect();
        let values: String = have.iter().map(|(_, x)| format!(",{}", x.to_string().replace('"', "'"))).collect();
        c.execute_batch(&format!(
            "CREATE TABLE [アクセス権限マスタ] ([権限ID] INTEGER PRIMARY KEY,[ログインID],[PC名],[編集可否],[表示順],[有効],[更新日時],[更新者ID]{columns});\
             INSERT INTO [アクセス権限マスタ] VALUES (1,'old','PC-OLD',1,10,-1,'',''{values}); PRAGMA query_only=1;"
        ))
        .expect("古いマスタ");
        let f = permission_flags(&c, &v("old"), &v("PC-OLD"));
        let role = if miss == "権限区分" { USER } else { DEVELOPER };
        if f["canSchedule"] != (miss != "スケジュール可否") || f["role"] != role {
            bad.push(format!("{miss} {f}"));
        }
    }
    t.none("列が1つ欠けたマスタでも、読み取り専用で権限を読める（無い列だけが既定）", &bad, 3);
}

fn columns(t: &mut Net) {
    t.rec("表示列の編集: 既定（空欄・知らない綴り）は編集可", ["", "?"].iter().all(|x| normalize_column_edit(&v(x)) == COLUMN_FULL), "");
    let can = |l: &str| [column_edit_can(&v(l), "own"), column_edit_can(&v(l), "common")];
    let three = can(COLUMN_NONE) == [false, false] && can(COLUMN_SELF) == [true, false] && can(COLUMN_FULL) == [true, true];
    t.rec("変更不可＝何も／自分の分だけ＝自分の分／編集可＝みんなの分も", three, "");
    let to = |target: &str| column_edit_check(&v(COLUMN_NONE), &v(""), &v(target)).0;
    t.rec("帳票の紙（report:）には段を掛けない（同じマスタに住むが表示列ではない）", to("report:A") && !to("list:A:B"), "");
}

/// 動いているアプリが、この端末の行を読んで答える。
fn running(t: &mut Net) {
    let dir = Temp::new("roleperm");
    let mut a = App::new(dir.at("a"), &[("pc_name", "PC-A")]);
    let text = |s: &str| Sql::Text(s.into());
    let j = a.get("/api/access-mode");
    let start = j["mode"] == "edit" && j["canEdit"] == true && j["canSchedule"] == false && j["role"] == USER && j["columnEdit"] == COLUMN_FULL;
    t.rec("登録の無い端末は編集モードで始まり、既定の権限を持つ", start, j["role"].to_string());
    t.rec("権限を読めていれば permissionError は空（倒れた理由だけを運ぶ）", j["permissionError"] == "", "");
    let who = j["pcName"] == "PC-A" && j["pcNameSource"] == "設定（共通設定のPC名）" && j["loginId"] != "";
    t.rec("名乗りと、その出どころを答える", who, j["pcNameSource"].to_string());
    let (code, j) = a.post("/api/access-mode", json!({"mode": "schedule"}));
    let why = j["error"].as_str().unwrap_or("");
    t.rec("権限の無いモードへは切り替えられない（403）", code == 403 && why.contains("権限がありません"), why);
    let codes = [json!({}), json!({"mode": "x"}), json!({"mode": null})].map(|b| a.post("/api/access-mode", b).0);
    t.rec("知らないモードは400", codes == [400; 3], "");

    let add = |a: &mut App| a.post("/api/equipment-master", json!({"name": "RT_設備", "user_id": "t"}));
    let save = |a: &mut App| a.post("/api/column-layout-master", json!({"target": "list:RT:CE", "widths": {"A": 80}, "user_id": "t"})).0;
    a.row(&[("権限区分", text(OPERATOR)), ("マスタ編集", text(FULL))]);
    let j = a.get("/api/access-mode");
    let shut = j["masterEdit"] == HIDE && j["canOpenMaster"] == false;
    t.rec("設備作業者は、保存値が「編集可」でもマスタを開けない", shut, j["masterEdit"].to_string());
    let (code, j) = add(&mut a);
    let why = j["error"].as_str().unwrap_or("");
    t.rec("設備作業者はマスタへ書けない（門が断る）", code == 403 && why.contains("マスタは変更できません"), why);
    t.rec("見せ方（列レイアウト）は設備作業者でも保存できる", save(&mut a) == 200, "");
    a.row(&[("権限区分", text(USER))]);
    t.rec("編集可なら門は通す（触っていない端末を巻き添えにしない）", add(&mut a).0 == 200, "");

    let three = |a: &mut App, target: &str| {
        let g = a.get(&format!("/api/column-layout-master?user=t&target={target}"));
        ["columnEdit", "canEditOwnColumns", "canEditCommonColumns"].map(|k| g[k].clone())
    };
    a.row(&[("表示列編集", text(COLUMN_NONE))]);
    let none = three(&mut a, "list:RT:CE");
    t.rec("読むときに「何を保存してよいか」を返す（画面は受け取るだけ）", none == [json!(COLUMN_NONE), json!(false), json!(false)], format!("{none:?}"));
    t.rec("変更不可の端末の保存は断る", save(&mut a) == 403, "");
    t.rec("帳票の紙は段を掛けない（読むときも編集可と返る）", three(&mut a, "report:RT_CE")[1..] == [json!(true), json!(true)], "");
    a.row(&[("表示列編集", text(COLUMN_SELF))]);
    let own = three(&mut a, "list:RT:CE");
    t.rec("自分の分だけの端末は、自分の分だけ保存できると返る", own == [json!(COLUMN_SELF), json!(true), json!(false)], format!("{own:?}"));

    a.row(&[("編集可否", Sql::Integer(0)), ("スケジュール可否", Sql::Integer(1))]);
    a.restart();
    let j = a.get("/api/access-mode");
    t.rec("編集不可・スケジュール可の端末は、スケジュールモードで始まる", j["mode"] == "schedule" && j["canEdit"] == false, j["mode"].to_string());
    a.row(&[("スケジュール可否", Sql::Integer(0))]);
    a.restart();
    t.rec("どちらも不可の端末は、閲覧モードで始まる", a.get("/api/access-mode")["mode"] == "view", "");

    // マスタを読めないまま始まったとき（§9.905）: 既定の「編集可」で始めるのは測定を止めないため。決めたことにはしない
    let (p, keep) = (a.at("db/master.sqlite3"), a.at("master.keep"));
    a.stop();
    std::fs::copy(&p, &keep).expect("控え");
    std::fs::write(&p, vec![0u8; 8192]).expect("壊す");
    a.restart();
    let j = a.get("/api/access-mode");
    let why = j["permissionError"].as_str().unwrap_or("").to_string();
    t.rec("権限を読めないまま始まったら、理由を答える（既定の権限を、登録どおりのように見せない）", !why.is_empty(), format!("{} {why}", j["mode"]));
    // 名前を差し替えて戻す。上から書くと一度空になり、起動の裏の仕事が「新しいマスタ」として表を作ってしまう
    std::fs::rename(&keep, &p).expect("戻す");
    let j = a.get("/api/access-mode");
    let back = j["mode"] == "view" && j["canEdit"] == false && j["permissionError"] == "";
    t.rec("読めるようになったら、登録どおりの閲覧モードになる（編集モードのまま残らない）", back, format!("{} {}", j["mode"], j["canEdit"]));
}

pub fn run(t: &mut Net) {
    levels(t);
    doors(t);
    grants(t);
    old_master(t);
    columns(t);
    running(t);
}
