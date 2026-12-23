"""test_apiguard.py: ルート層の「失敗の受け方」は`api_guard`の1箇所（§9.324 R2）

固定するのは3つ:
  1. デコレータの約束——Exceptionは500で`f'{fail}: {e}'`、`HTTPException`は素通し、
     `return jsonify(...),4xx`の断りはそのまま、関数名（＝Flaskのエンドポイント名）が残る。
  2. **本物のルートで**——`POST /api/data-source-master/delete`が断りを400で通し、
     想定外の例外を500の同じ文言で受けること。デコレータ単体の網では「付け忘れ」を捕まえられない。
  3. **写しが残っていない**——`backend/routes`に「tryが関数の最後で、
     `except Exception as e:return jsonify(error=f'…: {e}'),500`だけの形」が1つも無いことを構文木で数える（§9.96。56本目が書かれた瞬間に落ちる）。
"""
import ast
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

R = []


def rec(name, ok, detail=''):
    R.append((name, ok))
    print(('PASS: ' if ok else 'FAIL: ') + name + (f' -- {detail}' if detail else ''))


# ---- 1. デコレータ単体 -------------------------------------------------
from flask import Flask, jsonify, abort  # noqa: E402
from backend.routes.common import api_guard  # noqa: E402

app = Flask('apiguard-test')


@app.get('/boom')
@api_guard('壊れました')
def boom():
    raise RuntimeError('中身')


@app.get('/abort')
@api_guard('壊れました')
def abort_route():
    abort(404)


@app.get('/refuse')
@api_guard('壊れました')
def refuse():
    return jsonify(error='断り'), 403


@app.get('/ok')
@api_guard('壊れました')
def ok():
    return jsonify(ok=True)


c = app.test_client()
r = c.get('/boom')
rec('Exceptionは500・文言は fail + ": " + e', r.status_code == 500 and r.get_json() == {'error': '壊れました: 中身'}, str(r.get_json()))
r = c.get('/abort')
rec('HTTPException（abort）は素通し', r.status_code == 404)
r = c.get('/refuse')
rec('return jsonify(...),403 の断りはそのまま', r.status_code == 403 and r.get_json() == {'error': '断り'})
r = c.get('/ok')
rec('正常系はそのまま', r.status_code == 200 and r.get_json() == {'ok': True})
rec('関数名（エンドポイント名）が残る', boom.__name__ == 'boom' and 'boom' in app.view_functions, ','.join(app.view_functions))

# ---- 2. 本物のルートで --------------------------------------------------
import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
import app as flask_app  # noqa: E402
from backend.routes import path_config  # noqa: E402

real = flask_app.app.test_client()
# **マスタへは1行も書かない**（§9.121の置き土産を作らない）——消す相手を渡さない断りと、接続を開く所を
# 壊した失敗の2つを起こし、本物のルートがどう受けるかだけを見る。
orig = path_config.connect


def _blow(*a, **k):
    raise RuntimeError('ディスクが読めない')


r = real.post('/api/data-source-master/delete', json={})
rec('本物のルート: ルートが返した断りは400で文言そのまま',
    r.status_code == 400 and (r.get_json() or {}).get('error') == '削除対象がありません。', f'{r.status_code} {r.get_json()}')
try:
    path_config.connect = _blow
    r = real.post('/api/data-source-master/delete', json={'id': -1})
    rec('本物のルート: 想定外の例外は500で「データソース削除失敗: …」',
        r.status_code == 500 and (r.get_json() or {}).get('error') == 'データソース削除失敗: ディスクが読めない', f'{r.status_code} {r.get_json()}')
finally:
    path_config.connect = orig

# ---- 3. 写しが残っていない（構文木で数える） --------------------------------
def _fmsg(v):
    if isinstance(v, ast.JoinedStr) and len(v.values) == 2 and isinstance(v.values[0], ast.Constant) \
       and isinstance(v.values[1], ast.FormattedValue) and isinstance(v.values[1].value, ast.Name) \
       and v.values[1].value.id == 'e':
        return v.values[0].value
    return None


def _copy_of_guard(fn):
    """関数の末尾が「定型のtry/except」だけなら真（＝api_guardで書ける形）。"""
    tries = [s for s in fn.body if isinstance(s, ast.Try)]
    if len(tries) != 1 or fn.body[-1] is not tries[0]:
        return False
    t = tries[0]
    if t.finalbody or t.orelse:
        return False
    if any(isinstance(n, ast.Try) for n in ast.walk(t) if n is not t):
        return False
    shape = []
    for h in t.handlers:
        tn = getattr(h.type, 'id', None)
        b = h.body
        if len(b) != 1 or not isinstance(b[0], ast.Return) or not isinstance(b[0].value, ast.Tuple) or len(b[0].value.elts) != 2:
            return False
        call, code = b[0].value.elts
        if not (isinstance(call, ast.Call) and getattr(call.func, 'id', '') == 'jsonify' and isinstance(code, ast.Constant)):
            return False
        kws = {k.arg: k.value for k in call.keywords}
        if set(kws) != {'error'} or call.args:
            return False
        if tn == 'Exception' and code.value == 500:
            m = _fmsg(kws['error'])
            if m is None or not m.endswith(': '):
                return False
            shape.append('E')
        else:
            return False
    return shape == ['E']


left = []
for p in sorted((ROOT / 'backend' / 'routes').rglob('*.py')):   # 段は入れ子（§9.333）
    tree = ast.parse(p.read_text(encoding='utf-8'))
    for fn in ast.walk(tree):
        if isinstance(fn, ast.FunctionDef) and _copy_of_guard(fn):
            left.append(f'{p.relative_to(ROOT)}:{fn.lineno} {fn.name}')
rec('api_guardで書ける定型のtry/exceptが backend/routes に残っていない', not left, '; '.join(left[:6]))

# 見張りが実際に数えられること（網の網・§9.200）
probe = ast.parse("def f():\n try:\n  return jsonify(ok=True)\n except Exception as e:return jsonify(error=f'x: {e}'),500\n")
rec('見張りは定型を見分けられる', _copy_of_guard(probe.body[0]))

ng = [n for n, ok in R if not ok]
print(f'\n== {len(R) - len(ng)}/{len(R)} PASS ==')
sys.exit(1 if ng else 0)
