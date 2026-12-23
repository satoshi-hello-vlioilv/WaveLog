# -*- coding: utf-8 -*-
"""アクセスモード × 書込エンドポイントの許可表を固定する。

なぜ要るか
----------
書込の門（`desktop/core/src/master_guard.rs`。表は`access_calc.rs`・`edit_levels.rs`）は **Blueprint名をキー**に
判定する。したがって口を別のBlueprintへ移すと、コードを1行も変えていなくても許可が変わる:

  WRITE_ALLOWED    Blueprint名 -> 書込を許可するモード集合
  EXTRA_MODES      'bp.func' -> 追加で許可するモード
  READ_ONLY_POST   'bp.func' の集合(読み直すだけのPOST。門の対象外)

後ろ2つのキーは **Blueprint名を含む**ので、移動すると黙って一致しなくなる。
現在の許可表を実測で固定しておくためのテスト。

**表に無いBlueprintはfail-open**(素通し)である点に注意。登録し忘れると、403になるのではなく
**閲覧モードからも書けるようになる**。

副作用について
--------------
このテストは実際にPOSTするので、値を壊さない叩き方だけを使う:
  - path-config-master : GETした現在値をそのまま書き戻す(冪等)
  - schedule-column-master : 同上
  - operation-choice-master : 空ボディ。ガードを通っても入力検証で400になり行は増えない
  - rne-extract/run : サンドボックスにはRNE資材が無いので400で戻る(起動しない)
"""
from __future__ import annotations
import json
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

API = 'http://127.0.0.1:5029'
ROOT = Path(__file__).resolve().parent.parent
R = []


def rec(name, ok, detail=''):
    R.append(ok)
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def call(method, path, payload=None):
    """(status, body) を返す。4xx/5xxも例外にせず拾う。"""
    data = json.dumps(payload).encode() if payload is not None else None
    req = urllib.request.Request(API + path, data=data, method=method,
                                 headers={'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, r.read().decode('utf-8', 'replace')
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode('utf-8', 'replace')
    except urllib.error.URLError as e:
        # サーバーが起動していない等。FATALで落とさず0を返し、呼び出し側で
        # FAILとして数える(スタックトレースだけ出て件数が合わないのを避ける)。
        return 0, f'接続できません: {e.reason}'


def set_mode(mode):
    st, _ = call('POST', '/api/access-mode', {'mode': mode})
    return st == 200


# ガードが弾いたときだけ出る文言。他の403(権限の個別判定)と区別する。
GUARD_MSG = '現在のモードでは、この操作は実行できません。'


def blocked_by_guard(status, body):
    """ガード由来の403かどうか。**本文はJSONとして復号してから照合する**:
    Flaskの既定は非ASCIIをユニコードエスケープへ退避するので、生の本文へ
    日本語で部分一致を掛けても永久にヒットしない(このテストを書いたとき
    実際に踏み、全モードで「弾かれていない」と誤判定した)。"""
    if status != 403:
        return False
    try:
        return GUARD_MSG in str(json.loads(body).get('error') or '')
    except Exception:
        return GUARD_MSG in body


def probe_path_config():
    st, body = call('GET', '/api/path-config-master')
    values = (json.loads(body).get('values') or {}) if st == 200 else {}
    payload = dict(values)
    payload['user_id'] = 'test-modeguard'
    return call('POST', '/api/path-config-master', payload)


def probe_column_layout():
    """一覧の見せ方(§9.88)。**書式や読み替えを消さない叩き方**にする:
    GETした現在値をそのまま書き戻す(冪等)。全置換なので、空で送ると
    その一覧の設定が消える。"""
    target = 'list:__modeguard__:T'
    st, body = call('GET', '/api/column-layout-master?target=' + urllib.parse.quote(target))
    cur = json.loads(body) if st == 200 else {}
    return call('POST', '/api/column-layout-master',
                {'target': target, 'order': cur.get('order') or [],
                 'widths': cur.get('widths') or {}, 'hidden': cur.get('hidden') or [],
                 'names': cur.get('names') or {}, 'formats': cur.get('formats') or {},
                 'rules': cur.get('rules') or {}, 'user_id': 'test-modeguard'})


def probe_display_rule():
    """表示ルール。名前を専用のものにして、実運用のルールへ触れないようにする。"""
    return call('POST', '/api/display-rule-master',
                {'name': '__modeguard__', 'rows': [], 'user_id': 'test-modeguard'})


def probe_schedule_column():
    st, body = call('GET', '/api/schedule-column-master?equipment=' + urllib.parse.quote('テスト設備A'))
    cols = (json.loads(body).get('columns') or []) if st == 200 else []
    return call('POST', '/api/schedule-column-master',
                {'equipment': 'テスト設備A', 'columns': cols, 'user_id': 'test-modeguard'})


def probe_logs():
    """ログ・診断(§9.99)。**消さない叩き方**にする: 消す行を空で送るので、
    ガードを通っても removed=0 で何も起きない。"""
    return call('POST', '/api/logs/delete-lines', {'file': 'app.log', 'lines': []})


PROBES = {
    'マスタCRUD(operation-choice-master)': lambda: call('POST', '/api/operation-choice-master', {}),
    'パス設定(path-config-master)': probe_path_config,
    'スケジュール列表示(schedule-column-master)': probe_schedule_column,
    'RNE手動実行(rne-extract/run)': lambda: call('POST', '/api/rne-extract/run', {}),
    '列レイアウト(column-layout-master)': probe_column_layout,
    '表示ルール(display-rule-master)': probe_display_rule,
    'ログの整理(logs/delete-lines)': probe_logs,
    # 編集権の解放(§9.211 ②の追補)。**どのモードからでも通ること**を固定する。
    # モード切替は「先にサーバーのモードを変えてから画面を開き直す」ので、
    # 解放は**切り替えた後のモード**で評価される。ここが塞がっていると、
    # 編集権を持っていた端末が閲覧モードへ移った瞬間に解放が403で落ち、
    # 他の端末からはTTL(90秒)のあいだ「その端末が編集中」と見え続ける。
    # 叩いても安全: release_session()はlogin+pcの一致を見て**自分の分しか
    # 消さない**ので、誰も持っていない設備名を渡せば何も起きない。
    '編集権の解放(schedule/session/release)':
        lambda: call('POST', '/api/schedule/session/release',
                     {'equipment': '__モードガード検証用の設備__'}),
}

# 現在の許可表(実測で固定する)。True=ガードを通る / False=ガードが弾く
EXPECTED = {
    'マスタCRUD(operation-choice-master)':        {'edit': True,  'view': False, 'schedule': False},
    'パス設定(path-config-master)':               {'edit': True,  'view': False, 'schedule': False},
    # §9.18: scheduleモードの端末が分割表示中に表示列を選べるようにする例外
    'スケジュール列表示(schedule-column-master)': {'edit': True,  'view': False, 'schedule': True},
    # §9.50: 読み直すだけのPOSTなのでガード対象外(全モードで通る)
    'RNE手動実行(rne-extract/run)':               {'edit': True,  'view': True,  'schedule': True},
    # §9.88: 「その画面の見え方」の設定。scheduleモードの端末は仕掛一覧を
    # 主に使うので、列を動かした瞬間だけ403になることのないよう開けている
    # (登録フィルタ・スケジュール列表示と同じ理由)。閲覧モードには開かない。
    '列レイアウト(column-layout-master)':         {'edit': True,  'view': False, 'schedule': True},
    '表示ルール(display-rule-master)':            {'edit': True,  'view': False, 'schedule': True},
    # §9.99: 読み出し(GET)は全モードから。**消す・区切るはeditだけ**。
    # ログは端末ごとのローカルファイルだが、消えると調査ができなくなる。
    'ログの整理(logs/delete-lines)':              {'edit': True,  'view': False, 'schedule': False},
    # **返すのは全モードで通す**。塞いでも守るものが無く(自分の分しか消せない)、
    # 塞ぐと「抜けているのに編集中のまま」の幽霊が残る(§9.211 ②の追補)。
    '編集権の解放(schedule/session/release)':     {'edit': True,  'view': True,  'schedule': True},
}


def check_all_writes_are_gated():
    """**書く口が全部、門の表に載っているか**を、実物（Flask の URL の表と Rust のソース）から見る。

    門は Blueprint 名で判定し、**表に無い Blueprint は全モード素通し**。上の PROBES は「今ある入口」を1本ずつ叩くので、
    載せ忘れた口はそもそも検査されない——載せ忘れこそが事故なのに、載せ忘れると静かになる。だからここは口の側から数える。

    Python の側に門は無い（§9.808）。まだ Python が書く口は、Rust が回す前に`routes::PYTHON_WRITES`で確かめる。
    """
    sys.path.insert(0, str(ROOT))
    import apppath  # noqa: F401 `program/` を探索先へ（§9.404）
    import app as flask_app
    src = ROOT / 'desktop' / 'core' / 'src'

    def body(f):
        return f.read_text(encoding='utf-8').split('#[cfg(test)]')[0]
    calc, levels, routes = body(src / 'access_calc.rs'), body(src / 'edit_levels.rs'), body(src / 'routes.rs')
    allowed = re.findall(r'\(\s*"(\w+)", &\[', calc[calc.index('const WRITE_ALLOWED'):calc.index('const EXTRA_MODES')])
    rec('前提: 門の表から Blueprint を読める', len(allowed) >= 8 and 'masters' in allowed, '・'.join(allowed))

    gated = re.findall(r'\("(/api/[^"]+)", "(\w+)", "([\w.]+)"\)', routes[routes.index('PYTHON_WRITES'):routes.index('pub fn gate')])
    writes = {r.rule for r in flask_app.app.url_map.iter_rules() if r.methods & {'POST', 'PUT', 'PATCH', 'DELETE'}}
    # 開発と網の入口を止めるだけの口（共有へは書かない・どのモードでも切断されていても閉じられる）
    want = writes - {'/api/shutdown'}
    rec('Python が書く口は全部、Rust が回す前の門の表に載っている', want == {g[0] for g in gated},
        f'Flask: {sorted(want)} / 門: {sorted(g[0] for g in gated)}')
    rec('Python が書く口は POST だけ（門は道で見るので、ほかの書き方の口を足したら見直す）',
        all(not (r.methods & {'PUT', 'PATCH', 'DELETE'}) for r in flask_app.app.url_map.iter_rules()))

    name = re.compile(r'"((?:%s)\.\w+)"' % '|'.join(allowed))
    others = [f for f in sorted(src.rglob('*.rs')) if f.name not in ('access_calc.rs', 'edit_levels.rs')]
    used, asked = set(), set()
    for f in others:
        text = body(f)
        used |= set(name.findall(text))
        asked |= set(re.findall(r'(?:write_in|denied)\(\s*"(\w+)"', text))
    asked |= {g[1] for g in gated}
    undeclared = sorted(asked - set(allowed))
    rec('門へ渡す Blueprint は全部、表に載っている（無いと閲覧モードからも書ける）', len(asked) >= 6 and not undeclared, f'{sorted(asked)} 無い: {undeclared}')
    # 例外の表のキーは `Blueprint名.関数名`。口の名前を変えると黙って一致しなくなる（足の速い壊れ方）
    free = {'path_config.data_source_master_probe', 'schedule.owner_probe'}   # 読むだけの POST（門を通さずに答える）
    ghosts = sorted((set(name.findall(calc)) | set(name.findall(levels))) - used - free)
    rec('例外の表のキーが、実在する口の名前を指している', len(used) > 100 and not ghosts, ', '.join(ghosts) or f'{len(used)}本')


def main():
    try:
        for mode in ('edit', 'view', 'schedule'):
            if not set_mode(mode):
                rec(f'{mode}モードへ切り替えられる', False)
                continue
            for label, probe in PROBES.items():
                st, body = probe()
                passed = not blocked_by_guard(st, body)
                want = EXPECTED[label][mode]
                rec(f'{mode}: {label} → {"通る" if want else "ガードが弾く"}',
                    passed == want, f'status={st} {body[:80]}')
    finally:
        set_mode('edit')

    check_all_writes_are_gated()

    print('\n=== SUMMARY ===')
    print('%d/%d passed' % (sum(R), len(R)))
    raise SystemExit(0 if all(R) else 1)


if __name__ == '__main__':
    main()
