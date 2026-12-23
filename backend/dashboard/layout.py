# -*- coding: utf-8 -*-
"""layout.py: ダッシュボードのパネル1枚の決まり（§9.628）。**数える側（answer・ops・pivot）が使う形へ掃除する**だけ。

ダッシュボードの組み・セット・組み込み・置き場は Rust（`desktop/core/src/dash_layout.rs`・`dash_store.rs`・§9.795）。パネルの掃除
（`clean_panel()`）は、数える側が Rust へ移るまで両方に在り、試験表（`dash_panel`）で同じ答えかを見張る。
"""
from __future__ import annotations

import re

from . import aggregate, formula
from .pivot import MAX_MEASURES, PERIODS  # noqa: F401  MAX_MEASURES は画面へ渡す（パネルの値の数の上限）

# 元の名前（§9.628）: src:<データソースのキー>（表を選ぶなら src:<キー>:<表>）・role:<役割>（その役割のデータソース。組み込みが使う）・
# rec（測定データ）・plan（作業予定）
_SOURCE = re.compile(r"src:[^:\s]{1,40}(?::[^\s]{1,80})?|role:(?:仕掛|品質|実績)|rec|plan")


def is_source(src):
    """パネルの元の名前として正しいか（形だけ。在るかは数えるときに確かめる）"""
    return bool(_SOURCE.fullmatch(str(src or "")))


# グラフの形（画面の CHARTS と同じ鍵。版 3.27.0 で 5 → 14・版 3.39.0 で 24・版 3.48.0 で積み上げ横棒の 2 つを足して 26・版 3.50.0 でウォーターフォールを足して 27。登録は lotlist-pivot-charts.js の DEFS）
CHARTS = ("time", "line", "area", "control", "xbar", "swimlane", "column", "bar", "lollipop", "pareto", "stack", "stack100", "hstack", "hstack100", "stackarea", "donut",
          "treemap", "sankey", "hist", "box", "violin", "heat", "scatter", "bubble", "diag45", "combo", "waterfall", "none")


class LayoutError(ValueError):
    pass


def _dims(v):
    if not isinstance(v, list):
        return []
    out = []
    for d in v[:3]:
        if isinstance(d, dict) and isinstance(d.get("column"), str) and d["column"]:
            x = {"column": d["column"][:200], "part": str(d.get("part") or "")[:10]}
            for k in ("width", "origin"):
                if isinstance(d.get(k), (int, float)) and not isinstance(d.get(k), bool):
                    x[k] = d[k]
            out.append(x)
    return out


MAX_FILTERS = 20
PERIODS_KEYS = tuple(PERIODS)


# ================================================================== ダッシュボードの組み（版 3.37.0）
# 利用者の要望: グリッドにパネルを置き、大きさを変え、パネルごとにデータ・条件・グラフや表を組む（Power BI のように）。
# 1 つのダッシュボード＝{rows: グリッドの段の数, panels: [パネル]}。横はいつも GRID_COLS（12）列。段の高さは窓の高さを段の数で割る
# （画面はスクロールしない。どの大きさの窓でも全部のパネルが見える）。
# パネル: {id, x, y, w, h, title, visual, source, equip, body, filters, search, period, sort, top, basis}
#   visual … グラフの形（CHARTS。none は表だけ）・kpi（大きな数）・board（合わせた表。版 3.38.0。下の「合わせた表」）
#   source … lot・work・src:<キー>（データ元）。equip … 作業実績の設備のキー（空はすべての設備）
#   body   … 集計の組み方（行・列・値。集計表と同じ形。kpi は行が無くてよい）
#   filters・search … 数える行の条件（一覧と同じ形）。period … 期間（pivot.PERIODS）
#   sort   … 行の並べ方（""＝決まった順・desc＝値の大きい順・asc＝小さい順）。top … 上位いくつ（0＝パネルの大きさに合わせる）
#   basis  … 作業日の数え方（work＝現場歴・cal＝太陽暦）
#   emph   … 目立たせる（最初に見る数。淡い藍の地と藍の枠。2026-10-grid の 3 回目で決めた L）
#   calc   … 計算列（版 3.38.0）: {formulas: {列名: 式}, names: {元の列名: 表示名}}。組んだ PC の一覧の表示列の設定から、使う計算列の分だけ写す
#            （共通のダッシュボードをほかの PC で開いても同じ数になる。式は services/formula.py で画面と同じ答え）。
#            版 3.39.0 からパネルを組む所でも作れる（own: パネルで作った計算列の名前。一覧の表示列には入れない）
# 版 3.39.0（利用者の要望 2026-10）:
#   equips … 数える設備の名前の並び（空はすべて。複数選べる）。作業実績は設備のファイル、データ元は設備の列の値で見分ける
#   egroup … 設備のまとめ（合算）{mode, name, groups, set, rest}（clean_egroup）。合わせた表は表全体（行の段の設備）に効く
#   fmt    … 書式（clean_fmt。数値ラベル・横軸の日付の形・桁・単位・縦軸の範囲・凡例・補助線・基準線・色の組・系列の色・字の大きさ・数字の形と目標）
#   frame  … パネルの見せ方（FRAMES。emph は frame "emph" の前の版の書き方として読む）
#   値（measures）は services/aggregate.py の種類（統計・表し方 show・p 点・規格 lsl/usl）
# 版 3.40.0（利用者の要望 2026-10）:
#   esplit … 設備の分け方（split_of）: series（設備ごとに系列＝列の段に設備）・facet（設備ごとに小さな表・グラフを並べる）・sum（合算して 1 つ）。
#            空なら、設備を 2 つ以上選んだとき（グループでまとめたときも）は series、ほかは sum（今までどおり）
#   body.sub … 小計（表。行の段が 2 つ以上のとき。設備グループの段〈@egroup〉と設備を並べると、グループごとの小計）
#   link   … 別のデータを合わせる（clean_link。45度線管理図の目標と実績など）。データ（側）ごとに元・軸（合わせる段）・値・作り方
#            （そのまま／積み上げ）・役割（目標／実績）を決め、軸の値でそろえて 1 つの答えにする（routes/dashboard.py の _link_answer）
# 版 3.41.0（利用者の要望 2026-10）:
#   noslice … ダッシュボードのスライサー（画面の道具の行。期間・設備）に従わない。fmt.series … 系列ごとの数値ラベル・線
#   board の order.tree・glist … 行を設備グループの見出しの下にまとめる・グループの手で並べた順
# 版 3.48.0（利用者の要望 2026-10-21 の 3 回目）:
#   eorder … 設備を手で並べた順（設備の名前の並び。並びに無い設備は後ろに今の順。合わせた表は order.manual）
GRID_COLS = 12
ROWS_MAX = 16
EXTRA_VISUALS = ("kpi", "board", "gantt", "abc", "slicer", "now")
# 版 3.52.0（利用者の要望 2026-10-23）:
#   visual slicer … パネルに置くスライサー。行の段 1 つ（body.rows[0]＝列）の値と数を出し、押した値で同じデータのほかのパネルを絞る
#                    （選んだ値はこの PC の見え方。数え方はふつうのパネルと同じ集計）
OPS_VISUALS = ("gantt", "abc", "now")   # 稼働（ガントチャートと稼働率）・ABC 分析と換算係数（版 3.46.0。services/operation.py）・いまの作業（§9.630 ④）
SORTS = ("", "desc", "asc")
TOP_MAX = 60
_ID = re.compile(r"[A-Za-z0-9_-]{1,16}")


def _int(v, lo, hi, default):
    try:
        n = int(v)
    except (TypeError, ValueError):
        return default
    return max(lo, min(hi, n))


IN_MAX = 20000          # 値を選ぶ条件（in。値の並びの JSON）の字の長さ


def _filters(v):
    out = []
    for f in (v if isinstance(v, list) else [])[:MAX_FILTERS]:
        if isinstance(f, dict) and str(f.get("column") or "").strip() and str(f.get("op") or "").strip():
            op = str(f["op"]).strip()[:20]
            x = {"column": str(f["column"]).strip()[:200], "op": op, "value": "" if f.get("value") is None else str(f["value"])[:IN_MAX if op == "in" else 400]}
            if op == "in" and f.get("key") in ("date", "month", "year"):
                x["key"] = f["key"]
            out.append(x)
    return out


def _period(v):
    if not isinstance(v, dict) or v.get("kind") not in PERIODS_KEYS or not str(v.get("column") or "").strip():
        return None
    out = {"column": str(v["column"]).strip()[:200], "kind": v["kind"], "n": _int(v.get("n"), 1, 3660, 7)}
    if v["kind"] == "range":          # 日付で決める（版 3.49.0）
        days = [x for x in (_day(v.get("from")), _day(v.get("to"))) if x]
        if not days:
            return None
        out.update({"from": min(days), "to": max(days)})
    return out


def _day(v):
    t = str(v or "")[:10]
    return t if re.fullmatch(r"\d{4}-\d{2}-\d{2}", t) else ""


def clean_calc(v):
    """パネルの計算列 → {formulas, names}（字だけ・数と長さを限る）。無ければ None（一覧の並べ替えと同じ: formula.clean_calc）"""
    return formula.clean_calc(v) if isinstance(v, dict) else None


def _measure(m):
    """値（services/aggregate.py の形）。列があるかは数えるときに確かめる（ここは形だけ）。合わなければ None"""
    if not isinstance(m, dict) or m.get("agg") not in aggregate.AGGS:
        return None
    m = {**m, "column": str(m.get("column") or "")[:200]}
    try:
        out = aggregate.clean(m, lambda c: bool(c))
    except ValueError:
        if not m.get("expr"):
            return None
        return _measure({k: v for k, v in m.items() if k != "expr"})     # 読めない計算は外す（値そのものは残す）
    return {k: v for k, v in out.items() if not (k == "column" and not v)}


# ---------------------------------------------------------------- 設備の選び・まとめ・書式（版 3.39.0）
MAX_EQUIPS = 200
EGROUP_MODES = ("", "sum", "panel", "master")
EGROUP_RESTS = ("keep", "other", "hide")
MAX_EGROUPS = 24
SUM_NAME = "選んだ設備の計"


def _names(v, n=MAX_EQUIPS):
    out = []
    for x in (v if isinstance(v, list) else [])[:n]:
        t = str(x or "").strip()[:120]
        if t and t not in out:
            out.append(t)
    return out


def clean_egroup(v):
    """設備のまとめ → {mode, name, groups, set, rest}。mode: ""（まとめない）・sum（選んだ設備〈無ければ全部〉を 1 つに合算。名前 name）・
    panel（このパネルで決めたグループ groups: [{name, members}]）・master（設備グループのマスタのまとめ方 set）。
    rest … どのグループにも入らない設備: keep（そのまま）・other（その他にまとめる）・hide（出さない）。まとめないなら None"""
    if not isinstance(v, dict) or v.get("mode") not in EGROUP_MODES[1:]:
        return None
    mode = v["mode"]
    out = {"mode": mode, "rest": v.get("rest") if v.get("rest") in EGROUP_RESTS else "keep"}
    if mode == "sum":
        out["name"] = str(v.get("name") or "").strip()[:40] or SUM_NAME
    elif mode == "panel":
        gs = []
        for g in (v.get("groups") if isinstance(v.get("groups"), list) else [])[:MAX_EGROUPS]:
            if isinstance(g, dict) and str(g.get("name") or "").strip():
                gs.append({"name": str(g["name"]).strip()[:40], "members": _names(g.get("members"))})
        if not gs:
            return None
        out["groups"] = gs
    else:
        out["set"] = str(v.get("set") or "").strip()[:40]
        if not out["set"]:
            return None
    return out


def resolve_egroup(eg, equips, group_rows_for):
    """パネルの設備のまとめ → 数える形（pivot.query_many の egroups）。group_rows_for(set) → [{name, members}]（マスタ）"""
    if not eg:
        return None
    if eg["mode"] == "sum":
        return {"groups": [{"name": eg["name"], "members": list(equips or [])}], "rest": "other", "other": eg["name"]}
    groups = eg["groups"] if eg["mode"] == "panel" else group_rows_for(eg["set"])
    if not groups:
        return None
    return {"groups": groups, "rest": eg["rest"]}


FRAMES = ("card", "emph", "accent", "plain", "tint")
LABELS = ("auto", "none", "top", "inside", "both")
XDATES = ("auto", "md", "mdw", "d", "dw", "ymd", "ym", "w")
XROTS = ("auto", "0", "45", "90")
UNITS = ("auto", "none", "k", "man", "m", "oku")
LEGENDS = ("auto", "none", "top", "bottom")
SIZES = ("s", "m", "l")
PALETTES = ("", "vivid", "calm", "cud", "mono", "warm", "cool")
KPI_LOOKS = ("num", "bar", "gauge")
MAX_REFS = 4
MAX_COLORS = 40
SERIES_LABELS = ("top", "below", "off")
SERIES_KINDS = ("bar", "line", "area")        # 系列ごとの形（版 3.46.0。組み合わせのグラフ。どの推移・組み合わせの形でも効く）
SERIES_AXES = ("left", "right")
# 値の表示形式と見せ方（版 3.43.0。Excel のセルの書式設定の「表示形式」「配置」「フォント」に当たる。画面は static/js/num-format.js）
NUM_MAX = 160
NUM_CATS = ("num", "cur", "pct", "sci", "custom")
NUM_NEGS = ("minus", "tri", "paren", "red", "redtri")
ALIGNS = ("left", "center", "right")
VALIGNS = ("top", "middle", "bottom")
NSIZES = ("s", "l", "xl")


def _float(v):
    try:
        f = float(v)
    except (TypeError, ValueError):
        return None
    return f if f == f and abs(f) != float("inf") else None


EXPR_MAX = 60
UNIT_MAX = 12
# 数の計算に使える字（数・小数点・値〈x・X・値・全角〉・四則と累乗・かっこ・空白。全角の数と記号も）
_EXPR = re.compile(r"[0-9.xX値ｘＸ+\-*/^()×÷−–✕＋－＊／＾（）０-９．\s]+")


def clean_fmt(v):
    """書式 → 既定と違う物だけの dict（無ければ None）。
    labels（数値ラベル: auto・none・top〈上〉・inside〈棒の中。積み上げはそれぞれの段〉・both）・xdate（横軸の日付の形）・xrot（横軸の字の向き）・
    digits（小数の桁。-1＝自動）・unit（単位: auto〈万・億〉・none・k〈千〉・man〈万〉）・ymin/ymax（縦軸の範囲）・legend・grid（補助線）・
    refs（基準線 [{value, label, color}]）・palette（色の組）・colors（系列・項目の名前 → 色）・size（字の大きさ）・kpi（数字の形）・target（目標）・
    series（版 3.41.0。系列の名前 → {label: top〈上〉・below〈下〉・off〈出さない〉, dash: True〈破線〉, kind: bar・line・area〈形。版 3.46.0〉, axis: left・right}）・
    num（版 3.43.0。表示形式: Excel の書式コード）と numUi（その選び {cat, dec, sep, neg, pre, suf}）・align（横の配置）・valign（縦の配置）・
    nsize（字の大きさ s・l・xl）・bold（off で太字にしない）・ncolor（字の色）"""
    if not isinstance(v, dict):
        return None
    out = {}
    for k, choices, default in (("labels", LABELS, "auto"), ("xdate", XDATES, "auto"), ("xrot", XROTS, "auto"), ("unit", UNITS, "auto"),
                                ("legend", LEGENDS, "auto"), ("size", SIZES, "m"), ("palette", PALETTES, ""), ("kpi", KPI_LOOKS, "num")):
        x = str(v.get(k) or "")
        if x in choices and x != default:      # 既定は項目ごと（unit の m＝百万 は既定ではない・§9.795）
            out[k] = x
    d = _int(v.get("digits"), -1, 4, -1)
    if d >= 0:
        out["digits"] = d
    for k in ("ymin", "ymax", "target"):
        f = _float(v.get(k))
        if f is not None:
            out[k] = f
    if "ymin" in out and "ymax" in out and out["ymin"] >= out["ymax"]:
        out.pop("ymax")
    if v.get("grid") is False:
        out["grid"] = False
    refs = []
    for r in (v.get("refs") if isinstance(v.get("refs"), list) else [])[:MAX_REFS]:
        f = _float((r or {}).get("value")) if isinstance(r, dict) else None
        if f is not None:
            c = str(r.get("color") or "")
            refs.append({"value": f, "label": str(r.get("label") or "").strip()[:20], "color": c if _COLOR.fullmatch(c) else ""})
    if refs:
        out["refs"] = refs
    cs = {str(k)[:120]: str(c) for k, c in list((v.get("colors") if isinstance(v.get("colors"), dict) else {}).items())[:MAX_COLORS]
          if str(k).strip() and _COLOR.fullmatch(str(c))}
    if cs:
        out["colors"] = cs
    ss = {}
    for k, x in list((v.get("series") if isinstance(v.get("series"), dict) else {}).items())[:MAX_COLORS]:
        one = {**({"label": x["label"]} if x.get("label") in SERIES_LABELS else {}), **({"dash": True} if x.get("dash") is True else {}),
               **({"kind": x["kind"]} if x.get("kind") in SERIES_KINDS else {}), **({"axis": x["axis"]} if x.get("axis") in SERIES_AXES else {})} if isinstance(x, dict) else {}
        if str(k).strip() and one:
            ss[str(k)[:120]] = one
    if ss:
        out["series"] = ss
    code = str(v.get("num") or "").strip()[:NUM_MAX]
    if code:
        out["num"] = code
        ui = v.get("numUi") if isinstance(v.get("numUi"), dict) else {}
        if ui.get("cat") in NUM_CATS:
            out["numUi"] = {"cat": ui["cat"], "dec": _int(ui.get("dec"), 0, 6, 0), "sep": ui.get("sep") is not False,
                            "neg": ui.get("neg") if ui.get("neg") in NUM_NEGS else "minus",
                            "pre": str(ui.get("pre") or "")[:12], "suf": str(ui.get("suf") or "")[:12]}
    for k, choices in (("align", ALIGNS), ("valign", VALIGNS), ("nsize", NSIZES)):
        if v.get(k) in choices:
            out[k] = v[k]
    if v.get("bold") == "off":
        out["bold"] = "off"
    c = str(v.get("ncolor") or "")
    if _COLOR.fullmatch(c):
        out["ncolor"] = c
    # 版 3.45.0: expr（数の計算。画面が読む式〈num-format.js の expr〉。使える字だけ）・utext（数字の後ろの単位。空＝単位を出さない）
    e = str(v.get("expr") or "").strip()[:EXPR_MAX]
    if e and _EXPR.fullmatch(e):
        out["expr"] = e
    if isinstance(v.get("utext"), str):
        out["utext"] = v["utext"].strip()[:UNIT_MAX]
    return out or None


ESPLITS = ("", "series", "facet", "sum")
MAX_FACETS = 24


def split_of(p):
    """パネルの設備の分け方（esplit が空なら決める）→ series・facet・sum・""（分けない: 段に設備・設備グループがある・設備を見分けない形）"""
    body = p.get("body") or {}
    if p.get("link") or any(d.get("column") in ("@equip", "@egroup") for d in (body.get("rows") or []) + (body.get("cols") or [])):
        return ""
    eg = p.get("egroup") or {}
    if eg.get("mode") == "sum":
        return "sum"
    want = p.get("esplit") or ""
    if want:
        return want
    return "series" if len(p.get("equips") or []) >= 2 or eg.get("mode") in ("panel", "master") else "sum"


# ---------------------------------------------------------------- 別のデータを合わせる（版 3.40.0。link）
# 利用者の要望（2026-10）: 45度線管理図などの 2 つのデータが要る形は、1 つのデータの中の 2 つの値ではなく、別のデータ（例: 計画のデータ元と作業実績）
# から取る。どの段で軸を合わせるか・合わせた後にそのまま出すか積み上げる（累計）か・どちらが目標でどちらが実績かを、データ（側）ごとに決める。
#   link: {sides: [side（2〜4）], extra: [diff（実績−目標）・rate（実績÷目標 %）]}
#   side: {title, role: target（目標）・actual（実績）・base（基準＝比べる相手。全設備の平均など・§9.628）・""（比べる）, build: as（そのまま）・cum（積み上げ）, key: 段（軸。日付の列・作業日・設備など）,
#          measure: 値 1 つ, source・equip・equips・filters・search・period・basis・calc（ふつうのパネルと同じ）}
# 軸の値は、日（作業日の日・日付の列の年月日）・年月・年・設備名・字の値で、データが違っても同じ値なら同じ行にそろう（routes の _link_key）
LINK_ROLES = ("target", "actual", "base", "")
LINK_BUILDS = ("as", "cum")
LINK_EXTRAS = ("diff", "rate")
MAX_SIDES = 4


def clean_link(v, what):
    """パネルの link → 置く形（無ければ None）。データが 2 つ未満・軸が無ければ LayoutError"""
    if not isinstance(v, dict):
        return None
    raw = v.get("sides") if isinstance(v.get("sides"), list) else []
    if not raw:
        return None
    if not 2 <= len(raw) <= MAX_SIDES:
        raise LayoutError(f"{what}の合わせるデータは 2〜{MAX_SIDES} つです。")
    sides = []
    for i, x in enumerate(raw):
        if not isinstance(x, dict):
            raise LayoutError(f"{what}の合わせるデータの形が違います。")
        key = _dims([x.get("key")] if isinstance(x.get("key"), dict) else [])
        if not key:
            raise LayoutError(f"{what}の合わせるデータ {i + 1} に、軸（合わせる段）がありません。")
        m = _measure(x.get("measure")) or {"agg": "lots"}
        m.pop("show", None)            # 表し方（割合・累計など）は使わない（積み上げは build で決める）
        sides.append({**_data(x, f"{what}の合わせるデータ {i + 1}"), "title": str(x.get("title") or "").strip()[:40],
                      "role": x.get("role") if x.get("role") in LINK_ROLES else "", "build": x.get("build") if x.get("build") in LINK_BUILDS else "as",
                      "key": key[0], "measure": m})
    extra = [e for e in LINK_EXTRAS if e in (v.get("extra") if isinstance(v.get("extra"), list) else [])]
    return {"sides": sides, **({"extra": extra} if extra else {})}


def side_query(link, i, panel):
    """合わせるデータ i → ふつうのパネルと同じ形（数えるため）。パネルの絞り込み（設備・条件）は、どのデータにも足す"""
    x = link["sides"][i]
    return {**{k: x[k] for k in ("source", "equip", "search", "period", "basis") if k in x}, **({"calc": x["calc"]} if x.get("calc") else {}),
            **({"equips": panel.get("equips") or x["equips"]} if panel.get("equips") or x.get("equips") else {}),
            "filters": (x.get("filters") or []) + (panel.get("filters") or []),
            "visual": "none", "body": {"rows": [x["key"]], "cols": [], "measures": [x["measure"]], "sub": False, "grand": True}}


def _data(p, what):
    """数える元と行の決め方（パネルと、合わせた表の列のまとまりで同じ形）: source・equip・filters・search・period・basis・calc"""
    src = str(p.get("source") or "")
    if not is_source(src):
        raise LayoutError(f"{what}のデータ（src:<キー>・rec・plan）が違います。")
    out = {"source": src, "equip": str(p.get("equip") or "")[:40], "filters": _filters(p.get("filters")), "search": str(p.get("search") or "").strip()[:200],
           "period": _period(p.get("period")), "basis": "cal" if p.get("basis") == "cal" else "work"}
    eq = _names(p.get("equips"))
    if eq:
        out["equips"] = eq
    calc = clean_calc(p.get("calc"))
    if calc:
        out["calc"] = calc
    return out


# ---------------------------------------------------------------- 合わせた表（版 3.38.0。visual board）
# 行の段（rows。既定は設備）を共通にして、列のまとまり（groups。1〜4）を横に並べる 1 枚の表。まとまりごとにデータ・値・列の段・期間・条件を
# ほかのパネルと同じ組み方で決める（数え方もほかのパネルと同じ 1 か所）。行は行の段の鍵（設備なら設備名）でそろえる。
#   group: {title, source, equip, filters, search, period, basis, calc, measure: {agg, column}, cols: [段]（0〜2）,
#           look: bar（棒と数）・heat（数と濃淡）・num（数だけ）・stack（列の内訳を 1 本の帯に積む）・share（行の計に対する割合 %）・
#                 dot（点と数）・signal（しきい値で 3 色の信号）・spark（列の段〈日など〉の移りを小さな線で）,
#           total: 列の段があるとき計の列を出す, zero: 計が 0 の行に印（ほかのまとまりに数がある行）,
#           color: 色（"" ＝データの種類の色・#rrggbb）, limits: {warn, alert, dir: high〈大きいと悪い〉・low}（信号・濃淡の色の境）}
#   order: {by: value（まとまり group の計の大きい・小さい順 dir）・name（名前の順）・equip（作業実績の設備の並び〈マスタ管理で決めた順〉）・
#           manual（手で並べた list の順。list に無い行は後ろに名前の順）, group, dir: desc|asc, list: [行の鍵], hide: [隠す行の鍵]}
BOARD_LOOKS = ("bar", "heat", "num", "stack", "share", "dot", "signal", "spark")   # 版 3.39.0 で 3 → 8
BOARD_ORDERS = ("value", "name", "equip", "manual")
MAX_GROUPS = 4
MAX_ORDER = 200
_COLOR = re.compile(r"#[0-9a-fA-F]{6}")


def _keys(v):
    return [str(x)[:120] for x in (v if isinstance(v, list) else [])[:MAX_ORDER] if str(x).strip()]


def clean_group(g, i):
    if not isinstance(g, dict):
        raise LayoutError("列のまとまりの形が違います。")
    title = str(g.get("title") or "").strip()[:40]
    out = {"title": title, **_data(g, f"列のまとまり「{title or i + 1}」"),
           "measure": _measure(g.get("measure")) or {"agg": "lots"}, "cols": _dims(g.get("cols"))[:2],
           "look": g.get("look") if g.get("look") in BOARD_LOOKS else "num", "total": bool(g.get("total", True)), "zero": bool(g.get("zero")),
           "color": str(g.get("color") or "") if _COLOR.fullmatch(str(g.get("color") or "")) else ""}
    lim = g.get("limits") if isinstance(g.get("limits"), dict) else {}
    lim = {k: f for k in ("warn", "alert") if (f := _float(lim.get(k))) is not None}, lim.get("dir")
    if lim[0]:
        out["limits"] = {**lim[0], "dir": "low" if lim[1] == "low" else "high"}
    return out


def clean_board(p, what):
    groups = p.get("groups") if isinstance(p.get("groups"), list) else []
    if not groups:
        return board_default()
    if len(groups) > MAX_GROUPS:
        raise LayoutError(f"{what}の列のまとまりは {MAX_GROUPS} つまでです。")
    rows = _dims([p.get("rows")] if isinstance(p.get("rows"), dict) else [])
    o = p.get("order") if isinstance(p.get("order"), dict) else {}
    gs = [clean_group(g, i) for i, g in enumerate(groups)]
    # noTotal（§9.628）… 見出しの「計」を出さない（同じ数を上の数字のパネルが言うとき。同じ数を 2 か所に出さない）
    extra = {k: v for k, v in (("equips", _names(p.get("equips"))), ("egroup", clean_egroup(p.get("egroup"))), ("filters", _filters(p.get("filters"))),
                               ("noTotal", p.get("noTotal") is True)) if v}
    return {**extra, "rows": rows[0] if rows else {"column": "@equip", "part": ""}, "groups": gs,
            "order": {"by": o.get("by") if o.get("by") in BOARD_ORDERS else "value", "group": _int(o.get("group"), 0, len(gs) - 1, 0),
                      "dir": "asc" if o.get("dir") == "asc" else "desc", "list": _keys(o.get("list")), "hide": _keys(o.get("hide")),
                      # tree（版 3.41.0）… 行を設備グループ（まとめ方の名前）の見出しの下にまとめる。glist … 手で並べたグループの順
                      **({"tree": str(o["tree"]).strip()[:40], "glist": _keys(o.get("glist"))} if rows_is_equip(rows) and str(o.get("tree") or "").strip() else {})}}


def rows_is_equip(rows):
    return not rows or rows[0].get("column") == "@equip"


def board_query(board, i):
    """合わせた表の列のまとまり i → ふつうのパネルと同じ形（数えるため。routes/dashboard.py が 1 つずつ数える）"""
    g = board["groups"][i]
    # 表全体の設備の選び・まとめ・条件（版 3.39.0）は、どのまとまりにも効く（条件はまとまりの条件に足す）
    whole = {k: board[k] for k in ("equips", "egroup") if board.get(k)}
    return {**{k: g[k] for k in ("source", "equip", "search", "period", "basis") if k in g}, **({"calc": g["calc"]} if g.get("calc") else {}),
            **({"equips": g["equips"]} if g.get("equips") else {}), **whole, "filters": (g.get("filters") or []) + (board.get("filters") or []),
            "visual": "none", "body": {"rows": [board["rows"]], "cols": g["cols"], "measures": [g["measure"]], "sub": False, "grand": True}}


YESTERDAY = {"column": "@workday", "kind": "yesterday"}
DONE = {"column": "状態", "op": "eq", "value": "完了"}       # 測定データ（rec）の「完了」だけ


def board_default():
    """合わせた表の既定の組み: 設備ごとの仕掛ロット数（棒・大きい順）と、前日（現場歴）の直ごとの測定の完了ロット数（濃淡・計・0 の印）。
    元は役割で書く（role:仕掛。データソースのキーを変えても同じ表が開く・backend/dashboard/sources.py が解く）"""
    return {"rows": {"column": "@equip", "part": ""},
            "groups": [{"title": "仕掛ロット数", "source": "role:仕掛", "equip": "", "filters": [], "search": "",
                        "period": None, "basis": "work", "measure": {"agg": "lots"}, "cols": [], "look": "bar", "total": True, "zero": False, "color": ""},
                       {"title": "", "source": "rec", "equip": "", "filters": [DONE], "search": "",
                        "period": dict(YESTERDAY, n=7), "basis": "work", "measure": {"agg": "lots"}, "cols": [{"column": "@shift", "part": ""}],
                        "look": "heat", "total": True, "zero": True, "color": ""}],
            "order": {"by": "value", "group": 0, "dir": "desc", "list": [], "hide": []}}


def clean_panel(p, i, rows):
    """画面から来たパネル → 置く形（知らない物は外す・大きさはグリッドに収める）。合わなければ LayoutError"""
    if not isinstance(p, dict):
        raise LayoutError("パネルの形が違います。")
    pid = str(p.get("id") or "")
    pid = pid if _ID.fullmatch(pid) else f"p{i + 1}"
    w, h = _int(p.get("w"), 1, GRID_COLS, 4), _int(p.get("h"), 1, rows, 2)
    out = {"id": pid, "x": _int(p.get("x"), 0, GRID_COLS - w, 0), "y": _int(p.get("y"), 0, rows - h, 0), "w": w, "h": h,
           "title": str(p.get("title") or "").strip()[:60]}
    visual = p.get("visual") if p.get("visual") in CHARTS + EXTRA_VISUALS else "column"
    out["visual"] = visual
    frame = p.get("frame") if p.get("frame") in FRAMES else ("emph" if p.get("emph") else "card")
    out["emph"] = frame == "emph"            # 前の版の画面のため（frame と同じ物）
    if frame != "card":
        out["frame"] = frame
    fmt = clean_fmt(p.get("fmt"))
    if fmt:
        out["fmt"] = fmt
    if p.get("noslice") is True:
        out["noslice"] = True          # ダッシュボードのスライサーに従わない（版 3.41.0）
    what = f"パネル「{out['title'] or pid}」"
    if visual == "board":
        return {**out, **clean_board(p, what)}
    body = p.get("body") if isinstance(p.get("body"), dict) else {}
    ms = [m for m in map(_measure, (body.get("measures") if isinstance(body.get("measures"), list) else [])[:MAX_MEASURES]) if m]
    rows_ = _dims(body.get("rows"))
    out.update(_data(p, what),
               # 段は集計表の組み方と同じ形（_dims）。小計は表で行の段が 2 つ以上のとき（版 3.40.0）
               body={"rows": rows_, "cols": _dims(body.get("cols")), "measures": ms or [{"agg": "lots"}],
                     "sub": bool(body.get("sub")) and visual == "none" and len(rows_) > 1, "grand": bool(body.get("grand", visual in ("none", "kpi"))),
                     "chartAt": _int(body.get("chartAt"), 0, 3, 0), "labels": bool(body.get("labels", True))},
               sort=p.get("sort") if p.get("sort") in SORTS else "", top=_int(p.get("top"), 0, TOP_MAX, 0))
    eg = clean_egroup(p.get("egroup"))
    if eg:
        out["egroup"] = eg
    if p.get("esplit") in ESPLITS[1:]:
        out["esplit"] = p["esplit"]
    eo = _names(p.get("eorder"))
    if eo:
        out["eorder"] = eo           # 設備を手で並べた順（版 3.48.0。表・グラフ・系列・ガントの行・ABC の設備の札）
    if visual in OPS_VISUALS:
        # 作業開始と作業終了の列が要る（無ければ数えるときに断る・backend/dashboard/ops.py）
        out["ops"] = clean_ops(p.get("ops"))
        out["body"]["rows"], out["body"]["cols"] = [], []
        out.pop("egroup", None)
        out.pop("esplit", None)
        return out
    link = clean_link(p.get("link"), what)
    if link:
        out["link"] = link
        return out
    if visual not in ("kpi", "none") and not out["body"]["rows"]:
        raise LayoutError(f"{what}は行の段が要ります（大きな数にするなら「数字」の形を選んでください）。")
    return out


# ---------------------------------------------------------------- 稼働・ABC 分析（版 3.46.0。visual gantt・abc）
# ops: {end: 作業終了の列（"" は見つける）, label: 棒の字の列, color: 棒の色分けの列, cls: 品種の列（ABC・換算係数。字か、組み合わせる列の並び）,
#       qty: 量（lots＝本数・time＝作業時間・数の列の名前＝その合計）, base: 換算の基準（avg・top・品種の値）, a・b: ABC の線（累積構成比 %）}
# 版 3.48.0（利用者の要望 2026-10-21 の 3 回目の 5・6・7）:
#       start: 作業開始の列（"" は見つける）・span: 全設備の作業時間の取り方（sum＝各設備の積み上げ・lead＝リードタイム。operation.SPANS）・
#       hide: ABC 分析の出さない項目（ABC_ITEMS の鍵の並び）
#       lims: ABC の線（累積構成比 % の昇順の並び。いくつでも。版 3.51.0。前の a・b は lims [a, b] として読む）・rankBy: "each"＝品種ごとに 1 段（A, B, C, … 上限なし）
ABC_A, ABC_B = 70.0, 90.0
ABC_LIMS_MAX = 50         # 線の数の上限（51 段。段の名前は A〜Z の次が AA・AB …）
# ABC 分析の表示項目（出す・出さないを選べる物）: 構成比・累積・ABC（ランク。棒の色と A・B の線も）・平均作業・換算係数・換算本数・パレート図・下の段の計
ABC_ITEMS = ("share", "occ", "lshare", "cum", "rank", "avg", "factor", "conv", "chart", "foot", "tabs")   # tabs＝設備の札（§9.630）     # occ・lshare（占有時間・負荷構成比）は版 3.49.0


def clean_ops(v):
    v = v if isinstance(v, dict) else {}
    col = lambda k: str(v.get(k) or "").strip()[:200]       # noqa: E731
    lims = abc_lims(v)
    out = {k: col(k) for k in ("start", "end", "label", "color") if col(k)}
    if v.get("span") == "lead":
        out["span"] = "lead"
    # 予定と実績を 1 つのガントに（§9.630 ②。作業予定の元だけ）: 実績（作業開始〜作業終了）の棒に、まだ終わっていない行の予定（予定開始〜予定終了）を重ねる
    if v.get("plan") is True:
        out["plan"] = True
    # 行の名前の下にいまの作業を書かない（同じダッシュボードに「いまの作業」のパネルがあるとき。2 か所に出さない）
    if v.get("nowRow") is False:
        out["nowRow"] = False
    # 基準の期間（地点 A。版 3.49.0。利用者の要望 2026-10-21 の 4 回目の 3）: この期間の換算係数で、パネルの期間（地点 B）の本数を換算する
    ref = _period({**v["refPeriod"], "column": "@workday"}) if isinstance(v.get("refPeriod"), dict) else None
    if ref:
        out["refPeriod"] = ref
    hide = [x for x in ABC_ITEMS if x in (v.get("hide") if isinstance(v.get("hide"), list) else [])]
    if hide:
        out["hide"] = hide
    # 品種の列（版 3.47.0）: 1 つなら字・いくつか（組み合わせで分ける。operation.MAX_CLS まで）なら列の並び
    cls = [str(x or "").strip()[:200] for x in v.get("cls")] if isinstance(v.get("cls"), list) else [col("cls")]
    cls = [x for x in dict.fromkeys(cls) if x][:4]
    if cls:
        out["cls"] = cls[0] if len(cls) == 1 else cls
    qty, base = col("qty"), str(v.get("base") or "").strip()[:120]
    out.update({"qty": qty or "lots", "base": base or "avg"})
    if lims != [ABC_A, ABC_B]:
        out["lims"] = lims
    if v.get("rankBy") == "each":
        out["rankBy"] = "each"
    return out


def abc_lims(v):
    """ABC の線（lims。無ければ前の a・b）→ 0 より大きく 100 以下・同じ線は 1 本・昇順の並び（ABC_LIMS_MAX 本まで）。1 本も無ければ既定の [70, 90]"""
    raw = v.get("lims") if isinstance(v.get("lims"), list) else [v.get("a", ABC_A), v.get("b", ABC_B)]
    xs = sorted({round(min(100.0, x), 4) for x in (_float(r) for r in raw) if x is not None and x > 0})
    return xs[:ABC_LIMS_MAX] or [ABC_A, ABC_B]


# 自設備の印（この端末の使用設備。画面が問い合わせる前に置き換える・static/js/dash/dashboard.js）
MINE = "@mine"
