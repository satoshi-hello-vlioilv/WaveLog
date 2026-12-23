"""sidecar.py: 前の版の窓（exe）のための目印（§9.812）。いまの版は使わない。

VER2.701.0 までの窓は、このファイルの在るフォルダを `program` と見て、これを子として起こしていた。
版をそろえた直後の古い窓がまだこれを起こしたら、止まった理由と次の一手を窓の起動画面へ1行で返して終わる
（枠の形は前の窓の約束: 1行の JSON・`fatal`）。開き直すと、入口が新しい窓へ渡す。
"""
import json
import sys

sys.stdout.buffer.write((json.dumps({'id': 0, 'event': 'fatal', 'len': 0,
                                     'error': '新しい版にそろえました。この窓を閉じて、もう一度開き直してください。'}) + '\n').encode('ascii'))
sys.stdout.buffer.flush()
