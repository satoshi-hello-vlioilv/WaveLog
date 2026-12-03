"""core.py: システム系ルート — トップページ・起動確認・バージョン情報・
   デスクトップのショートカット（§9.410）。

app.pyから移設。ロジックは変更していない(移動のみ)。
"""
from flask import Blueprint, render_template, request, jsonify, Response
import subprocess, time

from ..config import APP_ID, PORT
from .. import app_icon, app_update, boot_status, desktop_shell, desktop_shortcut, terminal_store
# 更新者IDは名乗るだけ・答えるのは1箇所（§9.276 ③）。**読み込み時に入れる**
# ——関数の中の import を増やさない（§9.349）。輪は作らない（access_mode は
# routes を知らない）。
from ..access_mode import current_login_id, current_permission_flags
from ..repositories.master_repo import ROLE_DEFAULT, role_can
from ..changelog_data import APP_VERSION, CHANGELOG, is_dev
from .. import bundle
from ..paths import APP_ROOT as BASE
from ..logging_setup import app_logger
from ..quiet import quiet
from .body import body, flag
from .common import api_guard

bp=Blueprint('core',__name__)

# **CSS の連結順・JS の読み込み順は `templates/bundle.list` の1箇所**（§9.644）。Rust も同じ物を読む。
# 並びを変えるのはそのファイルだけ（ここへ書き戻さない）。連結して配るのは Rust（`/css/boot.css`・`/css/app.css`）で、
# 起動用（BOOT）は描画をブロックして先に読ませ、残り（BODY）はブロックしない形で後から読む（§9.86）。
_BUNDLE=bundle.load()
BOOT_CSS_FILES=_BUNDLE['boot_css']
BODY_CSS_FILES=_BUNDLE['body_css']
CSS_FILES=BOOT_CSS_FILES+BODY_CSS_FILES
# アプリのJSの**読み込み順**（§9.324 R3）。起動ローダー（templates/index.html）はこの並びをそのまま順に挿す（`async=false`）。
# 唯一の一覧は `templates/bundle.list` の `[js]`（§9.644）。`tests/test_loadorder.py` が順の約束を固定する。
JS_FILES=_BUNDLE['js']
def _css_dir(): return BASE/'static'/'css'

def _newest_mtime(paths,what):
 """更新時刻の最大値。**ここで例外を出さない**。

 アプリ本体が共有フォルダー上に置かれている場合、stat()はネットワーク越しの
 問い合わせになり、共有が一瞬応答しないだけで失敗し得る(WinError 59 等。
 §9.75と同じ事故が、DBではなく静的ファイルの側で起きる)。この値は
 ブラウザのキャッシュを捨てさせるためだけのものなので、取れなかった
 ファイルは黙って飛ばし、**画面は必ず出す**。全部失敗したときだけ
 バージョン番号で代用する(更新時に必ず変わるので実用上困らない)。"""
 newest=0;failed=[]
 for p in paths:
  try:
   v=p.stat().st_mtime_ns
   if v>newest:newest=v
  except OSError as e:
   failed.append(f'{p.name}({e})')
 if failed:
  app_logger().warning('%sの更新時刻を取得できませんでした(%d件): %s',
                       what,len(failed),' / '.join(failed[:5]))
 return str(newest) if newest else APP_VERSION

# 連結した CSS（/css/boot.css・/css/app.css）は Rust が答える（wavelog-core の bundle・§9.644）。

def _git_version():
 # 参考情報(ツールチップ用)。git非対応の配布環境では取得できないため
 # 失敗しても画面表示自体には影響しないようベストエフォートにする。
 try:
  rev=subprocess.check_output(['git','rev-parse','--short','HEAD'],cwd=BASE,stderr=subprocess.DEVNULL).decode().strip()
  when=subprocess.check_output(['git','log','-1','--format=%cI'],cwd=BASE,stderr=subprocess.DEVNULL).decode().strip()
  dirty=bool(subprocess.check_output(['git','status','--porcelain'],cwd=BASE,stderr=subprocess.DEVNULL).decode().strip())
  return {'commit':rev,'commit_at':when,'dirty':dirty}
 except Exception as _e:
  quiet('gitの版を読めない（版は空で返す）',_e)
  return {'commit':'','commit_at':'','dirty':False}
GIT_VERSION=_git_version()

@bp.get('/')
def home():
 # **最初の1リクエストで落とさない。** ここは起動直後に必ず通る経路で、
 # 例外を出すと画面が一切出ない(実際に別端末から「起動時にInternal Server
 # Error」とだけ報告が上がった)。更新時刻はキャッシュ破棄のための値なので、
 # 取得できないファイルがあっても飛ばして進む(_newest_mtime)。
 try:js=list((BASE/'static'/'js').rglob('*.js'))   # 領域フォルダ（§9.334）
 except OSError as e:
  app_logger().warning('静的JSの一覧を取得できませんでした: %s',e);js=[]
 token=_newest_mtime(js+[_css_dir()/n for n in CSS_FILES],'静的ファイル')
 # バージョンは起動オーバーレイが最初の描画で出すため、APIを待たずに埋め込む
 # (画面本体のバッジは従来どおり /api/build を読んで差し替える)。
 return render_template('index.html', build='current', asset_token=token, app_version=APP_VERSION,
                        js_files=JS_FILES, terminal=_terminal_settings(),
                        boot_phases=boot_status.PHASES,
                        boot_keys=' '.join(k for k, _ in boot_status.BROWSER_STEPS))


def _terminal_settings():
 """端末の控えの設定（§9.545）。画面のHTMLへ埋めて渡す——画面のJSが読む前に当てるため
 （取りに行くと、その往復のあいだに画面が古い設定で組み上がる）。
 **読めなくても画面は出す**（控えが無いだけで、ブラウザの保存領域はいつもどおり使える）。"""
 try:
  return terminal_store.settings(0)
 except Exception as e:
  app_logger().warning('端末の控えを読めませんでした（画面は控えなしで開きます）: %s',e)
  return None
# ========================================================================
# 「更新は届いたが、まだ再起動していない」の検出(§9.200)
# ------------------------------------------------------------------------
# **JS/CSSはリクエストのたびにディスクから配られるが、Pythonはプロセス起動
# 時に読み込んだきり**。そのため更新後に再起動を忘れると、**新しい画面が
# 古いサーバーへ話しかける**という食い違いが起きる。実機では、新設したAPIを
# 新しいJSが呼び、古いサーバーが404を返し、画面には
# 「<!doctype html> ... 404 Not Found」がそのまま出た(利用者から報告)。
# 原因が「再起動していないこと」だと画面から分からないのが問題なので、
# **サーバー自身に気づかせて画面に出す**。判定は「起動より後に更新された
# .pyがあるか」の1点。**失敗しても黙って「分からない」にする**
# ——stat()は共有越しで落ちうるので、これを理由に /api/build を失敗させない
# ========================================================================
_STARTED_AT=time.time()
def _python_sources():
 out=[]
 try:out.extend(BASE.glob('*.py'))
 except OSError:pass
 try:out.extend((BASE/'backend').rglob('*.py'))
 except OSError:pass
 return [p for p in out if '__pycache__' not in p.parts]

def _python_changed():
 """`.py`が起動より後に更新されたか。True／False／None(確かめられなかった)。"""
 newest=0.0;seen=False
 for p in _python_sources():
  try:
   v=p.stat().st_mtime
   seen=True
   if v>newest:newest=v
  except OSError:
   continue
 if not seen:return None
 # 1秒の余裕。書き出しと起動が同じ秒に重なるだけで「要再起動」にしない。
 return newest>(_STARTED_AT+1.0)

def _restart_needed():
 """戻り値: (要再起動か, 理由)。要再起動か＝True／False／None(確かめられなかった)。

 理由は2つ（§9.552）——`python`＝中身の`.py`が起動より後に更新された／`window`＝窓（exe）が
 配ってある exe より古い（窓は中身を起こし直すので、Python だけ新しくなることがある）。
 **どちらかが真なら真**。中身を確かめられなければ None（「分からない」を「不要」と言わない。
 窓の側の None は「窓の外・比べる名乗りが無い」なので、不要と同じに扱う）。"""
 try:py=_python_changed()
 except Exception as _e:quiet('中身の更新を確かめられない',_e);py=None
 try:win=desktop_shell.stale()
 except Exception as _e:quiet('窓の版を確かめられない',_e);win=None
 if py:return True,'python'
 if win:return True,'window'
 if py is None:return None,''
 return False,''

@bp.get('/api/build')
def build():
 restart,why=_restart_needed()
 return jsonify(build='current', version=APP_VERSION, feature='measurement-workflow-current',
                port=PORT, app_id=APP_ID, restartNeeded=restart, restartWhy=why, startedAt=_STARTED_AT,
                **desktop_shell.summary(), **GIT_VERSION)

@bp.get('/api/whoami')
def whoami():
 # この端末(各測定端末)で実行しているアプリのOSログインユーザー名を返す。
 # マスタ更新記録(登録者ID)に、手入力させず自動で使うためのもの。
 # **答えるのは`access_mode.current_login_id()`の1箇所**（§9.276 ③）——
 # 以前はここにも同じ判定を書き写しており、**権限の照合に使う値と画面が
 # 名乗る値が食い違いうる**状態だった（片方だけ手当てすると、画面には
 # IDが出ているのに権限は空のIDで判定される、が作れる）。
 return jsonify(username=current_login_id())
# ========================================================================
# デスクトップの起動ショートカット（§9.410、利用者の指示⑤）
# ------------------------------------------------------------------------
# 「デスクトップにWaveLogの起動ショートカットを作成する機能が欲しいです。
#   アイコンも設定できますか？」
#
# **判定と組み立ては`desktop_shortcut.py`の1箇所**（§9.163）——画面はここの
# 答えをそのまま出す。作れない端末（Windows以外・入口が無い）は`supported`が
# `false`で理由を持って返るので、画面は**ボタンを出さずに理由を書く**
# （押せるのに何も起きない的を残さない・§CLAUDE 4）。
# ========================================================================
@bp.get('/api/app/shortcut')
@api_guard('ショートカットの状態を読めません')
def app_shortcut_status():
 return jsonify(**desktop_shortcut.status(request.args.get('name','')))

@bp.get('/api/app/icon.png')
@api_guard('アイコンを描けません')
def app_icon_png():
 """既定のアイコンの**見本**（§9.410）。設定の画面が「どの絵で作るか」を
    見せるのに使う——**見本は実物と同じ物で描く**（§9.374）。`.ico`の中身を
    描いているのと同じ`app_icon.render()`を通すので、絵を書き写さない。"""
 size=48
 try:size=max(16,min(256,int(request.args.get('size',48))))
 except (TypeError,ValueError) as e:
  quiet('見本の大きさを読めない（既定の48で描く）',e)
 return Response(app_icon.png(size),mimetype='image/png',
                 headers={'Cache-Control':'public, max-age=3600'})

@bp.post('/api/app/shortcut')
@api_guard('ショートカットを作れません')
def app_shortcut_create():
 """作る（既に在れば作り直す）。**この端末のデスクトップにしか触らない**ので、
    どのモードの端末からでも通す（`access_mode._ENDPOINT_EXTRA_MODES`）。"""
 # `overwrite`＝同じ名前の**別の**ショートカットに上書きしてよいか（§9.446）。
 # 自分が作った物の上書き（作り直し）には要らない——断るのは「他人の物」だけ。
 x=body({'name':str,'icon':str,'overwrite':flag},strict=True)
 # **作ったときの名前と絵は残す**（§9.445）。更新者IDは名乗るだけで、
 # 答えるのは`current_login_id()`の1箇所（§9.276）。
 out=desktop_shortcut.create(x.name,x.icon,current_login_id(),x.overwrite is True)
 if not out.get('ok'):
  # **断る理由は画面へそのまま出す**（§CLAUDE 4・6）。作れない理由は
  # 端末ごとに違う（WSHが無効・デスクトップが同期中・指定の絵が無い）。
  # **確認すれば進めるもの**は、そのことと行き先まで返す（画面が聞き直す）。
  return jsonify(error=out.get('error') or 'ショートカットを作れませんでした',
                 needConfirm=bool(out.get('needConfirm')),
                 linkTarget=out.get('linkTarget') or '',
                 link=out.get('link') or ''),400
 return jsonify(**out)

@bp.post('/api/app/shortcut/decline')
@api_guard('断ったことを控えられません')
def app_shortcut_decline():
 """起動したあとの「デスクトップに起動アイコンを作りますか」を断った（§9.559）。次からは聞かない。
    この端末の控えにしか触らないので、どのモードからでも通す。"""
 return jsonify(ok=desktop_shortcut.decline())

# ========================================================================
# アプリの更新（§9.555、利用者の指示「バージョンごとのデータをこの場所に保存し、
# アップデートを行う機能を組み込みたい」）
# ------------------------------------------------------------------------
# **判定と置き方は`app_update.py`の1箇所**。画面はここの答えを出すだけ。版を置く・配る版を
# 決めるのは開発者・メンテナンス者（`role_can('app:release')`）——全PCの中身が入れ替わる操作。
# 各PCがそろえるのは窓（`desktop/src/update.rs`）の役目で、ここ（動いている Python）は入れ替えない。
# ========================================================================
def _release_role():
 role=(current_permission_flags() or {}).get('role') or ROLE_DEFAULT
 return role,role_can(role,'app:release')

@bp.get('/api/app/update')
@api_guard('更新の状態を読めません')
def app_update_status():
 role,can=_release_role()
 return jsonify(**app_update.status(),role=role,canRelease=can)

@bp.post('/api/app/update/publish')
@api_guard('版を置けません')
def app_update_publish():
 """ZIP（本文そのまま）を検めて置き場へ置く。ファイル名は`?name=`（記録に残すだけ）。"""
 role,can=_release_role()
 if not can:
  return jsonify(error=f'版を置けるのは開発者・メンテナンス者だけです（この端末は「{role}」）。'),403
 data=request.get_data(cache=False)
 if not data:
  return jsonify(error='ZIP ファイルが届いていません。'),400
 out=app_update.run_publish(data,request.args.get('name',''),current_login_id())
 return jsonify(**out),(200 if out.get('ok') else 409 if out.get('busy') else 400)

@bp.get('/api/app/update/progress')
@api_guard('進み具合を読めません')
def app_update_progress():
 """いま置いている版の進み具合（画面は置き終わるまでこれを問い合わせて描く・§9.556）。"""
 return jsonify(**app_update.progress())

@bp.post('/api/app/update/release')
@api_guard('配る版を決められません')
def app_update_release():
 role,can=_release_role()
 if not can:
  return jsonify(error=f'配る版を決められるのは開発者・メンテナンス者だけです（この端末は「{role}」）。'),403
 x=body({'version':str},strict=True)
 out=app_update.set_release(x.text('version'),current_login_id())
 return jsonify(**out),(200 if out.get('ok') else 400)

@bp.post('/api/app/update/recommend')
@api_guard('推奨の札を変えられません')
def app_update_recommend():
 """版に推奨の更新の札を付ける／外す（§9.609）。札のある版を配ると、古い版で使っている PC に知らせが出る。"""
 role,can=_release_role()
 if not can:
  return jsonify(error=f'推奨の札を付けられるのは開発者・メンテナンス者だけです（この端末は「{role}」）。'),403
 x=body({'version':str,'on':flag,'note':str},strict=True)
 out=app_update.set_recommend(x.text('version'),x.flag('on'),x.text('note'),current_login_id())
 return jsonify(**out),(200 if out.get('ok') else 400)

@bp.post('/api/app/update/delete')
@api_guard('版を消せません')
def app_update_delete():
 """置いてある版を置き場から消す（§9.584）。配っている版は`app_update.delete_version()`が断る。
    取り消せない操作なので、誰がどの版を消したかをログに残す。"""
 role,can=_release_role()
 if not can:
  return jsonify(error=f'版を消せるのは開発者・メンテナンス者だけです（この端末は「{role}」）。'),403
 x=body({'version':str},strict=True)
 out=app_update.delete_version(x.text('version'))
 if out.get('ok'):
  app_logger().info('アプリの版 %s を置き場から消しました（%s）',out['version'],current_login_id() or '名乗りなし')
 return jsonify(**out),(200 if out.get('ok') else 400)

@bp.get('/api/changelog')
def changelog():
 # 「開発の記録か」は changelog_data.is_dev() の1箇所が答える(§9.336)。
 # **画面へ判定を写さない**——写すと、宣言を足したのに画面だけ古い規則で
 # 分け続ける状態が作れる。
 rows=[dict(e, dev=is_dev(e)) for e in CHANGELOG]
 return jsonify(version=APP_VERSION, entries=rows,
                devCount=sum(1 for e in rows if e['dev']))
