//! 知識の置き場が「入口」「規則」「経緯」に分かれたままであること（§9.335・§9.414）。
//!
//! 以前は `CLAUDE.md`（680KB・474項目）と `docs/SCHEDULE_MODE_DESIGN.md`（1.6MB）の2つが**同じことを別の言葉で持って**いた。
//! いまは `CLAUDE.md`＝入口（200行以下）、`.claude/rules/`＝守ること（領域別の表）、`docs/decisions/`＝経緯（1節1ファイル）、
//! `docs/SCHEDULE_MODE_DESIGN.md`＝スケジュール機能そのものの設計。
//!
//! 分けたものは**放っておくとまた混ざる**。混ざり方はどちらも静かに起きる——①表へ長い経緯を書き戻す ②決定記録を足したのに索引へ
//! 載せ忘れる（索引を見た人ほど気づけない）。だから「置き場の実体」と突き合わせる。

use crate::kit::{dir, head, read, root, rx, tree, Net, Src};
use std::collections::BTreeSet;
use std::path::Path;

/// `CLAUDE.md` の上限（利用者の指示「200行以下目標」）。一息で読めるかは、バイト数でなく行数で決まる。
const ENTRY_LINES: usize = 200;

/// `ARCHITECTURE.md` が名前で指しているが、リポジトリに無くてよいもの。**理由の書けるものだけ**残す（要らなくなった行は網が言う）。
const NOT_HERE: [(&str, &str); 6] = [
    ("app.css", "連結して返す束の名前（`/css/app.css`）。実体は static/css/NN-*.css"),
    ("_mirror.json", "共有DBの写しの台帳（§9.89）。Rust の写す係（mirror_service.rs）が実行時に作る"),
    ("config/local.json", "端末ごとの設定。.gitignore（雛形は local.example.json）"),
    ("install.json", "共有の置き場に「この版を配る」で置く（app_update.rs の place_seed・§9.559）。実行時に作る"),
    ("count_io.py", "scratchpad の計測道具。経緯として残す"),
    ("probe_scale3/4.js", "scratchpad の計測道具。経緯として残す"),
];

type Names = BTreeSet<String>;

fn all(pattern: &str, text: &str) -> Vec<String> {
    rx(pattern).all(text).iter().map(|m| m.g(1).to_string()).collect()
}

fn less(a: &Names, b: &Names) -> Vec<String> {
    a.difference(b).cloned().collect()
}

/// 動かすとできる物（`.gitignore` にある）。数えると、アプリを1度でも動かした端末でだけ「在る」と答えてしまう（§9.816）。
const RUN_MADE: [&str; 5] = ["db", "config/local.json", "config/local.json.bak", "config/install.json", "config/update.json"];

/// リポジトリに在るファイルの、道と名前（取り寄せた物・作った物の置き場は見ない）。
fn everything(at: &Path, out: &mut Names) {
    for e in std::fs::read_dir(at).unwrap_or_else(|e| panic!("{}: {e}", at.display())).map(|e| e.expect("置き場の1件")) {
        let name = e.file_name().to_string_lossy().into_owned();
        let rel = e.path().strip_prefix(root()).expect("根の下").to_string_lossy().replace('\\', "/");
        match e.file_type() {
            _ if RUN_MADE.contains(&rel.as_str()) => {}
            Ok(k) if k.is_dir() && ["node_modules", ".git", "target"].contains(&name.as_str()) => {}
            Ok(k) if k.is_dir() => everything(&e.path(), out),
            _ => out.extend([rel, name]),
        }
    }
}

/// 文書が `名前` で指しているファイル。先頭が `/` のものは URL（アプリが返す道）。
fn pointed(text: &str) -> Names {
    let names = all(r"`([A-Za-z0-9_./\-]+\.(?:py|js|css|html|bat|sh|json|md|mjs|txt|rs))`", text);
    names.into_iter().filter(|n| !n.starts_with('/')).collect()
}

/// 名前（道でも、ファイル名だけでも）が在るか。
fn exists(name: &str, here: &Names) -> bool {
    here.contains(name) || here.contains(name.rsplit('/').next().unwrap_or(name))
}

/// 規則の表の1行（守ること, 固定する網, くわしく）。
fn rows(text: &str) -> Vec<[String; 3]> {
    let row = rx(r"(?m)^\| (?!守ること|触る場所|---)(.+?) \| (.+?) \| (.+?) \|$");
    row.all(text).iter().map(|m| [1, 2, 3].map(|i| m.g(i).to_string())).collect()
}

/// 表の「固定する網」のうち、`tests/` に無い名前。「見張られている」と読ませて、実は誰も見ていない（§9.522）。
fn dead_nets(rows: &[[String; 3]], here: &Names) -> Vec<String> {
    let named: Names = rows.iter().flat_map(|r| all(r"`(test_\w+\.(?:js|py|rs))`", &r[1])).collect();
    named.into_iter().filter(|n| !here.contains(&format!("tests/{n}"))).collect()
}

/// 撮る道具が押す選択子のうち、どのソースにも無い物。押せない選択子は「撮れなかった」を「変わっていない」と読ませる。
/// `${…}` を含む（実行時に決まる）物と、値がマスタの行である `data-db-key` は見ない。
fn dead_selectors(js: &str, source: &[Src]) -> Vec<String> {
    let there = |forms: &[String]| source.iter().any(|f| forms.iter().any(|x| f.text.contains(x)));
    let id = |i: &str| there(&["id=\"@\"", "id='@'", "id:'@'", "id:\"@\"", ".id='@'", ".id=\"@\"", "ById('@')", "ById(\"@\")"].map(|f| f.replace('@', i)));
    let data = rx(r#"\[(data-[a-z0-9-]+)="([^"]+)"\]"#);
    let alive = |sel: &String| {
        all(r"#([A-Za-z0-9_-]+)", sel).iter().all(|i| id(i))
            && data.all(sel).iter().all(|m| {
                m.g(1) == "data-db-key" || there(&[format!("{}=\"{}\"", m.g(1), m.g(2)), format!("{}='{}'", m.g(1), m.g(2))])
            })
    };
    let used: Names = all(r"'((?:#|\[data-)[^']+)'", js).into_iter().filter(|s| !s.contains("${")).collect();
    used.into_iter().filter(|s| !alive(s)).collect()
}

/// 決定記録と、その索引。
fn decisions(t: &mut Net, records: &[Src]) {
    let index = read("docs/decisions/README.md");
    let have: Names = records.iter().map(|f| f.name().to_string()).collect();
    let linked: Names = all(r"\]\(([0-9A-Za-z.\-]+\.md)\)", &index).into_iter().collect();
    t.rec("決定記録が1節1ファイルで置かれている", have.len() >= 280, format!("{}ファイル", have.len()));
    t.none("索引に載っていないファイルが無い（足したら載せる）", &less(&have, &linked), 6);
    t.none("索引が実在しないファイルを指していない", &less(&linked, &have), 6);
    let title = |f: &Src| rx(r"^# (?:§[0-9.]+ )?(.*)").first(&f.text).map_or("", |m| m.g(1)).trim().to_string();
    let named = |f: &&Src, ok: bool| ok.then(|| f.name().to_string());
    let stale: Vec<String> = records.iter().filter_map(|f| named(&f, !index.contains(&format!("]({}) {}", f.name(), title(f))))).collect();
    t.none("索引の題が本文の見出しと一致している", &stale, 6);
    let alone: Vec<String> = records.iter().filter_map(|f| named(&f, !f.text.contains("索引: [決定記録](README.md)"))).collect();
    t.none("どの決定記録からも索引へ戻れる", &alone, 6);
    let marks = all(r"(?m)^- (仕様|経緯)｜", &index);
    let past = marks.iter().filter(|m| *m == "経緯").count();
    let detail = format!("経緯{past} / 全{}", marks.len());
    t.rec("主題別の索引に仕様/経緯の印が付き、両方が使われている", marks.len() >= 250 && past > 0 && past < marks.len(), detail);
}

/// 入口（`CLAUDE.md`）は入口だけ・規則の本体は領域別の1枚。
fn rules(t: &mut Net, records: &[Src], here: &Names) {
    let entry = read("CLAUDE.md");
    let lines = entry.trim_end().split('\n').count();
    t.rec("CLAUDE.md に「作業の進め方」が残っている（最優先の恒久指示）", entry.contains("## 作業の進め方"), "");
    t.rec(&format!("CLAUDE.md が {ENTRY_LINES} 行以下に収まっている"), lines <= ENTRY_LINES, format!("{lines}行"));
    t.none("CLAUDE.md へ規則の表を書き戻していない", &rows(&entry).into_iter().map(|r| head(&r[0], 30)).collect::<Vec<_>>(), 4);
    t.rec("CLAUDE.md が規則の置き場を指している", entry.contains(".claude/rules/README.md"), "");

    let sheets: Vec<Src> = dir(".claude/rules", "md").into_iter().filter(|f| f.name() != "README.md").collect();
    let index = read(".claude/rules/README.md");
    let have: Names = sheets.iter().map(|f| f.name().to_string()).collect();
    let linked: Names = all(r"\]\(([0-9A-Za-z.\-]+\.md)\)", &index).into_iter().collect();
    let entered: Names = all(r"\]\(\.claude/rules/([0-9A-Za-z.\-]+\.md)\)", &entry).into_iter().collect();
    t.rec("規則が領域別に分かれている", have.len() >= 14, format!("{}枚", have.len()));
    t.none("規則の索引に載っていない1枚が無い（足したら載せる）", &less(&have, &linked), 6);
    t.none("規則の索引が実在しない1枚を指していない", &less(&linked, &have), 6);
    t.none("入口（CLAUDE.md）からどの1枚へも行ける", &less(&have, &entered), 6);
    let back = |f: &&Src| f.text.contains("](README.md)") && f.text.contains("](../../CLAUDE.md)");
    let alone: Vec<String> = sheets.iter().filter(|f| !back(f)).map(|f| f.name().to_string()).collect();
    t.none("どの1枚からも索引と入口へ戻れる", &alone, 6);

    // 件数は3か所（1枚の題・索引の行・入口の合計）に書いてある。行を足して直し忘れると、読む側が「足りない」と数え直す
    let mut total = 0;
    let mut odd = vec![];
    for f in &sheets {
        let n = rows(&f.text).len();
        total += n;
        let title = head(f.text.split('\n').next().unwrap_or(""), 60);
        let listed = index.contains(&format!("| [{0}]({0}) | {n} |", f.name()));
        if n > 0 && !(title.contains(&format!("（{n}件）")) && listed) {
            odd.push(format!("{} は {n}行（題: {title}）", f.name()));
        }
    }
    t.none("規則の件数が、1枚の題と索引で表の行の数と合っている", &odd, 6);
    let said = index.contains(&format!("合わせて **{total}件**")) && entry.contains(&format!("（{total}件・"));
    t.rec("規則の合計が、索引と入口で合っている", said, format!("{total}件"));

    let every: Vec<[String; 3]> = sheets.iter().flat_map(|f| rows(&f.text)).collect();
    t.rec("表の行を読めている", every.len() >= 400, format!("{}行", every.len()));
    let known: Names = records.iter().map(|f| f.name().to_string()).chain(["README.md".into()]).collect();
    let text: String = sheets.iter().map(|f| f.text.as_str()).collect();
    let goes: Names = all(r"\]\(\.\./\.\./docs/decisions/([0-9A-Za-z.\-]+\.md)\)", &text).into_iter().collect();
    t.none("表の「くわしく」が全部たどれる", &less(&goes, &known), 6);
    let which = |bad: &dyn Fn(&[String; 3]) -> bool| -> Vec<String> { every.iter().filter(|r| bad(r)).map(|r| head(&r[0], 30)).collect() };
    t.none("どの規則にも「くわしく」の行き先がある", &which(&|r| !r[2].contains("](../../docs/decisions/")), 4);
    // 1行が長くなったら、それは本文が戻ってきた合図
    t.none("表の1行に本文を書き戻していない（90字まで）", &which(&|r| r[0].chars().count() > 90), 4);
    let mut seen = BTreeSet::new();
    let noise = |c: &char| !c.is_whitespace() && !"`*（）()「」、。".contains(*c);
    let dup: Vec<String> = every.iter().filter(|r| !seen.insert(r[0].chars().filter(noise).collect::<String>())).map(|r| head(&r[0], 30)).collect();
    t.none("同じ規則を2行に持っていない", &dup, 4);
    t.none("表の「固定する網」が実在するテストを指している", &dead_nets(&every, here), 6);
    let probe = rows("| x | `test_zz_none.js`・`test_docindex.rs` | y |");
    t.rec("注入: 無い網の名を見つける", dead_nets(&probe, here) == ["test_zz_none.js"], "");
}

/// 構成の説明と、画面を撮る道具（§9.349）。どちらも誰も見ていないあいだに腐っていた（無い名前11・押せない選択子6）。
fn pointers(t: &mut Net, here: &Names) {
    let names = pointed(&read("docs/ARCHITECTURE.md"));
    let excused = |n: &str| NOT_HERE.iter().any(|(x, _)| *x == n);
    let miss: Vec<String> = names.iter().filter(|n| !excused(n) && !exists(n, here)).cloned().collect();
    t.none("構成の説明（ARCHITECTURE.md）が指す名前は実在する（旧名・実行時の物は理由つきで除外）", &miss, 8);
    let idle: Vec<String> = NOT_HERE.iter().filter(|(n, _)| !names.contains(*n) || exists(n, here)).map(|(n, _)| n.to_string()).collect();
    t.none("除外の表に、もう要らない行が無い（名前が消えたか、実物が在る）", &idle, 14);
    let probe = pointed("`zz_not_here.py` と `backend/zz_gone.js` と `/css/app.css` と `CLAUDE.md`");
    let found: Vec<&String> = probe.iter().filter(|n| !exists(n, here)).collect();
    t.rec("注入: 無い名前を見つける（URL は数えない）", found == ["backend/zz_gone.js", "zz_not_here.py"], "");

    let source: Vec<Src> = [tree("static/js", "js"), tree("templates", "html")].into_iter().flatten().collect();
    let dead = dead_selectors(&read("tests/visual/capture.js"), &source);
    t.none("撮る道具（tests/visual/capture.js）の選択子は実在する（#id と data-*=\"値\"）", &dead, 8);
    let probe = dead_selectors("click('#zzNoSuchId'); click('[data-zz=\"nope\"]'); click('#openSchedule')", &source);
    t.rec("注入: 無い選択子を見つける", probe == ["#zzNoSuchId", "[data-zz=\"nope\"]"], probe.join(" / "));

    let design = read("docs/SCHEDULE_MODE_DESIGN.md");
    t.none("設計書に §9 の節が戻っていない", &all(r"(?m)^(### 9(?:\.\d+)+|## §9(?:\.\d+)+) ", &design), 4);
    t.rec("設計書が decisions を指している", design.contains("decisions/README.md"), "");
}

pub fn run(t: &mut Net) {
    let mut here = Names::new();
    everything(root(), &mut here);
    let records: Vec<Src> = dir("docs/decisions", "md").into_iter().filter(|f| f.name() != "README.md").collect();
    decisions(t, &records);
    rules(t, &records, &here);
    pointers(t, &here);
}
