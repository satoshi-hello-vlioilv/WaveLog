"""textnorm.py: 名前の表記ゆれを吸収する（どの層からも読める最下層）。

**設備の同一判定はアプリ全体で1つ**（§9.239 ⑥）。Rust の側は`textnorm.rs`で、試験表`textnorm`が同じ答えかを見る。
"""
import unicodedata


def normalize_equipment_name(value):
 return unicodedata.normalize('NFKC',str(value or '')).strip().upper()


def search_fold(value):
 """探すときの字の畳み方（全角・半角、大文字・小文字を同じに見る）。**探す側と探される側の両方**に当てる。"""
 return unicodedata.normalize('NFKC',str(value or '')).casefold()
