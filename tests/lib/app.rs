//! 網の中でアプリを1台立てる（§9.817）。
//!
//! 自分自身（`wavelog-nets --app <置き場>`）を子として起こし、1行1問の JSON で製品の `wavelog_core::answer()` に答えさせる。
//! 窓も HTTP の入口も通るのと同じ1か所なので、口の答えは本物と同じ。ポートも、前もって立てたサーバーも、検証用のマスタも要らない。
//! 1台は `home` の下だけを使う。共有のフォルダを2台で指せば「ほかの PC が書いた物が届くか」も見られる。

use rusqlite::{types::Value as Sql, Connection};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use wavelog_core::access_state::ModeHolder;
use wavelog_core::peer::{self, Peer};
use wavelog_core::{answer, Ask, Reply};

/// 製品の表には無い、網だけの口（`wavelog-serve` の `TEST_DOORS` と同じ役目）。
fn door(ask: &Ask) -> Reply {
    match ask.path {
        "/__core/schedule/leave" => wavelog_core::life::leave_post(ask), // 終わるときの片付け
        "/__core/dashboard/material" => wavelog_core::dash_material::material_post(ask), // ダッシュボードが数える写し
        "/__core/together" => together(ask),
        "/__core/crowd" => crowd(ask),
        _ => answer(ask),
    }
}

/// 本文の並び（`{path, body}`）へ、糸を分けて**同時に** POST で答える（画面が続けて押す・2人が同時に書く、と同じ形）。
fn together(ask: &Ask) -> Reply {
    let list: Vec<Value> = serde_json::from_slice(ask.body).expect("問いの並び");
    let one = |q: &Value| {
        let (path, body) = (q["path"].as_str().unwrap_or(""), q["body"].to_string().into_bytes());
        let r = answer(&Ask { method: "POST", path, query: "", headers: json_head(), body: &body });
        json!([r.status, serde_json::from_slice(&r.body).unwrap_or(Value::Null)])
    };
    let got = std::thread::scope(|s| {
        let runs: Vec<_> = list.iter().map(|q| s.spawn(move || one(q))).collect();
        runs.into_iter().map(|r| r.join().expect("同時の1本")).collect::<Vec<_>>()
    });
    Reply::json(200, &json!(got))
}

/// ブラウザの人たちが**同時に**聞く（§9.835）。並びの1件は `{who: {login, pc, allowed, mode}, method, path, body}`。
/// モードは、画面と同じ口（`POST /api/access-mode`）で先に決めてから聞く。
fn crowd(ask: &Ask) -> Reply {
    let list: Vec<Value> = serde_json::from_slice(ask.body).expect("問いの並び");
    let one = |q: &Value| {
        let (s, who) = (|v: &Value| v.as_str().unwrap_or("").to_string(), &q["who"]);
        let peer = std::sync::Arc::new(Peer {
            login: s(&who["login"]),
            pc: s(&who["pc"]),
            allowed: who["allowed"] == true,
            finger: String::new(),
            from: std::net::IpAddr::from([127, 0, 0, 1]),
            mode: ModeHolder::new(),
        });
        let say = |method: &str, path: &str, body: &Value| {
            let (body, (path, query)) = (body.to_string().into_bytes(), path.split_once('?').unwrap_or((path, "")));
            let r = peer::answer_for(&peer, &Ask { method, path, query, headers: json_head(), body: &body });
            json!([r.status, serde_json::from_slice(&r.body).unwrap_or(Value::Null)])
        };
        if who["mode"].is_string() {
            say("POST", "/api/access-mode", &json!({"mode": who["mode"]}));
        }
        say(q["method"].as_str().unwrap_or("GET"), &s(&q["path"]), &q["body"])
    };
    let got = std::thread::scope(|s| {
        let runs: Vec<_> = list.iter().map(|q| s.spawn(move || one(q))).collect();
        runs.into_iter().map(|r| r.join().expect("同時の1人")).collect::<Vec<_>>()
    });
    Reply::json(200, &json!(got))
}

fn json_head() -> Vec<(String, String)> {
    vec![("Content-Type".into(), "application/json".into())]
}

/// 子の側: 根を決めて業務を始め、標準入力が閉じるまで1行ずつ答える。
pub fn serve(home: &str) {
    wavelog_core::env::init(home);
    wavelog_core::start();
    let mut out = std::io::stdout();
    for line in std::io::stdin().lines().map(|l| l.expect("問い")) {
        let q: Value = serde_json::from_str(&line).expect("問いは JSON");
        let s = |k: &str| q[k].as_str().unwrap_or("");
        let body = if q["body"].is_null() { Vec::new() } else { q["body"].to_string().into_bytes() };
        let (path, query) = s("path").split_once('?').unwrap_or((s("path"), ""));
        let r = door(&Ask { method: s("method"), path, query, headers: json_head(), body: &body });
        // 字でない答え（Excel のファイル）は、中身と保存名を渡す
        let file = || json!({"file": r.body, "name": r.header("Content-Disposition")});
        let got = serde_json::from_slice(&r.body).unwrap_or_else(|_| std::str::from_utf8(&r.body).map_or_else(|_| file(), |s| json!(s)));
        let head = r.header("X-WL-Master-Notice").map(wavelog_core::statics::percent_decode);
        writeln!(out, "{}", json!([r.status, got, head])).and_then(|_| out.flush()).expect("答えを返す");
    }
}

struct Run {
    child: Child,
    ask: ChildStdin,
    reply: BufReader<ChildStdout>,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill(); // もう終わっていれば、止める物が無い
        let _ = self.child.wait();
    }
}

/// 起動の裏の糸（`startup::settle()`）の最後の仕事が、最後に立てる目印。
pub const LAST_MARK: &str = "__box_actual_join_registered__";

/// 1台のアプリ。手を離すと止まる。
pub struct App {
    home: PathBuf,
    env: Vec<(String, String)>,
    run: Run,
    /// 直前の答えの頭が言った、マスタを共有へ書き出せなかったことの知らせ（`X-WL-Master-Notice`。無ければ空）。
    pub notice: String,
}

impl App {
    /// `home`（まだ無い置き場）に立てる。`conf` はパス設定マスタの行（`pc_name` で端末の名前を分ける）。
    pub fn new(home: PathBuf, conf: &[(&str, &str)]) -> App {
        App::with_env(home, conf, &[])
    }

    /// 環境変数も渡して立てる（設定の値の中の `%名前%` に効く）。
    pub fn with_env(home: PathBuf, conf: &[(&str, &str)], env: &[(&str, &str)]) -> App {
        let env = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        std::fs::create_dir_all(home.join("db")).expect("アプリの置き場");
        conf.iter().for_each(|(k, v)| set_conf(&home, k, Some(v)));
        let run = App::start(&home, &env);
        App { home, env, run, notice: String::new() }
    }

    /// 止めるだけ（止まっている間にファイルを入れ替える網が使う）。続けるには [`App::restart`]。
    pub fn stop(&mut self) {
        let _ = self.run.child.kill();
        let _ = self.run.child.wait();
    }

    /// 開き直す（起動のときに1回だけ決まる物を、決め直させる）。
    pub fn restart(&mut self) {
        self.stop();
        self.run = App::start(&self.home, &self.env);
    }

    fn start(home: &Path, env: &[(String, String)]) -> Run {
        let mut c = Command::new(std::env::current_exe().expect("自分の道"));
        for (k, _) in std::env::vars().filter(|(k, _)| k.starts_with("WAVELOG_")) {
            c.env_remove(k);
        }
        c.env("LOCALAPPDATA", home.join("local"))
            .env("HOME", home)
            .envs(env.iter().map(|(k, v)| (k, v)))
            .current_dir(home)
            .arg("--app")
            .arg(home);
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("アプリを立てる");
        let (ask, reply) = (child.stdin.take().expect("入力"), BufReader::new(child.stdout.take().expect("出力")));
        Run { child, ask, reply }
    }

    /// 1問。→（状態コード, 答え。JSON でなければ字のまま）
    pub fn call(&mut self, method: &str, path: &str, body: Value) -> (i64, Value) {
        writeln!(self.run.ask, "{}", json!({"method": method, "path": path, "body": body})).expect("アプリへ聞く");
        let mut line = String::new();
        self.run.reply.read_line(&mut line).expect("アプリの答え");
        let mut v: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{method} {path} の途中でアプリが止まりました"));
        self.notice = v[2].as_str().unwrap_or("").to_string();
        (v[0].as_i64().expect("状態コード"), v[1].take())
    }

    /// 読む口の答え。200 でなければその場で止まる。
    pub fn get(&mut self, path: &str) -> Value {
        let (code, v) = self.call("GET", path, Value::Null);
        assert!(code == 200, "GET {path} が {code}: {v}");
        v
    }

    pub fn post(&mut self, path: &str, body: Value) -> (i64, Value) {
        self.call("POST", path, body)
    }

    /// パス設定マスタの値を入れる（`None` なら消す）。呼ぶたびに読み直す設定は、その場で効く。
    pub fn conf(&mut self, key: &str, value: Option<&str>) {
        set_conf(&self.home, key, value);
    }

    /// 起動の裏の仕事（表の用意・引き継ぎ）が終わるまで待つ。マスタの中身を比べる網・表を作り直す網は、先にこれを呼ぶ。
    pub fn settled(&self) {
        let mark = |c: Connection| c.query_row("SELECT 1 FROM [パス設定マスタ] WHERE [設定キー]=?1", [LAST_MARK], |_| Ok(())).is_ok();
        assert!(crate::kit::until(|| mark(self.master())), "起動の裏の仕事が終わらない");
    }

    /// マスタの中身を丸ごと（前後で比べて「1字も変わらない」を見る）。起動の裏で用意される表が、控えた後にできると
    /// 「変わった」と読んでしまうので、裏の仕事が終わるのをここで待つ。
    pub fn master_text(&self) -> String {
        self.settled();
        dump(&self.master())
    }

    pub fn at(&self, rel: &str) -> PathBuf {
        self.home.join(rel)
    }

    /// アプリのログ（世代も含めて全部）。
    pub fn log(&self) -> String {
        let files = std::fs::read_dir(self.at("local/WaveLog/logs")).into_iter().flatten().flatten().map(|f| f.path());
        files.filter(|p| p.to_string_lossy().contains("app.log")).filter_map(|p| std::fs::read_to_string(p).ok()).collect()
    }

    /// マスタへ直に書く・読む（画面の門を通さず、前提を置く・結果を確かめる）。
    pub fn master(&self) -> Connection {
        let c = Connection::open(self.at("db/master.sqlite3")).expect("マスタ");
        wavelog_core::sqlfn::register(&c).expect("SQL の関数");
        c
    }

    /// この端末の名乗り（ログイン ID, PC 名）。
    pub fn me(&mut self) -> (String, String) {
        let j = self.get("/api/access-mode");
        let s = |k: &str| j[k].as_str().unwrap_or("").to_string();
        (s("loginId"), s("pcName"))
    }

    /// アクセス権限マスタの、この端末の行を直す（無ければ作る）。
    pub fn row(&mut self, values: &[(&str, Sql)]) -> i64 {
        let (login, pc) = self.me();
        let c = self.master();
        wavelog_core::access_master::ensure(&c).expect("権限の表");
        let find = "SELECT [権限ID] FROM [アクセス権限マスタ] WHERE [ログインID]=? AND [PC名]=? AND [有効]<>0";
        let id = c.query_row(find, [&login, &pc], |r| r.get(0)).unwrap_or_else(|_| {
            let add = "INSERT INTO [アクセス権限マスタ] ([ログインID],[PC名],[編集可否],[表示順],[有効]) VALUES (?,?,1,9999,-1)";
            c.execute(add, [&login, &pc]).expect("端末の行");
            c.last_insert_rowid()
        });
        for (k, v) in values {
            c.execute(&format!("UPDATE [アクセス権限マスタ] SET [{k}]=? WHERE [権限ID]=?"), rusqlite::params![v, id]).expect("端末の行");
        }
        id
    }

    /// アクセスモードを決める（edit・schedule・view）。画面と同じ口で切り替え、権限が無ければこの端末の行に足してからもう一度。
    pub fn mode(&mut self, name: &str) {
        let mut got = self.post("/api/access-mode", json!({"mode": name}));
        if got.0 == 403 && got.1.get("revoked").is_none() {
            self.row(&[(if name == "edit" { "編集可否" } else { "スケジュール可否" }, Sql::Integer(1))]);
            got = self.post("/api/access-mode", json!({"mode": name}));
        }
        assert!(got.0 == 200 && got.1["mode"] == name, "モードを決められない: {got:?}");
    }
}

fn set_conf(home: &Path, key: &str, value: Option<&str>) {
    let c = Connection::open(home.join("db/master.sqlite3")).expect("マスタ");
    c.execute_batch("CREATE TABLE IF NOT EXISTS [パス設定マスタ] ([設定キー] TEXT, [設定値] TEXT)").expect("設定の表");
    c.execute("DELETE FROM [パス設定マスタ] WHERE [設定キー]=?", [key]).expect("設定");
    if let Some(v) = value {
        c.execute("INSERT INTO [パス設定マスタ] ([設定キー],[設定値]) VALUES (?,?)", [key, v]).expect("設定");
    }
}

/// 問い（`?名前=値&…`）を付けた道。値は URL の書き方へ直す。
pub fn url(path: &str, query: &[(&str, &str)]) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    let code = |v: &str| v.bytes().map(|b| if safe(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let parts: Vec<String> = query.iter().map(|(k, v)| format!("{k}={}", code(v))).collect();
    format!("{path}?{}", parts.join("&"))
}

/// DB の中身ぜんぶ（表の作りと行）を1つの字に。変わっていないことを見る。
fn dump(c: &Connection) -> String {
    let mut st =
        c.prepare("SELECT name, COALESCE(sql,'') FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY name").expect("表の一覧");
    let list: Vec<(String, String)> =
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).expect("表の一覧").collect::<Result<_, _>>().expect("表の一覧");
    let mut out = String::new();
    for (name, sql) in list {
        out += &format!("## {sql}\n");
        if sql.starts_with("CREATE TABLE") {
            let mut st = c.prepare(&format!("SELECT * FROM [{name}]")).expect("表");
            let n = st.column_count();
            let mut rows = st.query([]).expect("行");
            while let Some(r) = rows.next().expect("行") {
                let cells: Vec<Sql> = (0..n).map(|i| r.get(i).expect("値")).collect();
                out += &format!("{cells:?}\n");
            }
        }
    }
    out
}
