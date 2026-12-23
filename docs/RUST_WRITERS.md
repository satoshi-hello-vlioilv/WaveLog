# 書き手の対応表（Python → Rust の移行・自動で作る）

**手で書き換えない。** `python3 tests/lib/rust_progress.py --write` が `backend/` の SQL の字面から作る
（§9.633）。移す単位はこの表の「表ごとの書き手」で切る——**1つの事実の書き手は1言語**（`data.md`）。
網 `test_rustplan.py` が「今のコードと同じか」と「Rust が書き手の表を Python が書いていないか」を見る。

表 0・書く関数 1（表の名前が式で決まる所 1）

| 表 | 書く関数（モジュール:関数・文） |
| --- | --- |
| (式で決まる) | `backend.sqlite_io:add_missing_columns` ALTER |
