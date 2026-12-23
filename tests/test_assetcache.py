#!/usr/bin/env python3
"""test_assetcache.py: 資材(JS/CSS)は起動のたびに読み直さない（§9.97）。

============================================================
なぜ要るか
------------------------------------------------------------
画面側のJSは19本で1.0MB、CSSは0.4MB。`app.py` の `after_request` が
**全ての応答へ無条件に `no-store` を付けていた**ため、起動のたびに
この1.4MBを丸ごと読み直していた。共有フォルダ越し・低速な端末ほど
そのまま起動時間になる。

しかも `backend/routes/core.py` の `_css_bundle()` は
`public, max-age=31536000, immutable` を明示していた——「以前は no-cache で
毎回取り直しており、起動のたびに数百KBを読み直す」という**コメント付きの
対処**まで書かれていたのに、`after_request` はビューの後に走るので
**上書きされて一度も効いていなかった**。直したつもりが効いていない、の典型。

長期キャッシュしてよい理由は**版がURLに入っている**こと。JS/CSSは
`?t=<全資材の最新更新時刻>` を付けて読み込むので、中身が変われば
URLごと変わる。だから「古いものを掴んだまま」にはならない。

ここで固定するのは4つ。
 1. `?t=` 付きのJS/CSSは長期キャッシュを返す
 2. 画面(HTML)とAPIは**今までどおり**毎回取り直させる（古い在庫を見せない）
 3. `?t=` の無いJSは長期キャッシュしない（版が分からないため）
 4. 資材を1つ触ると `?t=` が変わる（＝更新が確実に届く）
============================================================
"""
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
import app as flask_app  # noqa: E402

R = []


def rec(name, ok, detail=''):
    R.append(ok)
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + detail) if detail else ''))


client = flask_app.app.test_client()
LONG = 'max-age=31536000'


def cc(path):
    r = client.get(path)
    return r.status_code, r.headers.get('Cache-Control', '')


def main():
    # 画面（/）は Rust が描く（§9.644）。版の埋め込み・資材を触ると版が変わる決まりは wavelog-core の index の試験が見る。
    # ここは Python が配る物（/static・API）の見出しだけ見るので、版は見本の値を使う
    token = '1700000000000000000'

    # ---- 1. 版付きの資材は長期キャッシュ ----
    st, v = cc(f'/static/js/core/base.js?t={token}')
    rec('版付きのJSは長期キャッシュを返す', st == 200 and LONG in v, f'{st} / {v}')
    # 連結 CSS（/css/*.css）は Rust が答える（§9.644）。長期キャッシュの決まりは wavelog-core の bundle の試験が見る

    # ---- 2. 画面とAPIは毎回取り直させる ----
    # 画面(HTML)・更新履歴など Rust が答える物の「毎回取り直させる」は wavelog-core の routes の試験が見る（§9.644）
    st, v = cc('/api/access-mode')
    rec('APIの応答は毎回取り直させる（古い在庫を見せない）', 'no-store' in v, v)
    st, v = cc(f'/api/access-mode?t={token}')
    rec('APIは ?t= が付いていても長期キャッシュしない', 'no-store' in v, v)

    # ---- 3. 版の無い資材は長期キャッシュしない ----
    st, v = cc('/static/js/core/base.js')
    rec('版の無いJSは長期キャッシュしない（どの版か分からないため）',
        'no-store' in v, v)

    # ---- 4. 資材を触ると版が変わる ---- は Rust（wavelog-core の index::asset_token の試験）が見る（§9.644）

    print(f'\n== {sum(R)}/{len(R)} PASS ==')
    sys.exit(0 if all(R) else 1)


main()
