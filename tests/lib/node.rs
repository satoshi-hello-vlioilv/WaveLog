//! 画面の JS を node で動かす・node の道具へ字を渡して答えを受ける。

use crate::kit::root;
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty())
}

/// 道具を探す: 環境変数 `var` → PATH → node（`WAVELOG_NODE`）と同じ場所。無ければ `None`（呼ぶ側が落とす・黙って通さない）。
pub fn tool(var: &str, name: &str) -> Option<PathBuf> {
    let on_path: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join(name)).collect()).unwrap_or_default();
    let beside = env("WAVELOG_NODE").unwrap_or_else(|| "/opt/node22/bin/node".into()).with_file_name(name);
    env(var).into_iter().chain(on_path).chain([beside]).find(|p| p.is_file())
}

/// 標準入力へ `stdin` を渡して、終わるまで待つ。
pub fn feed(command: &mut Command, stdin: &str) -> Output {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("道具を起こす");
    // 渡し終えたら閉じる（閉じないと相手が続きを待つ）
    child.stdin.take().expect("入力").write_all(stdin.as_bytes()).expect("道具へ渡す");
    child.wait_with_output().expect("道具の答え")
}

/// 画面の JS（`rel`）を読み込んだところで式 `expr` を計算する。式からは `WL`（その JS が公開した物）と `input` が見える。
pub fn eval(rel: &str, expr: &str, input: &Value) -> Value {
    const RUN: &str = "const fs=require('fs'),vm=require('vm');const [file,expr]=process.argv.slice(1);\
        const ctx={console,input:JSON.parse(fs.readFileSync(0,'utf8'))};ctx.window=ctx;ctx.WL={};vm.createContext(ctx);\
        vm.runInContext(fs.readFileSync(file,'utf8'),ctx,{filename:file});process.stdout.write(JSON.stringify(vm.runInContext(expr,ctx)));";
    let node = tool("WAVELOG_NODE", "node").expect("node が見つかりません");
    let out = feed(Command::new(node).args(["-e", RUN]).arg(root().join(rel)).arg(expr), &input.to_string());
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|_| panic!("{rel} の {expr} を計算できません: {}", String::from_utf8_lossy(&out.stderr)))
}
