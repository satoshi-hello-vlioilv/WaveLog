#!/usr/bin/env python3
"""test_srcread.py: 読み取り専用のデータソースは写しから読む（§9.317）。

============================================================
なぜ要るか
------------------------------------------------------------
利用者の報告（実機）:
  「測定画面を開けません: [WinError 5] アクセスが拒否されました。:
    '\\\\Nlmsrvngy03\\Read\\【New】仕掛\\台帳\\SIKADEF.sqlite3'」
  「書き込み権限がないところにある品質ファイルを読んでいるので開き方に
    問題があるのでしょうか？…競合を避けるため、そもそもローカル一次領域に
    コピーしてから読んでいるはずです。」
  「いずれにしても編集モードでの測定作業に影響がないようにしてほしいです。」

そのとおりで、欠陥は2つ重なっていた。

 ① **`DBS`から直に引いていた**（`/api/measurement/context`・
    `/api/quality/analysis`）。`DBS`が持つのは設定に書いてある元のパス＝
    **共有そのもの**で、`cfg()`が手元の写しへ差し替える。一覧
    （`/api/table`）は`cfg()`を通るので、**同じ端末でも一覧は出るのに
    測定画面だけ開けない**という分かりにくい形になっていた。

 ② **開く前に`Path.exists()`を置いていた**。`Path.exists()`が「無い」と
    読み替えるのは ENOENT/ENOTDIR/EBADF/ELOOP と WinError 21/123/1921
    だけで、**WinError 5（アクセスが拒否されました）はそのまま送出する**。
    読み取り専用の共有では、ファイルは読めるのに属性の問い合わせだけが
    5で断られることがあり、**確認のつもりの1行が唯一の失敗原因**になる。

さらに、品質情報が読めないだけで**測定画面ごと開けなくなっていた**
（例外が`loadMeasurementContext`まで伝わり、記録の初回保存も走らない）。

いまは全部 Rust が答える（`measure_context.rs`・§9.809）。ここで固定するのは:
 1. 測定画面の材料は**写しから読む**（写しの中身だけを書き換えて見分ける）
 2. **品質が読めなくても測定は続く**（200で返り、理由とパスが diagnostics に載り、ログにも残る）
 3. 写しがまだ無くても測定画面は開く（共有は直接読まない・§9.582）
②の「存在確認が拒まれる」形は Linux では作れないので、ここでは見ていない（Rust は拒まれたら「分からない」として先へ進む）。
品質データ分析が写しから読むことは test_tablequery.py が見る。

1は**中身をわざと食い違わせる**（§9.268）。「読む先を答える関数」だけを見る網は、呼ぶ側がその答えを使っていなくても通る。
============================================================
"""
import pathlib
import sqlite3
import sys
import tempfile
import time
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / 'tests' / 'lib'))
from own_app import App  # noqa: E402

R = []


def rec(n, ok, x=''):
    R.append((n, bool(ok)))
    print(('PASS' if ok else 'FAIL') + ': ' + n + (' -- ' + str(x) if x else ''))


LOT = 'SRCREAD1'


def seed(path, comment):
    path.parent.mkdir(parents=True, exist_ok=True)
    c = sqlite3.connect(str(path))
    c.execute('CREATE TABLE [品質情報] ([ロット番号] TEXT,[発生設備] TEXT,[登録日時] TEXT,[異常内容] TEXT,[コメント] TEXT,'
              '[最終処置] TEXT,[保留設定日] TEXT,[保留解除] TEXT)')
    c.execute('INSERT INTO [品質情報] VALUES (?,?,?,?,?,?,?,?)', (LOT, 'EQ', '2026-09-03 10:00:00', 'キズ', comment, '', '', ''))
    c.commit()
    c.close()


def copies(app):
    """この端末の写しのうち、品質情報を持つ物（写す係が作った実物）。"""
    out = []
    for p in (app.home / 'db').rglob('*.sqlite3'):
        c = sqlite3.connect(f'file:{p}?mode=ro', uri=True)
        try:
            if c.execute("SELECT 1 FROM sqlite_master WHERE name='品質情報'").fetchone():
                out.append(p)
        except sqlite3.Error:
            continue   # 書いている最中・別の形の物は対象外
        finally:
            c.close()
    return out


def until(fn, sec=20):
    end = time.monotonic() + sec
    while True:
        v = fn()
        if v or time.monotonic() > end:
            return v
        time.sleep(0.1)  # 待ち: 写す係の1周目（上限は sec）


tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl-srcread-'))
apps = []
try:
    share = tmp / 'share' / 'SIKADEF.sqlite3'
    seed(share, '共有を直接読んだ')
    a = App(tmp / 'a', {'sikalotdef_path': str(share)})
    apps.append(a)
    context = lambda app, lot=LOT, eq='': app.call('/api/measurement/context?' + urllib.parse.urlencode({'lot': lot, 'equipment': eq}))
    words = lambda j: [q.get('コメント') for q in (j.get('quality') or [])]

    # --- 1. 写しから読む（写しの中身だけを書き換えて、どちらを読んだかを見分ける） ---
    got = until(lambda: copies(a))
    rec('検証の材料を用意できた（写す係が品質データを写した）', got, len(got))
    for p in got:
        c = sqlite3.connect(str(p))
        c.execute("UPDATE [品質情報] SET [コメント]='写しから読んだ'")
        c.commit()
        c.close()
    code, j = context(a)
    rec('測定画面の材料は写しから読む（共有を直接開かない）', code == 200 and words(j) == ['写しから読んだ'], (code, words(j), j.get('diagnostics', {}).get('quality_error')))
    rec('品質情報は決まった7項目で、無い値は空文字', set(j['quality'][0]) == {'発生設備', '登録日時', '異常内容', 'コメント', '最終処置', '保留設定日', '保留解除'}
        and j['quality'][0]['最終処置'] == '', j['quality'][:1])
    code, j = context(a, lot='無いロット')
    rec('当たらないロットは空（失敗にしない）', code == 200 and words(j) == [] and 'quality_error' not in j['diagnostics'], (code, j.get('quality')))

    # --- 2. 品質が読めなくても測定は続く（理由は返す） ---
    for p in got:
        p.write_bytes(b'broken' * 2000)
    code, j = context(a)
    diag = j.get('diagnostics') or {}
    rec('品質が読めなくても 200 で返る（測定を止めない）', code == 200 and words(j) == [], code)
    rec('読めなかった理由とパスを返す（黙って0件にしない）', bool(diag.get('quality_error')) and bool(diag.get('quality_path')), str(diag.get('quality_error'))[:70])
    log = ''.join(p.read_text(encoding='utf-8') for p in (a.home / 'local').rglob('app.log'))
    rec('読めなかったことをログにも残す', '品質情報を読めませんでした' in log)
    rec('マスタ由来の中身は今までどおり返る（品質の失敗に巻き込まれない）', j.get('max_strips') == 40 and diag.get('tables') and j.get('burr_types')
        and 'operation_choices_error' not in diag, (j.get('max_strips'), len(diag.get('tables') or []), j.get('burr_types')))

    # --- 3. まだ写せていない（共有に無い）ときも測定画面は開く ---
    b = App(tmp / 'b', {'sikalotdef_path': str(tmp / 'nothing' / 'x.sqlite3')})
    apps.append(b)
    code, j = context(b, eq='ＬＳ４')
    rec('写しがまだ無くても 200 で、品質の欄が空になるだけ', code == 200 and words(j) == [] and j.get('burr_types'), (code, j.get('quality')))
    rec('日本語の設備名が化けずに届く', j['diagnostics']['matches']['設備マスタ_区分']['equipment'] == 'ＬＳ４', j['diagnostics']['matches'])
finally:
    for x in apps:
        x.close()
    import shutil
    shutil.rmtree(tmp, ignore_errors=True)

ng = [x for x in R if not x[1]]
print(f'\n== {len(R)-len(ng)}/{len(R)} PASS ==')
sys.exit(1 if ng else 0)
