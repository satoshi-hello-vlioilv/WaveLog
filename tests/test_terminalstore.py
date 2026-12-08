#!/usr/bin/env python3
"""test_terminalstore.py: 端末の控え（§9.545）の決まり。**書き手は Rust の1か所**（`desktop/core/src/terminal.rs`・§9.665）。

控えの書き込みの中身（新しいほうだけ・消した印・設定の通し番号・名乗りの数え方）は Rust の試験
（`cargo test -p wavelog-core terminal`）と、Python の答えで作って凍結した試験表（`terminal_write`・`test_parity.py`）が見る。
画面どうし（ブラウザ版とデスクトップ版）の突き合わせは `test_terminal.js` が2つのオリジンで測る。
ここは**Python が書き手に戻っていない**ことと、Rust の入口・名前の食い違いを見張る（読む側と書く側が同じ表・列を使うこと）。

 1. Python に端末の控えの書き手が無い（`terminal_store.py`・`routes/terminal.py`・ブループリントの登録）
 2. 4つの POST と3つの GET を Rust が答える（`ROUTES`・`Mode::Serve`）。Python の側に同じ道が無い
 3. 画面が呼ぶ道（`terminal-sync.js`）は全部 Rust の表に在る
 4. 読む側と書く側が同じ表・列の名前を使う（定数は書く側＝`terminal.rs` の1か所）
 5. 置き場は端末の作業場所（`local_root()/terminal`）。`%TEMP%` にも `db/`（共有・Box）にも置かない
 6. 画面のJSは控えを当てるファイルがいちばん先（画面のJSより先に当てるため）
 7. 掃除の道具（`reset_terminal.py`）は Python の控えを読み込まない
"""
import pathlib
import re
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

R = []


def rec(name, ok, detail=''):
    R.append(bool(ok))
    print(('PASS' if ok else 'FAIL') + ': ' + name + ((' -- ' + str(detail)) if detail else ''))


def main():
    rs = (ROOT / 'desktop' / 'core' / 'src' / 'terminal.rs').read_text(encoding='utf-8')
    routes = (ROOT / 'desktop' / 'core' / 'src' / 'routes.rs').read_text(encoding='utf-8')

    # ---- 1. Python に書き手が無い ----
    rec('1 terminal_store.py は無い', not (ROOT / 'backend' / 'terminal_store.py').exists())
    rec('1 routes/terminal.py は無い', not (ROOT / 'backend' / 'routes' / 'terminal.py').exists())
    py = [p for d in ('backend', 'program') for p in (ROOT / d).rglob('*.py')]
    hit = [str(p.relative_to(ROOT)) for p in py if re.search(r'terminal_store|routes\.terminal|terminal_bp|/api/terminal/', p.read_text(encoding='utf-8'))]
    rec('1 Python のどこにも端末の控えの道・書き手の名前が無い', not hit, ', '.join(hit))
    rec('1 access_mode に端末の控えの段が無い', "'terminal'" not in (ROOT / 'backend' / 'access_mode.py').read_text(encoding='utf-8'))

    # ---- 2. Rust が答える ----
    want = [('GET', '/api/terminal/records'), ('GET', '/api/terminal/settings'), ('GET', '/api/terminal/status'),
            ('POST', '/api/terminal/records/get'), ('POST', '/api/terminal/records/put'),
            ('POST', '/api/terminal/records/delete'), ('POST', '/api/terminal/settings')]
    rows = re.findall(r'Route \{ method: "(\w+)", path: "([^"]+)", mode: Mode::(\w+)', routes)
    miss = [w for w in want if (w[0], w[1], 'Serve') not in rows]
    rec('2 7本の道を Rust が答える（Mode::Serve）', not miss, str(miss))

    # ---- 3. 画面が呼ぶ道は全部 Rust の表に在る ----
    js = (ROOT / 'static' / 'js' / 'core' / 'terminal-sync.js').read_text(encoding='utf-8')
    called = set(re.findall(r"/api/terminal/[a-z/]+", js))
    served = {p for _, p, _ in rows}
    rec('3 terminal-sync.js が呼ぶ道は Rust の表に在る', called and called <= served, str(sorted(called - served)))

    # ---- 4. 同じ表・列 ----
    consts = dict(re.findall(r'pub const (RECORDS|SETTINGS|META|ORIGINS|FILE_NAME): &str = "([^"]+)"', rs))
    rec('4 書く側の定数（表の名前・ファイル名）が在る', len(consts) == 5, str(consts))
    reads = ('[端末の測定記録]', '[端末の設定]', '[端末の控えメタ]', '[控えを使った画面]', 'settings_rev', '[名前]', '[値]', '[通し番号]',
             '[記録ID]', '[更新時刻ISO]', '[削除時刻ISO]', '[画面]', '[初めて]', '[最後]', '[送った記録]', '[送った設定]')
    rec('4 読む側が引く表・列の名前は、書く側の表の定義にも在る',
        all(x in rs for x in reads) and consts.get('RECORDS') == '端末の測定記録' and consts.get('SETTINGS') == '端末の設定'
        and consts.get('META') == '端末の控えメタ' and consts.get('ORIGINS') == '控えを使った画面' and consts.get('FILE_NAME') == 'terminal.sqlite3')
    create = rs.split('fn open_rw', 1)[1].split('Ok(c)', 1)[0]
    rec('4 表は書く側が作る（CREATE TABLE IF NOT EXISTS が4つ）', create.count('CREATE TABLE IF NOT EXISTS') == 4)

    # ---- 5. 置き場 ----
    from backend import paths
    p = paths.local_root() / 'terminal'
    rec('5 置き場は端末の作業場所（local_root()/terminal）', 'local_root.join("terminal").join(FILE_NAME)' in rs, str(p))
    rec('5 %TEMP%（tempfile.gettempdir()直下）でも db/（Box・共有）でもない',
        p != pathlib.Path(tempfile.gettempdir()) and ROOT / 'db' not in p.parents)

    # ---- 6. 画面のJSの先頭 ----
    from backend.bundle import load as _load_bundle
    first = _load_bundle()['js'][0]
    rec('6 控えを当てる JS は画面のJSのいちばん先', first == 'core/terminal-sync.js', first)

    # ---- 7. 掃除の道具 ----
    reset = (ROOT / 'tests' / 'reset_terminal.py').read_text(encoding='utf-8')
    rec('7 reset_terminal.py は Python の控えを読み込まない', 'terminal_store' not in reset)

    print(f'\n== {sum(R)}/{len(R)} PASS ==')
    return 0 if all(R) else 1


if __name__ == '__main__':
    sys.exit(main())
