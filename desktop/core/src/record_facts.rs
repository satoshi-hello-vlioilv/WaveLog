//! 測定の記録から作る材料（実績の索引・換算係数の学習に使う行）の1か所（§9.829）。
//!
//! 作業予定・俯瞰・過去履歴・換算係数・予定の書込・ダッシュボードは、どれも同じ記録から同じ材料を作る。1件の記録には測定値の全部が入っていて
//! 重いので、**読むのは1件につき1回・要る項目だけ**（測定値の本体は読み飛ばす）。記録が変わらないあいだは前に作った物を使う。

use crate::load_factor::fit;
use crate::pyish::truthy;
use crate::records_read::{self, Rows};
use crate::schedule_actuals::{index_of, Index};
use crate::textnorm::normalize_equipment_name;
use crate::{lf_model, mirror_service, schedule_repo};
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// 材料を作るのに要る項目。足すときはここへ足す（ここに無い項目は読み飛ばされて無い扱いになる）。
const USED: [&str; 9] = ["basic", "createdAt", "createdBy", "createdPc", "lotNo", "registeredEquipment", "settings", "status", "workTime"];

/// 記録の中身（`payload`）を、要る項目だけ読む。読めない字・字でない物は `None`。
pub fn payload_of(row: &Value) -> Option<Value> {
    let raw = row.get("payload").filter(|v| truthy(v));
    let text = raw.map_or(Some("{}"), Value::as_str)?;
    if !text.trim_start().starts_with('{') {
        return serde_json::from_str(text).ok();
    }
    let mut d = serde_json::Deserializer::from_str(text);
    let picked = d.deserialize_map(Pick).ok()?;
    d.end().ok().map(|()| picked)
}

struct Pick;
impl<'de> Visitor<'de> for Pick {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("記録の中身")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut m = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if USED.contains(&k.as_str()) {
                m.insert(k, a.next_value()?);
            } else {
                a.next_value::<IgnoredAny>()?;
            }
        }
        Ok(Value::Object(m))
    }
}

/// 記録から作った材料。
pub struct Facts {
    pub index: Index,
    training: Result<Vec<Value>, String>,
    pooled: OnceLock<Option<Value>>,
}

impl Facts {
    pub fn of(rows: &[Value]) -> Self {
        let payloads: Vec<Option<Value>> = rows.iter().map(payload_of).collect();
        Facts { index: index_of(rows, &payloads), training: lf_model::training_of(&payloads, &Value::Null), pooled: OnceLock::new() }
    }

    fn all(&self) -> Result<&[Value], String> {
        self.training.as_deref().map_err(String::clone)
    }

    /// その設備の、学習に使う行。
    pub fn training(&self, equipment: &Value) -> Result<Vec<Value>, String> {
        let want = normalize_equipment_name(equipment);
        Ok(self.all()?.iter().filter(|r| normalize_equipment_name(&r["equipment"]) == want).cloned().collect())
    }

    /// 換算係数のモデル（[`lf_model::compute_model`] と同じ答え）。全設備まとめの推定は1回だけ。
    pub fn model(&self, equipment: &Value, calculated_at: &str) -> Result<Option<Value>, String> {
        let all = self.all()?;
        let pooled = || Ok(self.pooled.get_or_init(|| fit(all)).clone());
        lf_model::choose(fit(&self.training(equipment)?), pooled, equipment, calculated_at)
    }
}

/// いま見えている記録の材料。読むファイルの顔ぶれも中身も前と同じなら、前に作った物を返す。
/// 作っているあいだに来た問い合わせは、もう1つ作らずにできるのを待つ。
pub fn live() -> Arc<Facts> {
    type Last = Option<(Vec<(bool, Weak<Vec<Value>>)>, Arc<Facts>)>;
    static LAST: Mutex<Last> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let sources: Vec<(bool, Rows)> = records_read::sources();
    // 弱い参照で覚える（前の版の記録の中身を抱え続けない）。参照が残るあいだ同じ番地は使い回されない
    let mark: Vec<_> = sources.iter().map(|(share, rows)| (*share, Arc::downgrade(rows))).collect();
    let same = |old: &[(bool, Weak<Vec<Value>>)]| {
        old.len() == mark.len() && old.iter().zip(&mark).all(|((a, x), (b, y))| a == b && Weak::ptr_eq(x, y))
    };
    if let Some((_, facts)) = last.as_ref().filter(|(old, _)| same(old)) {
        return facts.clone();
    }
    let facts = Arc::new(Facts::of(&schedule_repo::merge_backup_rows(&sources)));
    *last = Some((mark, facts.clone()));
    facts
}

/// 起動したら裏で1回作っておく（最初に開く画面を待たせない）。先に画面から聞かれたら、そちらが作った物を使うだけ。
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            let make = || std::panic::catch_unwind(live).map(drop).ok(); // 途中で止まっても、画面から聞かれたときに作る
            make();
            mirror_service::settled();
            make(); // ほかの端末の記録が新しくなっていれば、その分も
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_only_what_is_used_and_refuses_what_it_cannot_read() {
        let p = |t: &str| payload_of(&json!({"payload": t}));
        let full = r#"{"status":"完了","measurements":{"板厚":[[1,2],{"a":"}"}]},"basic":{"lotNo":"A","x":[1]},"status":"測定中"}"#;
        assert_eq!(p(full), Some(json!({"status": "測定中", "basic": {"lotNo": "A", "x": [1]}}))); // 同じ鍵は後が勝つ
        assert_eq!(p(r#"{"measurements":[1,}"#), None);
        assert_eq!(p(r#"{"status":"完了"} x"#), None);
        assert_eq!(p("[1]"), Some(json!([1])));
        assert_eq!(p(""), Some(json!({})));
        assert_eq!(payload_of(&json!({"payload": 5})), None);
    }

    /// 1回だけ読んで作る材料が、1台ずつ読み直す道と同じ答え（実績の足りる・足りない・無い設備）。
    #[test]
    fn the_same_answer_as_reading_every_time() {
        let row = |i: usize| {
            let eq = if i.is_multiple_of(4) { "設備Ｂ" } else { "設備A" };
            let p = json!({"status": "完了", "workTime": {"startAt": "2026-12-01T08:00:00", "endAt": format!("2026-12-01T09:{:02}:00", i % 50)},
                           "measurements": {"板厚": [[i]]}, "settings": {"registeredEquipment": eq},
                           "basic": {"lotNo": format!("L{}", i / 2), "castingNo": "C", "mfgMaterial": "M", "purposeName": if i.is_multiple_of(2) { "x" } else { "y" }}});
            json!({"id": i.to_string(), "updated_at": format!("2026-12-01T10:{:02}:00", i % 60), "payload": p.to_string()})
        };
        let rows: Vec<Value> = (0..40).map(row).collect();
        let facts = Facts::of(&rows);
        for eq in ["設備A", "設備B", "設備C"].map(|e| json!(e)) {
            let one = lf_model::compute_model(&rows, &eq, "T").unwrap();
            assert!(one.is_some());
            assert_eq!(facts.model(&eq, "T").unwrap(), one);
            assert_eq!(facts.training(&eq), lf_model::completed_training_rows(&rows, &eq));
        }
        assert_eq!((facts.index.len(), facts.index[0].history.len()), (20, 2));
        assert_eq!(Facts::of(&[]).model(&json!("設備A"), "T"), Ok(None));
    }
}
