"""plan_rows.py: 予定の行を網の材料として直に書く（一時のファイルだけ）。

製品の書き手は Rust の1か所（`schedule_plan_write.rs`）で、断りの決まり（既に始めた行・時刻のある行）はそちらの単体試験が見る。
ここは「もう書いてある」状態を作るだけ。
"""
import json


def set_times(c, pid, payload):
    """実際の時刻（[手入力実績JSON]）を入れて完了にする。"""
    c.execute("UPDATE [作業予定] SET [手入力実績JSON]=?,[状態]='完了' WHERE [予定ID]=?", [json.dumps(payload, ensure_ascii=False), pid])
    c.commit()


def set_flag(c, pid, payload):
    """「始まった」の印（[開始判定JSON]）を入れる。既に始まっている行は変えない。戻り値: 書いた行数。"""
    n = c.execute("UPDATE [作業予定] SET [開始判定JSON]=? WHERE [予定ID]=? AND ([開始判定JSON] IS NULL OR [開始判定JSON]='')",
                  [json.dumps(payload, ensure_ascii=False), pid]).rowcount
    c.commit()
    return n
