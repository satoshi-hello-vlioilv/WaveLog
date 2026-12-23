//! アプリのアイコン（§9.410・§9.411・Rust へ移したのは §9.801）。
//!
//! **画像を同梱せずコードで描く**: マークの原本は画面の SVG（`templates/index.html` の `#appBoot`）で、`.ico` を別に置くと
//! 同じ絵が2箇所になり、片方だけ直した状態が作れる。ここでは同じ形・同じ色を描いて `.ico`／PNG へ書き出す。
//! 使うのは、ショートカットの絵（[`crate::app_shortcut`]）・画面の見本・**窓の exe の絵**（`desktop/build.rs` がこのファイルを
//! そのまま取り込む。だから**ほかのモジュールを使わない**——`flate2` と `crc32fast` だけ）。

use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;

/// `.ico` に入れる大きさ。Windows が使うのは 16/32/48/256 で、中間は拡大の粗を避けるため。
pub const SIZES: [usize; 7] = [16, 24, 32, 48, 64, 128, 256];

type Color = [u8; 3];
type Pt = (f64, f64);

/// 描き方。曲線は SVG の `c`/`s` をそのまま展開した3次ベジェ。枠線は「太い角丸を塗って、内側を白で抜く」。
enum Op {
    Rrect(f64, f64, f64, f64, f64, Color),
    Line(Pt, Pt, f64, Color),
    Curve([Pt; 4], f64, Color),
    Dot(Pt, f64, Color),
}

const EDGE: Color = [0xbc, 0xd8, 0xdb];
const FACE: Color = [0xea, 0xf3, 0xf4];
const WHITE: Color = [0xff, 0xff, 0xff];
const TEAL: Color = [0x08, 0x7c, 0x89];
const TEAL_D: Color = [0x09, 0x6b, 0x75];
const AMBER: Color = [0xf5, 0xa3, 0x0a];

/// 絵（`templates/index.html` の `<svg viewBox="0 0 64 64">` と同じ・「J4」）。予定表の枠＝スケジュール、折れ線＝測定、
/// 琥珀の丸＝測った点。描く順も SVG と同じ。**形を変えるときはここと、SVG（`templates/index.html`・`desktop/splash/index.html`）、
/// 作り直しの印（`app_shortcut::ICON_VERSION`）を一緒に動かす。**
const MARK: [Op; 10] = [
    Op::Rrect(0.0, 0.0, 64.0, 64.0, 13.0, EDGE),
    Op::Rrect(1.0, 1.0, 62.0, 62.0, 12.0, FACE),
    Op::Rrect(8.25, 10.25, 47.5, 43.5, 7.75, TEAL),
    Op::Rrect(11.75, 13.75, 40.5, 36.5, 4.25, WHITE),
    Op::Rrect(10.0, 21.25, 44.0, 3.5, 0.0, TEAL),
    Op::Line((22.0, 8.0), (22.0, 12.0), 4.0, TEAL_D),
    Op::Line((42.0, 8.0), (42.0, 12.0), 4.0, TEAL_D),
    Op::Curve([(17.0, 41.0), (22.0, 31.0), (25.0, 46.0), (29.0, 37.0)], 4.0, TEAL_D),
    Op::Curve([(29.0, 37.0), (33.0, 28.0), (36.0, 44.0), (40.0, 35.0)], 4.0, TEAL_D),
    Op::Dot((46.0, 33.0), 4.5, AMBER),
];

/// 1辺 `size` 画素の RGBA。
struct Canvas {
    size: usize,
    px: Vec<u8>,
}

impl Canvas {
    /// 1画素へ色を重ねる（`cov` は 0..1 の覆い率）。
    fn blend(&mut self, x: usize, y: usize, color: Color, cov: f64) {
        if cov <= 0.0 {
            return;
        }
        let cov = cov.min(1.0);
        let at = (y * self.size + x) * 4;
        for (dst, c) in self.px[at..at + 3].iter_mut().zip(color) {
            *dst = (f64::from(*dst) * (1.0 - cov) + f64::from(c) * cov).round_ties_even() as u8;
        }
        let a = f64::from(self.px[at + 3]);
        self.px[at + 3] = (a + (255.0 - a) * cov).round_ties_even() as u8;
    }

    /// 箱（画素の座標）に触れる画素を順に。
    fn near(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> impl Iterator<Item = (usize, usize)> {
        let last = self.size as i64 - 1;
        let (ax, ay) = ((x0 as i64).max(0), (y0 as i64).max(0));
        let (bx, by) = ((x1 as i64).min(last), (y1 as i64).min(last));
        (ay..=by).flat_map(move |y| (ax..=bx).map(move |x| (x as usize, y as usize)))
    }

    /// 角丸四角。境目は符号付き距離で滑らかにする（内側を負にする項を落とすと、角丸 0 の四角が半分の濃さでしか塗れない）。
    fn rrect(&mut self, [x, y, w, h, r]: [f64; 5], color: Color) {
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        for (px, py) in self.near(x - 1.0, y - 1.0, x + w + 1.0, y + h + 1.0) {
            let qx = (px as f64 + 0.5 - cx).abs() - (w / 2.0 - r);
            let qy = (py as f64 + 0.5 - cy).abs() - (h / 2.0 - r);
            let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            self.blend(px, py, color, (0.5 - d).clamp(0.0, 1.0));
        }
    }

    /// 丸い筆を1回押す。
    fn stamp(&mut self, (cx, cy): Pt, radius: f64, color: Color) {
        for (x, y) in self.near(cx - radius - 1.0, cy - radius - 1.0, cx + radius + 1.0, cy + radius + 1.0) {
            let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            self.blend(x, y, color, (radius - d + 0.5).clamp(0.0, 1.0));
        }
    }
}

fn bezier(p: &[Pt; 4], t: f64) -> Pt {
    let u = 1.0 - t;
    let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    let sum = |f: fn(&Pt) -> f64| p.iter().zip(k).map(|(q, k)| k * f(q)).sum();
    (sum(|q| q.0), sum(|q| q.1))
}

/// 1辺 `size` 画素の RGBA。[`MARK`] の順に重ねるだけ。
pub fn render(size: usize) -> Vec<u8> {
    let s = size as f64 / 64.0;
    let mut c = Canvas { size, px: vec![0; size * size * 4] };
    for op in &MARK {
        match op {
            Op::Rrect(x, y, w, h, r, color) => c.rrect([x * s, y * s, w * s, h * s, r * s], *color),
            Op::Line(a, b, width, color) => {
                let n = ((((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt() * s) as usize + 2).max(2);
                for i in 0..=n {
                    let t = i as f64 / n as f64;
                    c.stamp(((a.0 + (b.0 - a.0) * t) * s, (a.1 + (b.1 - a.1) * t) * s), width * s / 2.0, *color);
                }
            }
            Op::Curve(p, width, color) => {
                let p = p.map(|q| (q.0 * s, q.1 * s));
                let n = ((24.0 * s) as usize + 8).max(8);
                for i in 0..=n {
                    c.stamp(bezier(&p, i as f64 / n as f64), width * s / 2.0, *color);
                }
            }
            Op::Dot(p, r, color) => c.stamp((p.0 * s, p.1 * s), r * s, *color),
        }
    }
    c.px
}

/// PNG（フィルタなし）。
fn png_of(size: usize, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgba.len() + size);
    for row in rgba.chunks(size * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    let packed = enc.write_all(&raw).and_then(|()| enc.finish()).unwrap_or_default(); // メモリへの書込は失敗しない
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |tag: &[u8], data: &[u8]| {
        let body = [tag, data].concat();
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(&body);
        out.extend(crc32fast::hash(&body).to_be_bytes());
    };
    let side = (size as u32).to_be_bytes();
    chunk(b"IHDR", &[&side[..], &side[..], &[8, 6, 0, 0, 0]].concat());
    chunk(b"IDAT", &packed);
    chunk(b"IEND", b"");
    out
}

/// 32bit の DIB（BMP）。**小さい絵はこちら**——古いシェルは PNG 入りの `.ico` を小さい寸法で読まないことがある。
/// 高さは AND マスクのぶんも数えて2倍で書く（`.ico` の決まり）。マスクは全部 0（透け方はアルファが持つ）。
fn dib_of(size: usize, rgba: &[u8]) -> Vec<u8> {
    let n = size as u32;
    let mut out = Vec::new();
    for v in [40, n, n * 2, 1 | (32 << 16), 0, n * n * 4, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for row in rgba.chunks(size * 4).rev() {
        out.extend(row.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]])); // BGRA・下から上へ
    }
    out.resize(out.len() + size.div_ceil(32) * 4 * size, 0);
    out
}

/// 1辺 `size` 画素の PNG。画面の**見本**がこれを読む（絵を書き写さない・§9.374）。
pub fn png(size: usize) -> Vec<u8> {
    png_of(size, &render(size))
}

/// `.ico` の中身。
pub fn ico() -> Vec<u8> {
    let imgs: Vec<(usize, Vec<u8>)> = SIZES
        .iter()
        .map(|&s| {
            let rgba = render(s);
            (s, if s >= 128 { png_of(s, &rgba) } else { dib_of(s, &rgba) })
        })
        .collect();
    let mut out: Vec<u8> = [0, 1, imgs.len() as u16].iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut offset = 6 + 16 * imgs.len();
    for (size, data) in &imgs {
        let side = u8::try_from(*size).unwrap_or(0); // 256 は 0 と書く決まり
        out.extend([side, side, 0, 0, 1, 0, 32, 0]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += data.len();
    }
    out.extend(imgs.into_iter().flat_map(|(_, d)| d));
    out
}
