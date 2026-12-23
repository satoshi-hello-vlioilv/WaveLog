"""py_body.py: 前の書く口が本文を読んでいた形（oracle の3本だけが使う・製品は Rust の`master_http::body_of()`）。

 * `None` は「送っていない」。型を直しても `None` のまま（空で送った `''` と混ぜない）。
 * 辞書のように読める（`x['k']`／`x.get('k')`／`'k' in x`）。`strict=True` は知らない鍵を断る（「誰が・どの端末で」の鍵は通す）。

型の印: `str`（前後の空白を落とす）・`int`・`float`・`flag`（入/切の呼び名も）・`list`・`dict`・`any_`（そのまま）
"""
from backend.flags import flag_of

# 型の印。`str`/`int`/`float`/`list`/`dict` は組み込みの型をそのまま使う
# （読む人が調べずに分かる）。組み込みに無い2つだけ名前を持つ。
flag = 'flag'
any_ = 'any'

# 「誰が・どの端末で」（§9.180）。spec に書かれていなくても通す。誰か（`USER_KEYS`）は書く口（Rust）へそのまま渡し、
# 無ければ口がこの端末の人にする（§9.808）。
USER_KEYS = ('user_id', 'userId', 'updated_by', '更新者ID')
IDENTITY_KEYS = USER_KEYS + ('pc_name', 'pcName', '端末名')


def _one(key, kind, v):
 """1つの値を型へ。**`None` は `None` のまま**（送っていない）。"""
 if v is None:
  return None
 if kind is str:
  return str(v).strip()
 if kind is int or kind is float:
  if isinstance(v, str) and not v.strip():
   return None
  try:
   return int(v) if kind is int else float(v)
  except (TypeError, ValueError):
   raise ValueError(f'{key} は数で指定してください（受け取った値: {v!r}）')
 if kind == flag:
  return flag_of(v)
 if kind is list:
  if not isinstance(v, list):
   raise ValueError(f'{key} は並びで指定してください（受け取った値: {type(v).__name__}）')
  return v
 if kind is dict:
  if not isinstance(v, dict):
   raise ValueError(f'{key} はまとまりで指定してください（受け取った値: {type(v).__name__}）')
  return v
 return v


class Body:
 """spec どおりに読んだ本文。辞書のようにも、属性でも読める。"""

 def __init__(self, spec, raw, strict=False):
  self.spec = dict(spec or {})
  self.raw = dict(raw or {})
  self.strict = strict
  if strict:
   unknown = [k for k in self.raw
              if k not in self.spec and k not in IDENTITY_KEYS]
   if unknown:
    raise ValueError('知らない項目です: ' + '、'.join(sorted(str(k) for k in unknown)))
  self._v = {}
  for k, kind in self.spec.items():
   self._v[k] = _one(k, kind, self.raw.get(k))

 # ---- 辞書として読む（既存の関数へそのまま渡せるように） ----
 def get(self, key, default=None):
  if key in self._v:
   v = self._v[key]
   return default if v is None else v
  v = self.raw.get(key)
  return default if v is None else v

 def __getitem__(self, key):
  return self.get(key)

 def __contains__(self, key):
  # **辞書と同じ「本文に在ったか」**（`in` を「値が空でない」に変えると、
  # 「送った鍵だけ書く」（§9.212 ②）の判定が空文字で崩れる）。
  return key in self.raw

 def __iter__(self):
  return iter(self.raw)

 def keys(self):
  return self.raw.keys()

 # ---- 宣言した鍵は属性でも読める ----
 def __getattr__(self, key):
  v = self.__dict__.get('_v')
  if v is not None and key in v:
   return v[key]
  raise AttributeError(f'{key} は spec に宣言されていません')

 # ---- 「送ったか」を見る ----
 def sent(self, key):
  """その鍵が本文に在ったか（値が空でも True）。"""
  return key in self.raw

 def given(self):
  """**送った鍵だけ**を型変換して返す（§9.212 ②の「渡した鍵だけ書く」）。"""
  return {k: self._v[k] for k in self.spec if k in self.raw}

 # ---- よく使う読み方 ----
 def text(self, key, default=''):
  """文字として。送っていなければ `default`。"""
  v = self.get(key)
  return default if v is None else str(v).strip()

 def num(self, key, default=None):
  v = self.get(key)
  return default if v is None else v

 def flag(self, key, default=False):
  v = self.get(key)
  return default if v is None else bool(v)

 def items_of(self, key):
  """並びとして。送っていなければ空の並び。"""
  v = self.get(key)
  return v if isinstance(v, list) else []

