"""plan_lab.py: 一時のファイルに予定を作り、製品の Rust に展開を聞く（§9.798）。

Rust の網は `plan_lab.rs`（§9.815）。ここはまだ Python の`test_boxactual`・`test_lotident`だけが使う。

予定の計算を見る網が同じ形の材料を使う。行は直に書く（「もう書いてある」状態を作るだけ。製品の書き手は `schedule_plan_write.rs`）。
"""
import json
import pathlib
import shutil
import sqlite3
import tempfile
from datetime import datetime

from core_ask import ask

def record(rid, lot, start, end, status='完了', equipment='', casting=None, updated=None, created=None):
    """測定バックアップの1行（鍵は ロット番号・鋳造番号・製造材質）。"""
    p = {'basic': {'lotNo': lot, 'castingNo': 'C' + lot if casting is None else casting, 'mfgMaterial': 'A5052'},
         'settings': {'registeredEquipment': equipment},
         'workTime': {'startAt': start and start.isoformat(), 'endAt': end and end.isoformat()}}
    if created:
        p['createdAt'] = created.isoformat()
    return {'id': rid, 'status': status, 'updated_at': (updated or end or start).isoformat(), 'equipment': equipment,
            'payload': json.dumps(p, ensure_ascii=False)}


class Lab:
    """1つの設備の一時の置き場。`with` を抜けたら消す。"""

    def __init__(self, equipment, now=None, mode=''):
        self.equipment = equipment
        self.now = now or datetime.now().replace(second=0, microsecond=0)
        self.tmp = pathlib.Path(tempfile.mkdtemp(prefix='wl_plan_'))
        self.master_path = self.tmp / 'master.sqlite3'
        ask('plan', 'make_master', str(self.master_path))
        self.master = sqlite3.connect(self.master_path)
        self.add_equipment(equipment, mode)
        self.hits, self.conf = {}, None   # 完了突合の答え（ロット番号 → 答え。無いロットは「仕掛にある」）・ロットの見分け方
        self.sources = self.work = None   # 本物のファイルで突き合わせるとき: 読み先（鍵 → path・pattern・preferred）と仕掛の鍵
        self.defs = []                    # 完了突合の定義

    def __enter__(self):
        return self

    def __exit__(self, *_):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def add_equipment(self, name, mode='', standard=None):
        self.master.execute('INSERT INTO [設備マスタ] ([設備名],[表示順],[有効],[運用モード],[標準時間分]) VALUES (?,10,-1,?,?)',
                            [name, mode, standard])
        self.master.commit()

    def plan(self, name, rows):
        """予定の表。rows は (鍵, 種別, ロット番号, 見積分[, 列の上書き])。"""
        return Plan(self, self.tmp / f'{name}.sqlite3', rows)


class Plan:
    def __init__(self, lab, path, rows):
        self.lab, self.path, self.ids = lab, path, {}
        ask('plan', 'make_shared', str(path))
        self.db = sqlite3.connect(path)
        for row in rows:
            self.add(*row)

    def add(self, key, kind, lot='', est=60, more=None, detail=None):
        d = {'lotNo': lot, 'castingNo': 'C' + lot, 'mfgMaterial': 'A5052'} if lot else {}
        cols = {'設備名': self.lab.equipment, '表示順': len(self.ids) + 1, '種別': kind, 'ロット番号': lot, '鋳造番号': 'C' + lot if lot else '',
                '予定名称': '段取り替え' if kind == '設備停止' else '', '明細JSON': json.dumps({**d, **(detail or {})}, ensure_ascii=False),
                '見積分': est, '状態': '予定', '有効': 1, **(more or {})}
        cur = self.db.execute('INSERT INTO [作業予定] (%s) VALUES (%s)' % (','.join(f'[{c}]' for c in cols), ','.join('?' * len(cols))),
                              list(cols.values()))
        self.ids[key] = cur.lastrowid
        self.db.commit()

    def spec(self, now=None, records=(), equipment=None):
        lab = self.lab
        return {'shared': str(self.path), 'master': str(lab.master_path), 'equipment': equipment or lab.equipment,
                'now': (now or lab.now).isoformat(timespec='seconds'), 'records': list(records), 'hits': lab.hits, 'conf': lab.conf,
                'sources': lab.sources, 'work': lab.work, 'defs': lab.defs}

    def expand(self, now=None, records=(), equipment=None):
        """展開した予定。戻り値: (応答の材料ぜんぶ, 鍵 → 行)。"""
        out = ask('plan', 'expand', self.spec(now, records, equipment))
        by = {e['id']: e for e in out['entries'] if not e.get('unplanned')}
        return out, {k: by[i] for k, i in self.ids.items() if i in by}
