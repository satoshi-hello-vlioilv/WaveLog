//! 当たった実績を予定へ残す見回り（§9.364・§9.595・§9.734・§9.793）。
//!
//! 実績のデータは1か月ほどで消えるので、完了突合で当たった行の中身を予定の `[実績JSON]` へ残す。**誰も作業スケジュールを
//! 開かなくても**裏で定期に見回る（既定15分ごと）。画面は予定の応答の `keepPending` を見て、次の見回りを早めるだけ。
//! 済んだロットの上の設備停止の時刻と、続けて始まった設備停止の開始判定も同じ回で残す（§9.605・§9.611）。
//!
//! 残す物を決めるのは [`take`] の1か所（応答の数も見回りも同じ答え）。判定は画面と同じ [`plan_service::expand`]。
//! **書くのは書込役の端末だけ**で、閲覧モードでは書かない。**上書きはしない**——実績は次の抽出で消えるので、読み直して
//! 「見つからない」で空へ戻すと、残した意味が無くなる。人が入れた時刻も書き直さない。

use crate::match_io::{work_key, DbsResolve};
use crate::mirror_state::Level;
use crate::plan_live::{self, Live};
use crate::plan_service::{self, Env};
use crate::schedule_plan_write::{self as spw, Who};
use crate::{mirror_service, plan_prep, plan_response, schedule_cycle, schedule_owner, Ask, Reply};
use chrono::Local;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::sync::{Condvar, Mutex, Once};
use std::time::{Duration, Instant};

const TABLE: &str = "作業予定";
/// 見回りが名乗る更新者（人の操作と見分ける）。
const SWEEP_USER: &str = "auto:実績の保持";
/// 起動の直後、写しと見張りの最初の周回に重ならないように待つ長さ。
const FIRST_WAIT: Duration = Duration::from_secs(60);
/// 画面から早められる最短の間隔（残せない端末で、開くたびに見回りを走らせない）。
const WAKE_GAP: Duration = Duration::from_secs(30);

// ---- 残す物 ------------------------------------------------------------------------------------------

/// まだ残していない1件。
#[derive(Debug, Clone, PartialEq)]
pub enum Keep {
    /// 当たった実績の行。
    Actual { id: i64, values: Value },
    /// 測定画面でロットを終えて始まった設備停止の開始判定。
    Flag { id: i64, at: Value },
    /// 済んだロットの上の設備停止・始めた停止の終わりの時刻。
    Times { id: i64, times: Value },
}

/// 予定の答えから、まだ残していない物を取り出す。材料の控え（`startFlagToSave`・`stopTimesToSave`）は**応答へ出さない**ので外す。
/// 持ち帰る値が空（「開始・終了の時刻だけ」）の実績も数える——データが消えたあとも「完了」を言えるように。
pub fn take(result: &mut Value) -> Vec<Keep> {
    let mut out = Vec::new();
    for e in result.get_mut("entries").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(o) = e.as_object_mut() else { continue };
        let mut note = |k: &str| o.remove(k).filter(crate::pyish::truthy);
        let (flag, times) = (note("startFlagToSave"), note("stopTimesToSave"));
        let Some(id) = o.get("id").and_then(Value::as_i64) else { continue }; // 計画外の実績は予定の行を持たない
        if o.get("actualSource").is_some_and(|v| !v.is_null()) && o.get("actualSourceSaved") != Some(&json!(true)) {
            let word = |k: &str| o.get(k).filter(|v| !v.is_null()).cloned().unwrap_or(json!(""));
            // 値だけだと、相手のデータが消えたあとに「いつ始まり、いつ・どの条件で終わったのか」を言えなくなる
            let values = json!({"values": o["actualSource"], "finishedAt": word("finishedAt"), "startedAt": word("startedAt"),
                                "joinName": word("finishedBy"), "finishWhen": word("finishWhen")});
            out.push(Keep::Actual { id, values });
        }
        out.extend(flag.map(|at| Keep::Flag { id, at }));
        out.extend(times.map(|times| Keep::Times { id, times }));
    }
    out
}

/// 実績の写しを1件書く。書いたら 1（行が無い・既に入っている行は書かない）。
fn save_actual(c: &Connection, id: i64, who: &Who, payload: &Value) -> rusqlite::Result<usize> {
    c.execute(
        &format!(
            "UPDATE [{TABLE}] SET [実績JSON]=?,[更新者ID]=?,[更新端末名]=?,[更新日時]=Now() WHERE [予定ID]=? AND ([実績JSON] IS NULL OR Trim([実績JSON])='')"
        ),
        params![payload.to_string(), who.uid, who.pc, id],
    )
}

/// 書込サイクルの中で全部書く。書いた件数。
fn save(c: &Connection, who: &Who, found: &[Keep]) -> Result<usize, spw::Fail> {
    spw::ensure_table(c)?;
    let saved_at = Local::now().naive_local().format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
    let mut n = 0;
    for k in found {
        n += match k {
            Keep::Actual { id, values } => {
                let mut v = values.clone();
                v["savedAt"] = json!(saved_at);
                save_actual(c, *id, who, &v)?
            }
            Keep::Flag { id, at } => spw::set_start_flag(c, *id, who, at)?,
            Keep::Times { id, times } => spw::set_manual_times(c, *id, who, times, true)?,
        };
    }
    Ok(n)
}

// ---- 見回り ------------------------------------------------------------------------------------------

/// 回る設備: 実績の写しをまだ持たない未完了の作業か、時刻の無い設備停止がある設備（子ロット・外した行・取り消した行は数えない）。
fn equipments(c: &Connection) -> rusqlite::Result<Vec<String>> {
    let has = |col: &str| -> rusqlite::Result<bool> {
        c.query_row(&format!("SELECT count(*) FROM pragma_table_info('{TABLE}') WHERE name=?"), [col], |r| Ok(r.get::<_, i64>(0)? > 0))
    };
    let mut out: Vec<String> = Vec::new();
    for (col, kind, done) in [("実績JSON", "作業", "'完了','取消'"), ("手入力実績JSON", "設備停止", "'取消'")] {
        if !has(col)? {
            continue; // 予定がまだ無い共有・前の版の表
        }
        let mut st = c.prepare(&format!(
            "SELECT DISTINCT [設備名] FROM [{TABLE}] WHERE [種別]=? AND ([有効] IS NULL OR [有効]<>0) AND [親予定ID] IS NULL
             AND ([{col}] IS NULL OR Trim([{col}])='') AND ([状態] IS NULL OR [状態] NOT IN ({done}))"
        ))?;
        for name in st.query_map([kind], |r| r.get::<_, Option<String>>(0))? {
            let name = name?.unwrap_or_default();
            if !name.trim().is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    Ok(out)
}

fn say(level: Level, text: String) {
    mirror_service::app_log(level, &text);
}

/// 1回ぶん。残した件数と設備の数。残すべきでない端末・材料が無いときは `None`。
fn sweep() -> Result<Option<(usize, usize)>, String> {
    if plan_live::access_service_mode(&plan_live::live_flags()) == "view" || schedule_owner::relaying() {
        return Ok(None); // 書込役の端末が残す
    }
    let work = work_key();
    let live = Live::new(&DbsResolve, &work);
    let defs = live.finish_defs();
    if defs.is_empty() {
        return Ok(None);
    }
    let Some(o) = plan_service::try_open(&live)? else { return Ok(None) };
    let (conf, hours) = (live.conf(), plan_response::DEFAULT_HISTORY_HOURS);
    let names = equipments(&o.shared).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for name in &names {
        match plan_service::expand(&live, &o.shared, &o.master, &json!(name), &conf, &defs, None, hours) {
            Ok(mut v) => found.extend(take(&mut v)),
            Err(e) => say(Level::Warning, format!("実績の保持: 設備「{name}」の予定を読めませんでした: {e}")),
        }
    }
    drop(o); // 読みの接続を開いたまま書込のサイクルへ入らない
    if found.is_empty() {
        return Ok(Some((0, names.len())));
    }
    let Some((shared, at)) = plan_prep::place().and_then(|p| p.shared.clone().map(|s| (s, p))) else { return Ok(None) };
    let place = schedule_cycle::place_of(&shared, &at.cache, &plan_prep::live_config());
    let who = Who { uid: SWEEP_USER.into(), pc: plan_live::me().1 };
    let (n, _) =
        schedule_cycle::run(&place, SWEEP_USER, &who.pc, SWEEP_USER, |c| save(c, &who, &found).map_err(Why::from)).map_err(|e| e.0)?;
    Ok(Some((n, names.len())))
}

/// 書けなかった理由（記録に残す字）。
struct Why(String);

impl From<rusqlite::Error> for Why {
    fn from(e: rusqlite::Error) -> Self {
        Why(e.to_string())
    }
}

impl From<spw::Fail> for Why {
    fn from(e: spw::Fail) -> Self {
        Why(match e {
            spw::Fail::Value(t) | spw::Fail::Db(t) => t,
            spw::Fail::Stale { .. } => "並びが変わりました。".into(),
        })
    }
}

impl From<schedule_cycle::Fail> for Why {
    fn from(e: schedule_cycle::Fail) -> Self {
        Why(match e {
            schedule_cycle::Fail::Held { login, pc, .. } => format!("編集中です: {login}@{pc}"),
            schedule_cycle::Fail::Unavailable(t) => t,
            schedule_cycle::Fail::Conflict(_) => "別の端末の変更と競合しました。".into(),
        })
    }
}

// ---- 周回 --------------------------------------------------------------------------------------------

/// 起こす合図と、直近に起こした時刻。
#[derive(Default)]
struct Bell {
    ring: bool,
    last: Option<Instant>,
}

impl Bell {
    /// 起こしたら `true`、直近に起こしたばかりなら `false`。
    fn press(&mut self, now: Instant) -> bool {
        if self.last.is_some_and(|t| now.saturating_duration_since(t) < WAKE_GAP) {
            return false;
        }
        (self.ring, self.last) = (true, Some(now));
        true
    }
}

static BELL: (Mutex<Bell>, Condvar) = (Mutex::new(Bell { ring: false, last: None }), Condvar::new());

fn wait(d: Duration) {
    let g = BELL.0.lock().unwrap_or_else(|e| e.into_inner());
    let (mut g, _) = BELL.1.wait_timeout_while(g, d, |b| !b.ring).unwrap_or_else(|e| e.into_inner());
    g.ring = false;
}

/// 見回りの間隔（パス設定マスタ・分・既定15・下限5。毎回読むので、変えるとその次から効く）。
fn interval() -> Duration {
    Duration::from_secs(plan_prep::int_of(&plan_prep::live_config(), "actual_keep_interval_min", 15).max(5) as u64 * 60)
}

/// 見回りを始める（窓の exe と HTTP の入口が起動時に呼ぶ。2回目以降は何もしない）。共有の場所が無ければ始めない。
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            if plan_prep::place().is_none_or(|p| p.shared.is_none()) {
                return;
            }
            say(Level::Info, format!("実績の保持: {}分ごとに完了突合を見回ります", interval().as_secs() / 60));
            wait(FIRST_WAIT);
            loop {
                match std::panic::catch_unwind(sweep) {
                    Ok(Ok(Some((n, eq)))) if n > 0 => say(Level::Info, format!("実績の保持: {n}件を予定へ残しました（{eq}設備）")),
                    Ok(Ok(_)) => {}
                    Ok(Err(e)) => say(Level::Warning, format!("実績の写しを予定へ残せませんでした（次の見回りでもう一度試します）: {e}")),
                    Err(_) => say(Level::Warning, "実績の保持の見回りが途中で止まりました（次の見回りでもう一度試します）".into()),
                }
                wait(interval());
            }
        });
    });
}

/// `POST /api/schedule/keep/wake`: 予定の応答が「まだ残していない実績がある」（`keepPending`）と言ったとき、画面が呼ぶ。早めるだけ。
pub fn wake_post(_ask: &Ask) -> Reply {
    let woke = BELL.0.lock().unwrap_or_else(|e| e.into_inner()).press(Instant::now());
    if woke {
        BELL.1.notify_all();
    }
    Reply::json(200, &json!({"ok": true, "woke": woke}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who() -> Who {
        Who { uid: SWEEP_USER.into(), pc: "PC".into() }
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::sqlfn::register(&c).unwrap();
        spw::ensure_table(&c).unwrap();
        c
    }

    fn add(c: &Connection, eq: &str, kind: &str) -> i64 {
        spw::insert(c, &who(), &json!({"equipment": eq, "kind": kind, "position": "end", "title": kind, "lotNo": "L"})).unwrap()
    }

    fn get(c: &Connection, id: i64, col: &str) -> String {
        c.query_row(&format!("SELECT [{col}] FROM [{TABLE}] WHERE [予定ID]=?"), [id], |r| r.get::<_, Option<String>>(0))
            .unwrap()
            .unwrap_or_default()
    }

    #[test]
    fn take_finds_what_is_not_kept_yet_and_strips_the_notes() {
        let mut r = json!({"entries": [
            {"id": 1, "actualSource": {"v": 1}, "finishedAt": "2026-01-02T03:04", "startedAt": null, "finishedBy": "定義A", "finishWhen": "hit"},
            {"id": 2, "actualSource": {"v": 1}, "actualSourceSaved": true},
            {"id": 3, "actualSource": null},
            {"id": 4, "stopTimesToSave": {"x": 1}, "startFlagToSave": {"y": 1}},
            {"id": null, "actualSource": {"a": 1}, "stopTimesToSave": {"x": 1}},
            {"id": 5, "stopTimesToSave": {}},
            {"id": 6, "actualSource": {}, "actualSourceSaved": false}
        ]});
        let got = take(&mut r);
        let ids: Vec<i64> = got
            .iter()
            .map(|k| match k {
                Keep::Actual { id, .. } | Keep::Flag { id, .. } | Keep::Times { id, .. } => *id,
            })
            .collect();
        assert_eq!(ids, [1, 4, 4, 6], "保存済み・計画外・空の控えは数えない。値が空でも時刻だけの突合は残す");
        assert_eq!(
            got[0],
            Keep::Actual {
                id: 1,
                values: json!({"values": {"v": 1}, "finishedAt": "2026-01-02T03:04", "startedAt": "", "joinName": "定義A", "finishWhen": "hit"})
            }
        );
        for e in r["entries"].as_array().unwrap() {
            assert!(e.get("stopTimesToSave").is_none() && e.get("startFlagToSave").is_none());
        }
        assert!(take(&mut json!({})).is_empty());
    }

    #[test]
    fn save_writes_once_and_never_over_what_is_there() {
        let c = db();
        let (lot, stop, next) = (add(&c, "E", "作業"), add(&c, "E", "設備停止"), add(&c, "E", "設備停止"));
        let actual = |tag: &str| Keep::Actual { id: lot, values: json!({"values": {"tag": tag}}) };
        let times = |by: &str| Keep::Times { id: stop, times: json!({"startAt": "a", "by": by}) };
        let flag = |at: &str| Keep::Flag { id: next, at: json!({"at": at}) };
        let ghost = Keep::Actual { id: 999, values: json!({}) };
        assert_eq!(save(&c, &who(), &[actual("x"), times("auto"), flag("1"), ghost]).unwrap(), 3, "無い行は数えず・失敗にもしない");
        let kept: Value = serde_json::from_str(&get(&c, lot, "実績JSON")).unwrap();
        assert!(kept["values"]["tag"] == "x" && kept["savedAt"].as_str().unwrap().starts_with("20"));
        assert_eq!((get(&c, lot, "更新者ID").as_str(), get(&c, lot, "更新端末名").as_str()), (SWEEP_USER, "PC"));
        assert_eq!(get(&c, stop, "状態"), "完了");
        // 2回目: どれも書き直さない
        assert_eq!(save(&c, &who(), &[actual("CHANGED"), times("again"), flag("2")]).unwrap(), 0);
        assert!(get(&c, lot, "実績JSON").contains("\"x\"") && get(&c, stop, "手入力実績JSON").contains("auto"));
        assert!(get(&c, next, "開始判定JSON").contains("\"1\""));
        // 空白だけは空と同じ
        c.execute(&format!("UPDATE [{TABLE}] SET [実績JSON]='  ' WHERE [予定ID]=?"), [lot]).unwrap();
        assert_eq!(save(&c, &who(), &[actual("y")]).unwrap(), 1);
    }

    #[test]
    fn it_visits_only_equipments_with_something_left_to_keep() {
        let c = Connection::open_in_memory().unwrap();
        assert!(equipments(&c).unwrap().is_empty(), "予定の表がまだ無い");
        let c = db();
        let (a, b, d, e) =
            (add(&c, "未完了", "作業"), add(&c, "済んだ", "作業"), add(&c, "停止", "設備停止"), add(&c, "取消の停止", "設備停止"));
        add(&c, "申し送りだけ", "コメント");
        let set = |id: i64, col: &str, v: &str| {
            c.execute(&format!("UPDATE [{TABLE}] SET [{col}]=? WHERE [予定ID]=?"), params![v, id]).unwrap();
        };
        set(b, "状態", "完了");
        set(d, "状態", "完了"); // 終わった停止でも、時刻が無ければ入れに行く
        set(e, "状態", "取消");
        assert_eq!(equipments(&c).unwrap(), ["未完了", "停止"]);
        set(a, "実績JSON", "{}");
        set(d, "手入力実績JSON", "{}");
        assert!(equipments(&c).unwrap().is_empty());
    }

    #[test]
    fn the_bell_rings_at_most_once_per_gap() {
        let (mut b, t) = (Bell::default(), Instant::now());
        assert!(b.press(t) && b.ring);
        b.ring = false;
        assert!(!b.press(t + WAKE_GAP - Duration::from_secs(1)) && !b.ring);
        assert!(b.press(t + WAKE_GAP) && b.ring);
    }
}
