//! 作り直せるファイルは自動で手元へ置く（§9.109）。
//!
//! 実機のアプリは `C:\boxdrive\Box\...\WaveLog_v1\` に置かれていた。`db/` の下の写しも作業コピーも**Box Drive の中**にあり、
//! 同期のあいだ掴まれて置き換えを拒まれていた（§9.108）。「db_dir を手元へ移してください」とお願いするのではなく、アプリが決める:
//! 手元なら何も変えない／クラウド同期・ネットワークの上なら手元の領域へ／**本物のデータ（マスタ）は動かさない**——黙って移すと、
//! 同期されているつもりのデータが同期対象から外れる。

use crate::app::App;
use crate::kit::{Net, Temp};
use serde_json::json;
use std::path::PathBuf;
use wavelog_core::paths::{decide_work_dir, is_network_path};

pub fn run(t: &mut Net) {
    let dir = Temp::new("localwork");
    let (root, local) = (dir.at("app"), dir.at("local"));
    std::fs::create_dir_all(root.join("config")).expect("設定の置き場");
    let decide = |db: &str, remote: &dyn Fn(&str) -> bool| -> (PathBuf, String) {
        std::fs::write(root.join("config/local.json"), json!({"db_dir": db}).to_string()).expect("local.json");
        decide_work_dir(&root, &|_| None, &local, remote)
    };
    let near = |_: &str| false;
    let plain = dir.at("plain/db").to_string_lossy().into_owned();

    // **健全な端末の挙動を変えないこと**がいちばん大事
    let (at, why) = decide(&plain, &near);
    t.rec("手元の置き場はそのまま使う", at.to_string_lossy() == plain && why.is_empty(), format!("{} {why}", at.display()));
    for (db, word) in [("C:\\boxdrive\\Box\\WaveLog_v1\\db", "Box"), ("/home/me/OneDrive/WaveLog/db", "OneDrive")] {
        let (at, why) = decide(db, &near);
        t.rec(&format!("{word} の中なら手元の領域へ逃がし、理由を言う"), at.starts_with(&local) && why.contains(word), format!("{} {why}", at.display()));
    }
    let (at, why) = decide(&plain, &|_| true);
    t.rec("ネットワーク上なら手元へ逃がす", at.starts_with(&local) && why.contains("ネットワーク"), why);

    // UNC は**字のまま**見る（共有が落ちていて道を解けない場合にも効く）
    let unc = is_network_path(r"\\server\share\db") && is_network_path("//server/share/db");
    t.rec("UNC の表記はネットワーク・ふつうの道は手元と判定する", unc && !is_network_path(&plain), "");
    let (at, why) = decide(r"\\Nlmfangyshrd\14_仕上課\db", &is_network_path);
    t.rec("UNC 上の db_dir は手元へ逃がす", at.starts_with(&local) && why.contains("ネットワーク"), why);
    let two = ["A", "B"].map(|x| decide(&format!("/home/me/Box/{x}/db"), &near).0);
    t.rec("インストールごとに別の置き場になる（1台に2つ入れても混ざらない）", two[0] != two[1], "");

    // 動いているアプリ: 同期フォルダの中に置いても、マスタの本体は動かさず、作業用の写しだけが手元へ移る
    let mut app = App::new(dir.at("Box/WaveLog"), &[]);
    app.mode("edit");
    let (code, a) = app.post("/api/equipment-master", json!({"name": "LS-1"}));
    let kept: Result<i64, _> = app.master().query_row("SELECT COUNT(*) FROM [設備マスタ] WHERE [設備名]='LS-1'", [], |r| r.get(0));
    t.rec("マスタへ書いた物は、同期フォルダの中の本体に入る", code == 200 && kept == Ok(1), format!("{code} {kept:?} {}", a["message"]));
    let work = a["master_path"].as_str().map(String::from).unwrap_or_else(|| app.get("/api/equipment-master")["master_path"].as_str().unwrap_or("").into());
    t.rec("作業用の写しは手元の領域に在る", work.starts_with(&*app.at("local/WaveLog/work").to_string_lossy()), work);
}
