//! 在席（`backend/presence.py`）の**ファイルを書く側**（§9.675）: 自分の在席・接続の記録・期限切れの片付け・切断の指示。
//!
//! Python の `touch()`・`leave()`・`_record()`・`_sweep()`・`disconnect()`・`clear_revocation()`・`forget_history()` と同じ答えを返す。
//! **置き場（在席フォルダ）と「いま」は引数**（置き場を決めるのは共有の設定・時計を持たないので試験で固定できる）。
//! **まだ誰も呼ばない**（呼び手を替えて Python を消すのは次の段）。答えの正は Python で、場面の表（`presence_write`）で突き合わせる。
//!
//! 書くのは**自分のファイルだけ**（在席・記録・切断の指示）。一時ファイル→置き換え（`atomic_io::replace`）で、他の端末に書きかけを読ませない。
//! 記録の数（回数・累計の秒）は Python の`int()`と同じく小数を切り捨てる。**壊れた記録（数でない回数）は Python では書けずに警告になる**が、
//! ここでは 0 として続ける（書くのは WaveLog 自身だけなので来ない・試験表には入れない）。

use crate::atomic_io;
use crate::master_lock::isoformat;
use crate::presence_files::{parse_naive, HISTORY_DIR, REVOKE_COOLDOWN_SEC, REVOKE_SUFFIX, SUFFIX, TTL_SEC};
use chrono::NaiveDateTime;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// 在席を書く間隔（秒）。
pub const WRITE_INTERVAL_SEC: f64 = 20.0;
/// 期限切れを片付ける間隔（秒）。
pub const SWEEP_INTERVAL_SEC: f64 = 300.0;
/// 接続の記録を書く間隔（秒）。
pub const HISTORY_WRITE_SEC: f64 = 60.0;
/// 記録に残す版の数。
pub const HISTORY_VERSIONS: usize = 10;

/// 「いま」: Python の`time.time()`と`datetime.now()`（同じ瞬間）。
#[derive(Clone, Copy)]
pub struct Clock {
    pub epoch: f64,
    pub local: NaiveDateTime,
}

/// 秒まで（`isoformat(timespec='seconds')`）。
fn iso_sec(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// 自分の端末の名乗り（在席ファイルへ書く物）。
pub struct Me<'a> {
    pub login: &'a str,
    pub pc: &'a str,
    pub mode: &'a str,
    pub role: &'a str,
    pub view: &'a str,
    pub version: &'a str,
    pub shell: &'a str,
}

#[derive(Default)]
struct Session {
    key: String,
    since: String,
    last: f64,
    prev: Option<f64>,
}

#[derive(Default)]
struct Hist {
    key: String,
    data: Option<Map<String, Value>>,
    wrote: f64,
}

/// このプロセスの在席の状態（Python のモジュール変数 `_state`・`_session`・`_hist`）。
#[derive(Default)]
pub struct Writer {
    wrote_at: f64,
    swept_at: f64,
    session: Session,
    hist: Hist,
}

fn entry_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}{SUFFIX}"))
}

fn revoke_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}{REVOKE_SUFFIX}"))
}

fn history_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(HISTORY_DIR).join(format!("{key}{SUFFIX}"))
}

/// JSON の辞書として読む（読めない・辞書でないは None）。
fn read_json(path: &Path) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(&std::fs::read_to_string(path).ok()?).ok()? {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

/// 一時ファイル→置き換え。書けなければ一時ファイルを消して false。
fn write_json(path: &Path, payload: &Value, clk: &Clock) -> bool {
    if let Some(p) = path.parent() {
        if std::fs::create_dir_all(p).is_err() {
            return false;
        }
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // Python の `with_suffix(f'.{ms%100000}.tmp')`（最後の拡張子を替える）
    let tmp = path.with_file_name(format!("{stem}.{}.tmp", ((clk.epoch * 1000.0) as i64) % 100000));
    let ok = std::fs::write(&tmp, payload.to_string()).is_ok() && atomic_io::replace(&tmp, path, atomic_io::DEFAULT_BUDGET_SEC).is_ok();
    if !ok {
        atomic_io::unlink(&tmp, 0.5, true);
    }
    ok
}

/// 在席・切断の指示の経過（秒）。日時として読めなければ None。
fn age_sec(entry: &Map<String, Value>, now: NaiveDateTime) -> Option<f64> {
    let at = parse_naive(entry.get("at")?.as_str()?)?;
    let d = now - at;
    Some((d.num_microseconds()? as f64 / 1e6).max(0.0))
}

/// Python の `int(x or 0)`（数・数の字だけ。小数は切り捨て）。
fn int_of(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        Some(Value::Bool(b)) => *b as i64,
        _ => 0,
    }
}

fn text(v: &Value) -> String {
    crate::pyish::py_str_or_empty(v)
}

impl Writer {
    /// 自分の在席を書く（ハートビートから）。間隔を空ける（`force`は画面を切り替えた直後など）。書いたかを返す。
    pub fn touch(&mut self, dir: &Path, me: &Me, force: bool, clk: &Clock) -> bool {
        let now = clk.epoch;
        if !force && (now - self.wrote_at) < WRITE_INTERVAL_SEC {
            return false;
        }
        self.wrote_at = now;
        let key = crate::presence_calc::terminal_key(&json!(me.login), &json!(me.pc));
        // **TTLより長く途切れたら新しい接続**（§9.513）。
        let new_session = self.session.key != key || (now - self.session.last) > TTL_SEC;
        if new_session {
            self.session.key = key.clone();
            self.session.since = iso_sec(clk.local);
        }
        self.session.prev = Some(if new_session { now } else { self.session.last });
        self.session.last = now;
        let payload = json!({"key": key, "login": me.login, "pc": me.pc, "mode": me.mode, "role": me.role, "view": me.view,
            "version": me.version, "shell": me.shell, "since": self.session.since, "at": isoformat(clk.local)});
        let ok = write_json(&entry_path(dir, &key), &payload, clk);
        self.record(dir, &key, me, new_session, false, clk);
        self.sweep(dir, clk);
        ok
    }

    /// 自分の在席を消す（タブを閉じたとき）。接続の記録には終わりまでの時間を書き足し、次は新しい接続として数える。
    pub fn leave(&mut self, dir: &Path, me: &Me, clk: &Clock) {
        let key = crate::presence_calc::terminal_key(&json!(me.login), &json!(me.pc));
        atomic_io::unlink(&entry_path(dir, &key), 0.5, true);
        let now = clk.epoch;
        let mine = self.session.key == key && self.session.last > 0.0;
        if mine {
            self.session.prev = Some(self.session.last);
            self.session.last = now;
            self.record(dir, &key, me, false, true, clk);
            self.session.key.clear();
        }
    }

    /// 自分の記録を1つ進める（書くのはこの端末だけ）。`new_session`＝接続の始まり（回数を足してその場で書く）。
    /// それ以外は前回からの経過を累計の接続時間へ足す（TTLで頭打ち）。
    fn record(&mut self, dir: &Path, key: &str, me: &Me, new_session: bool, fin: bool, clk: &Clock) {
        let now = clk.epoch;
        let iso = iso_sec(clk.local);
        if self.hist.key != key || self.hist.data.is_none() {
            self.hist.key = key.to_string();
            self.hist.data = Some(read_json(&history_path(dir, key)).unwrap_or_default());
            self.hist.wrote = 0.0;
        }
        let h = self.hist.data.as_mut().unwrap();
        h.entry("firstAt").or_insert_with(|| json!(iso));
        h.insert("key".into(), json!(key));
        h.insert("login".into(), json!(me.login));
        h.insert("pc".into(), json!(me.pc));
        if new_session {
            let n = int_of(h.get("sessions")) + 1;
            h.insert("sessions".into(), json!(n));
            h.insert("sessionAt".into(), json!(iso));
        } else {
            let gap = (now - self.session.prev.unwrap_or(now)).max(0.0);
            let total = int_of(h.get("totalSec")) + gap.min(TTL_SEC) as i64;
            h.insert("totalSec".into(), json!(total));
        }
        h.entry("sessions").or_insert_with(|| json!(1));
        h.entry("totalSec").or_insert_with(|| json!(0));
        h.insert("lastAt".into(), json!(iso));
        // 窓（exe）の版（§9.552）。窓の外（開発・網）では空のまま——前に記録した窓を消さない
        if !me.shell.is_empty() {
            h.insert("shell".into(), json!(me.shell));
        }
        if !me.version.is_empty() {
            h.insert("version".into(), json!(me.version));
            let mut vers: Vec<(String, String)> = match h.get("versions") {
                Some(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), text(v))).collect(),
                _ => Vec::new(),
            };
            match vers.iter_mut().find(|(k, _)| k == me.version) {
                Some(e) => e.1 = iso.clone(),
                None => vers.push((me.version.to_string(), iso.clone())),
            }
            vers.sort_by(|a, b| b.1.cmp(&a.1));
            vers.truncate(HISTORY_VERSIONS);
            let m: Map<String, Value> = vers.into_iter().map(|(k, v)| (k, json!(v))).collect();
            h.insert("versions".into(), Value::Object(m));
        }
        let due = new_session || fin || (now - self.hist.wrote) >= HISTORY_WRITE_SEC;
        if due {
            self.hist.wrote = now;
            let snap = Value::Object(h.clone());
            write_json(&history_path(dir, key), &snap, clk);
        }
    }

    /// 期限切れの在席・冷却の切れた切断指示を片付ける（失敗しても続ける・読めなかった物は消さない）。
    fn sweep(&mut self, dir: &Path, clk: &Clock) {
        if (clk.epoch - self.swept_at) < SWEEP_INTERVAL_SEC {
            return;
        }
        self.swept_at = clk.epoch;
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        names.sort();
        for p in names {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.ends_with(SUFFIX) {
                continue;
            }
            let age = read_json(&p).filter(|m| !m.is_empty()).and_then(|e| age_sec(&e, clk.local));
            let limit = if name.ends_with(REVOKE_SUFFIX) { REVOKE_COOLDOWN_SEC } else { TTL_SEC };
            if matches!(age, Some(a) if a > limit * 4.0) {
                atomic_io::unlink(&p, 0.5, true);
            }
        }
    }
}

/// 対象の端末への切断の指示を書く（権限の判定は呼び手）。書けたか。
pub fn disconnect(dir: &Path, key: &str, by_login: &str, by_pc: &str, reason: &str, clk: &Clock) -> bool {
    let reason: String = reason.chars().take(200).collect();
    let payload = json!({"key": key, "by": by_login, "byPc": by_pc, "reason": reason, "at": isoformat(clk.local)});
    write_json(&revoke_path(dir, key), &payload, clk)
}

/// 切断を解く（本人の再接続・管理する側の取り消し）。
pub fn clear_revocation(dir: &Path, key: &str) {
    atomic_io::unlink(&revoke_path(dir, key), 0.5, true);
}

/// 使わなくなった端末の接続の記録を消す（権限の判定は呼び手）。
pub fn forget_history(dir: &Path, key: &str) -> bool {
    atomic_io::unlink(&history_path(dir, key), 0.5, true)
}
