//! 変えたファイルから、関係のある網を選ぶ（§9.103・§9.827）。対応表は `tests/pick.txt`。
//!
//! **これは絞り込みの手掛かりで、全部を回す代わりではない。** 「関係ない」と言える根拠は、人が書いた表しかない。
//! 絞り込みで回したことと、全部は回していないことを報告に書く（CLAUDE.md「作業の進め方」A）。
//!
//! - **分からないものは全部回す**: 当たる行が無いファイルを「関係なし」と読むと、道具が黙って安全網を外す。
//! - 表の腐りは `test_pick.rs` が見る（実体の無い名前・どこからも呼ばれない網・どの行にも当たらないソース）。

use crate::kit::{names, read, root, rx};
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// 全部回す印。
pub const ALL: &str = "*";

pub struct Table {
    groups: BTreeMap<String, Vec<String>>,
    /// （道, 網・群の並び）。上から。
    pub rules: Vec<(String, Vec<String>)>,
    pub fallbacks: Vec<(String, Vec<String>)>,
}

/// 選んだ結果。`nets` が `None` なら全部。`why` は（ファイル, 当たった行, 網）。
pub struct Picked {
    pub nets: Option<BTreeSet<String>>,
    pub why: Vec<(String, String, Vec<String>)>,
}

/// 網の名前（拡張子なし）の全部。同じ名前の `.rs` と `.js` は1つ。
pub fn all_nets() -> BTreeSet<String> {
    let of = |n: &String| {
        n.starts_with("test_").then(|| n.rsplit_once('.').filter(|(_, x)| ["js", "rs"].contains(x)).map(|(s, _)| s.to_string()))
    };
    names("tests").iter().filter_map(of).flatten().collect()
}

/// `tests/lib/<道具>.rs` を使う Rust の網。別の道具を通して使う網も。**使っているかは中身の `crate::<道具>` が言う**（表へ書き写さない）。
pub fn users(lib: &str) -> Vec<String> {
    let uses = |text: &str, lib: &str| [";", "::"].iter().any(|end| text.contains(&format!("crate::{lib}{end}")));
    let rs = |dir: &str| names(dir).into_iter().filter_map(|n| n.strip_suffix(".rs").map(String::from)).collect::<Vec<_>>();
    let texts: Vec<(String, String)> =
        rs("tests/lib").into_iter().map(|n| (read(&format!("tests/lib/{n}.rs")), n)).map(|(t, n)| (n, t)).collect();
    let mut libs = vec![lib.to_string()];
    let mut at = 0;
    while at < libs.len() {
        let more: Vec<String> = texts.iter().filter(|(n, t)| !libs.contains(n) && uses(t, &libs[at])).map(|(n, _)| n.clone()).collect();
        libs.extend(more);
        at += 1;
    }
    let nets = rs("tests").into_iter().filter(|n| n.starts_with("test_"));
    nets.filter(|n| libs.iter().any(|l| uses(&read(&format!("tests/{n}.rs")), l))).collect()
}

impl Table {
    pub fn load() -> Table {
        Table::parse(&read("tests/pick.txt"))
    }

    pub fn parse(text: &str) -> Table {
        let mut t = Table { groups: BTreeMap::new(), rules: Vec::new(), fallbacks: Vec::new() };
        let mut section = "";
        let (group, rule) = (rx(r"^\[([^\]]+)\]\s*(.*)$"), rx(r"^(\S+):\s*(.*)$"));
        let words = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        let mut last: Option<(char, String)> = None; // 折り返した行の続き先
        for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            if let Some(m) = group.first(line) {
                match m.g(1) {
                    "規則" => section = "規則",
                    "受け皿" => section = "受け皿",
                    name => {
                        t.groups.insert(name.to_string(), words(m.g(2)));
                        last = Some(('群', name.to_string()));
                    }
                }
            } else if let Some(m) = rule.first(line).filter(|_| !line.starts_with(' ')) {
                let to = if section == "受け皿" { &mut t.fallbacks } else { &mut t.rules };
                to.push((m.g(1).to_string(), words(m.g(2))));
                last = Some(('道', String::new()));
            } else {
                let to = match &last {
                    Some(('群', name)) => t.groups.get_mut(name),
                    _ => if section == "受け皿" { &mut t.fallbacks } else { &mut t.rules }.last_mut().map(|r| &mut r.1),
                };
                to.unwrap_or_else(|| panic!("tests/pick.txt: 続き先の無い行: {line}")).extend(words(line));
            }
        }
        t
    }

    /// 束ねた名前をほどく。
    pub fn expand(&self, names: &[String]) -> Vec<String> {
        let one = |n: &String| match n.strip_prefix('@') {
            None => vec![n.clone()],
            Some("Rust") => users("kit"),
            Some(g) => match g.strip_prefix("道具:") {
                Some(lib) => {
                    Some(users(lib)).filter(|u| !u.is_empty()).unwrap_or_else(|| panic!("tests/pick.txt: 使う網の無い道具: {lib}"))
                }
                None => self.groups.get(g).unwrap_or_else(|| panic!("tests/pick.txt: 束ねの無い名前: @{g}")).clone(),
            },
        };
        names.iter().flat_map(one).collect()
    }

    pub fn always(&self) -> Vec<String> {
        self.expand(&["@常に".to_string()])
    }

    /// 表が呼ぶ名前の全部（束ねの中・道具を使う網も）。
    pub fn named(&self) -> BTreeSet<String> {
        let rows = self.rules.iter().chain(&self.fallbacks).flat_map(|(_, n)| self.expand(n));
        let libs = names("tests/lib").into_iter().filter_map(|n| n.strip_suffix(".rs").map(String::from)).filter(|n| n != "kit");
        rows.chain(self.always()).chain(libs.flat_map(|l| users(&l))).filter(|n| n != ALL).collect()
    }

    pub fn pick(&self, paths: &[String]) -> Picked {
        let hits = |path: &str, pat: &str| path == pat || ((pat.ends_with('/') || pat.ends_with('-')) && path.starts_with(pat));
        let known = all_nets();
        let mut nets: BTreeSet<String> = self.always().into_iter().collect();
        let mut why = Vec::new();
        for path in paths.iter().map(|p| p.replace('\\', "/")).map(|p| p.trim_start_matches("./").to_string()).filter(|p| !p.is_empty()) {
            // 網そのものを直したら、その網
            let stem = path.strip_prefix("tests/").and_then(|p| p.rsplit_once('.')).map(|(s, _)| s.to_string());
            if let Some(me) = stem.filter(|s| known.contains(s)) {
                nets.insert(me.clone());
                why.push((path, "網そのもの".to_string(), vec![me]));
                continue;
            }
            let mut found: Vec<(String, Vec<String>)> = self.rules.iter().filter(|(p, _)| hits(&path, p)).cloned().collect();
            if let Some(lib) = path.strip_prefix("tests/lib/").and_then(|p| p.strip_suffix(".rs")) {
                let by = users(lib);
                found.extend((!by.is_empty()).then(|| ("道具を使う網".to_string(), by)));
            }
            if found.is_empty() {
                found.extend(self.fallbacks.iter().find(|(p, _)| hits(&path, p)).cloned());
            }
            if found.is_empty() {
                // **分からないものは全部回す。** ここで黙って0件にしない
                why.push((path, "当たる行なし".to_string(), vec![ALL.to_string()]));
                return Picked { nets: None, why };
            }
            for (pat, to) in found {
                let to = self.expand(&to);
                why.push((path.clone(), pat, to.clone()));
                if to.iter().any(|n| n == ALL) {
                    return Picked { nets: None, why };
                }
                nets.extend(to);
            }
        }
        Picked { nets: Some(nets), why }
    }
}

/// git から見た変更（未コミット＋追跡外）。
fn changed() -> Vec<String> {
    let ask = |a: &[&str]| {
        Command::new("git")
            .args(a)
            .current_dir(root())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let all = ask(&["diff", "--name-only", "HEAD"]) + &ask(&["ls-files", "--others", "--exclude-standard"]);
    all.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect::<BTreeSet<_>>().into_iter().collect()
}

/// `wavelog-nets --pick [--why] [ファイル…]`。選んだ網の名前を1行で出す（**空の行＝全部**）。
pub fn main(args: &[String]) {
    let mut paths: Vec<String> = args.iter().filter(|a| !a.starts_with("--")).cloned().collect();
    if paths.is_empty() {
        paths = changed();
    }
    let got = Table::load().pick(&paths);
    if args.iter().any(|a| a == "--why") {
        for (path, pat, to) in &got.why {
            eprintln!("{path}\n    {pat} -> {}", if to.iter().any(|n| n == ALL) { "全部".to_string() } else { to.join(" ") });
        }
        eprintln!("--- 変更 {}件 -> {}", paths.len(), got.nets.as_ref().map_or("全部".to_string(), |n| format!("{}本", n.len())));
    }
    println!("{}", got.nets.map(|n| n.into_iter().collect::<Vec<_>>().join(" ")).unwrap_or_default());
}
