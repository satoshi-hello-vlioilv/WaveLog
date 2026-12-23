//! eslint を呼ぶ道具（規則は `eslint.config.mjs` の1箇所）。`test_eslint` と `test_funclen` が使う。

use crate::kit::root;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 見つけた1件。
pub struct Finding {
    pub rel: String,
    pub rule: String,
    /// 規則が `error`（0件に固定）か。違えば `warn`（上限つき）
    pub error: bool,
    pub line: u64,
    pub message: String,
}

pub struct Eslint(PathBuf);

impl Eslint {
    /// 探す順は `WAVELOG_ESLINT` → PATH → `WAVELOG_NODE` と同じ場所。無ければ `None`（呼ぶ側が落とす・黙って通さない）。
    pub fn find() -> Option<Eslint> {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty());
        let on_path =
            std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).map(|d| d.join("eslint")).collect::<Vec<_>>());
        let node = env("WAVELOG_NODE").unwrap_or_else(|| "/opt/node22/bin/node".into());
        env("WAVELOG_ESLINT").into_iter().chain(on_path).chain([node.with_file_name("eslint")]).find(|p| p.is_file()).map(Eslint)
    }

    pub fn path(&self) -> String {
        self.0.display().to_string()
    }

    /// 根のファイルを見る。
    pub fn run(&self, args: &[&str]) -> Vec<Finding> {
        self.run_in(root(), args, None)
    }

    /// `cwd` の `eslint.config.mjs` で見る。`stdin` を渡せばファイルへ書かずに調べる。
    pub fn run_in(&self, cwd: &Path, args: &[&str], stdin: Option<&str>) -> Vec<Finding> {
        let mut child = Command::new(&self.0)
            .args(["-f", "json", "--no-error-on-unmatched-pattern"])
            .args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("eslint を起こす");
        // 渡し終えたら閉じる（閉じないと eslint が続きを待つ）
        child.stdin.take().expect("入力").write_all(stdin.unwrap_or_default().as_bytes()).expect("eslint へ渡す");
        let out = child.wait_with_output().expect("eslint の答え");
        let files: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| {
            panic!("eslint の出力が読めません: {}{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout))
        });
        files.as_array().expect("eslint の答えは並び").iter().flat_map(|f| of_file(cwd, f)).collect()
    }
}

fn of_file(cwd: &Path, f: &Value) -> Vec<Finding> {
    let path = Path::new(f["filePath"].as_str().expect("filePath"));
    let rel = path.strip_prefix(cwd).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let one = |m: &Value| Finding {
        rel: rel.clone(),
        rule: m["ruleId"].as_str().unwrap_or("?").to_string(),
        error: m["severity"] == 2,
        line: m["line"].as_u64().unwrap_or(0),
        message: m["message"].as_str().unwrap_or_default().to_string(),
    };
    f["messages"].as_array().expect("messages").iter().map(one).collect()
}
