//! マスタ管理の汎用の表は、口が4本そろっている（§9.82）。
//!
//! 画面はどのマスタでも同じ約束で叩く——一覧 `GET <口>`・新規 `POST <口>`・編集 `POST <口>/update`・削除 `POST <口>/delete`。定義
//! （`master-defs.js`）に1行足せば画面は動くので、**`/update` の書き忘れは「編集」を押したときにだけ壊れる**（3回起きた）。
//! 定義そのものを読んで、製品の口の表（`routes::ROUTES`）と突き合わせる。マスタを足せば勝手に対象になる。

use crate::kit::{read, rx, Net};
use wavelog_core::routes::ROUTES;

pub fn run(t: &mut Net) {
    let js = read("static/js/master/master-defs.js");
    let ends: Vec<&str> = rx(r"endpoint:'([^']+)',\s*hasDelete:true").all(&js).iter().map(|h| h.g(1)).collect();
    let named = js.matches("hasDelete:true").count();
    t.rec("前提: 消せるマスタの定義を全部読めている", ends.len() == named && named >= 10, format!("{}件 / {named}件", ends.len()));
    let has = |method: &str, path: &str| ROUTES.iter().any(|r| r.method == method && r.path == path);
    let four = |e: &&str| [("GET", String::new()), ("POST", String::new()), ("POST", "/update".into()), ("POST", "/delete".into())].map(|(m, s)| (m, format!("{e}{s}")));
    let lack: Vec<String> = ends.iter().flat_map(four).filter(|(m, p)| !has(m, p)).map(|(m, p)| format!("{m} {p}")).collect();
    t.none("一覧・新規・編集・削除の口が全部ある", &lack, 5);
}
