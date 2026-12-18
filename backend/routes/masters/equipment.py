"""masters/equipment.py: 設備マスタ。

`masters.py`（73ルート・2,093行）から段へ分けた（§9.333、REVIEW 3-10）。
**Blueprintは`_base.py`の1つ**なので、URLも`_WRITE_ALLOWED_MODES`／
`_ENDPOINT_EXTRA_MODES`の鍵（`masters.<関数名>`）も1つも変わらない。
ロジックは移しただけ。
"""
from flask import jsonify
from ..common import api_guard
from ...db_access import DBS, connect, tables
from ...access_mode import request_user_id
from ..body import body, any_
from ... import schedule_calc
from ._base import bp
from ...repositories.master_repo import (
 EQUIPMENT_MASTER_TABLE,
 ensure_equipment_master_table,
 equipment_master_rows,
 EQUIPMENT_FEATURES,
 EQUIPMENT_FEATURE_KEYS,
 EQUIPMENT_FEATURE_EFFECTS,
 equipment_disabled_features,
 MEASURE_ITEMS,
 MEASURE_ITEM_KEYS,
 MEASURE_ITEM_EFFECT,
 MEASURE_ITEM_FEATURE,
 equipment_disabled_measure_items,
 equipment_allows,
 STRIP_LIMIT,
 DEFAULT_MAX_STRIPS,
 clamp_max_strips,
 EQUIPMENT_KINDS,
 normalize_equipment_kind,
 STANDARD_MINUTES_MAX,
 normalize_standard_minutes,
 MAX_LINE_SPEED_MAX,
 normalize_max_line_speed,
 equipment_door,
 field_reorder_terminal_count,
 RUN_MODES,
 normalize_run_mode)


@bp.get('/api/equipment-master')
def equipment_master_list():
 try:
  path=DBS['MASTER']['path']
  with connect(path,False) as c:
   before=EQUIPMENT_MASTER_TABLE in tables(c);rows=equipment_master_rows(c)
   items=[{'id':r[0],'name':str(r[1] or '').strip(),'order':r[2] or 0,'active':True,'updated_at':r[4].isoformat() if r[4] else None,'updated_by':(str(r[5]).strip() if len(r)>5 and r[5] else ''),
            # 最大条数は未設定なら空で返す(画面側が「既定40」と補って見せる)。
            'maxStrips':('' if (len(r)<7 or r[6] in (None,'')) else int(r[6])),
            'maxStripsEffective':clamp_max_strips(r[6] if len(r)>6 else None),
            # 区分(コイル/板、§9.85)。未設定は空で返す(画面が「未設定」と見せる)。
            'kind':normalize_equipment_kind(r[7] if len(r)>7 else ''),
            # 1ロットあたりの標準時間(分、§9.114)。未設定は空("")で返す
            # ——0を返すと「0分」という設定に見えるが、そんな作業は無い。
            'standardMinutes':('' if (len(r)<9 or normalize_standard_minutes(r[8]) is None)
                               else normalize_standard_minutes(r[8])),
            # 最大ライン速度(m/min、§9.231 ①)。未設定は空("")で返す
            # ——0を返すと「上限0」という設定に見えるが、そんなラインは無い。
            'maxLineSpeed':('' if (len(r)<10 or normalize_max_line_speed(r[9]) is None)
                            else normalize_max_line_speed(r[9])),
            # 使える機能（§9.302）。**画面は綴りから判断しない**——効いている
            # 真偽値をそのまま渡す（§9.163。空欄＝すべて使える、という約束を
            # 画面へ書き写さないため）。`disabledFeatures`は編集画面のため。
            'features':{k:equipment_allows(r[10] if len(r)>10 else '',k)
                        for k in EQUIPMENT_FEATURE_KEYS},
            'disabledFeatures':sorted(equipment_disabled_features(r[10] if len(r)>10 else ''),
                                      key=lambda k:EQUIPMENT_FEATURE_KEYS.index(k)),
            # 使う入力内容（§9.392）。**並びは語彙の順**——保存値の書き順に
            # 引きずられると、画面の札が設備ごとに違う順で並ぶ。
            'disabledMeasureItems':[k for k in MEASURE_ITEM_KEYS
                                    if k in equipment_disabled_measure_items(
                                      r[11] if len(r)>11 else '')],
            # 作業スケジュールの運用モード（§9.588）。保存値の空欄＝通常。**鍵で返す**（呼び名は`runModes`）。
            'runMode':(normalize_run_mode(r[12] if len(r)>12 else '') or RUN_MODES[0][0])}
           for r in rows]
  return jsonify(ok=True,items=items,table=EQUIPMENT_MASTER_TABLE,created=not before,empty=len(items)==0,
                 stripLimit=STRIP_LIMIT,defaultMaxStrips=DEFAULT_MAX_STRIPS,
                 standardMinutesMax=STANDARD_MINUTES_MAX,
                 maxLineSpeedMax=MAX_LINE_SPEED_MAX,
                 equipmentKinds=list(EQUIPMENT_KINDS),
                 # 機能の語彙は**サーバーが答える**（§9.163）——画面へ写すと、
                 # 機能を1つ足したときに直す場所が2つになる。
                 equipmentFeatures=[{'key':k,'label':l,'note':n,
                                     'off':EQUIPMENT_FEATURE_EFFECTS.get(k,('',''))[0],
                                     'keep':EQUIPMENT_FEATURE_EFFECTS.get(k,('',''))[1]}
                                    for k,l,n in EQUIPMENT_FEATURES],
                 # 入力内容の語彙も**サーバーが答える**（§9.163）。
                 measureItems=[{'key':k,'label':l,'note':n} for k,l,n in MEASURE_ITEMS],
                 # 外したら何が起き、何が残るか（§9.542 効き先の図）。
                 measureItemEffect={'feature':MEASURE_ITEM_FEATURE,'off':MEASURE_ITEM_EFFECT[0],'keep':MEASURE_ITEM_EFFECT[1]},
                 # 運用モードの語彙（§9.588・説明もサーバーが持つ）。
                 runModes=[{'key':k,'label':l,'note':n} for k,l,n in RUN_MODES],
                 master_path=str(path))
 except Exception as e:return jsonify(error=f'設備マスタ読込失敗: {e}',master_path=str(DBS['MASTER']['path'])),500

@bp.post('/api/equipment-master/delete')
@api_guard('設備マスタ削除失敗')
def equipment_master_delete():
 x=body({'force': any_, 'id': any_});eid=x.get('id');uid=request_user_id(x);force=x.flag('force')
 if eid is None:return jsonify(error='削除対象IDがありません。'),400
 path=DBS['MASTER']['path']
 with connect(path,False) as c:
  ensure_equipment_master_table(c);cur=c.cursor()
  cur.execute('SELECT [設備名] FROM [設備マスタ] WHERE [設備ID]=?',[eid]);row=cur.fetchone();name=str(row[0]).strip() if row and row[0] else ''
  # docs/SCHEDULE_MODE_DESIGN.md §5.0.1: まず拒否して内訳を提示し、
  # 利用者が再確認のうえforce:trueで再送した場合のみ実際に削除する。
  # スケジュール側の参照はDBへ一切書き込まない読み取り専用の確認のみ
  # (削除してもスケジュール側のデータは履歴として残る)。
  references_check_failed=False
  if name and not force:
   references=schedule_calc.equipment_reference_counts(name)
   if references is None:
    # 共有ファイルの取得自体に失敗(Box未接続等)。確認できないだけで、
    # 削除自体をブロックする理由にはしない(§5.0.1)。
    references_check_failed=True
   else:
    references['fieldReorderTerminals']=field_reorder_terminal_count(c,name)
    if any(v>0 for v in references.values()):
     return jsonify(error='この設備には関連するスケジュールデータがあります。',
                     code='schedule_references_exist',references=references),409
  # 物理削除ではなく無効化し、履歴を残す。**書くのは Rust の口**（§9.754）——無効化と、オペレータ設備の割当から外す片付けまで。
  if equipment_door(c,{'op':'delete','id':eid,'uid':uid}) is None:
   return jsonify(error='設備マスタの書く口に届きません。'),503
 return jsonify(ok=True,id=eid,updated_by=uid,referencesCheckFailed=references_check_failed)
