"""records_plan.py: 測定データを読む順序と合わせ方（純粋な部分・§9.718）。

`db_access`が材料（設備フォルダの一覧・写しの場所・ファイルの読み）を集めて渡し、ここは**順序と合わせ方だけ**を答える。
Rust の`records_plan.rs`と同じ答え（試験表`records_plan`で見張る）。何も読まない・書かない。
"""


def paths_all(share_files, meas_db, export):
    """読む置き場の全部（設備フォルダ→この端末の記録→閲覧用複製）。同じ物は1回だけ・無い物（None）は飛ばす。"""
    out = []
    seen = set()
    for p in list(share_files) + [meas_db, export]:
        if p is None:
            continue
        k = str(p)
        if k in seen:
            continue
        seen.add(k)
        out.append(p)
    return out


def read_plan(paths, targets, mine, read):
    """置き場ごとに（実物, 実際に開くファイル or None）。他の端末が書くファイルは写しを指す（写しが無ければ None）。
    `targets`＝（鍵, 実物）の並び・`mine`＝この端末が書いた実物の集まり・`read(鍵, 実物)`＝写しの場所（無ければ None）。"""
    by_path = {str(remote): key for key, remote in targets}
    out = []
    for real in paths:
        key = by_path.get(str(real))
        if key and str(real) not in mine:
            out.append((real, read(key, real)))
        else:
            out.append((real, real))
    return out


def merged(plan, share, rows_of):
    """読み先ごとの行を、記録IDごとに更新日時が新しい版へ合わせる。`share`＝共有の置き場（無ければ None）。
    `inShare`＝その版が共有の置き場にあるか（置き場が未設定なら全部 True）。同じ日時なら共有側の印を立てる。"""
    merged_ = {}
    seen = set()
    for real, use in plan:
        if use is None or str(use) in seen:
            continue
        seen.add(str(use))
        in_share = share is None or str(real).startswith(share)
        for row in rows_of(use):
            rid = row.get('id')
            if not rid:
                continue
            row = dict(row, inShare=in_share)
            existing = merged_.get(rid)
            if existing is None or (row.get('updated_at') or '') > (existing.get('updated_at') or ''):
                merged_[rid] = row
            elif in_share and (row.get('updated_at') or '') == (existing.get('updated_at') or ''):
                existing['inShare'] = True
    return list(merged_.values())
