//! ZIP を読む（追加のライブラリを使わない・`flate2` の inflate と `crc32fast` の検査値だけ借りる）。
//! Excel の取り込み（[`crate::xlsx_read`]）とアプリの版（[`crate::app_update`]）が同じ読み手を使う。

use flate2::read::DeflateDecoder;
use std::io::Read;

fn le16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn le32(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// 中の1つ（中央ディレクトリの1行）。
pub struct Entry {
    pub name: String,
    /// 開いた後の大きさ。
    pub full: usize,
    method: usize,
    size: usize,
    crc: usize,
    offset: usize,
}

/// 中央ディレクトリを読む。zip として読めなければ `None`。
pub fn entries(b: &[u8]) -> Option<Vec<Entry>> {
    // 末尾から終端レコード（PK\x05\x06）を探す（コメントがあっても 65535＋22 バイト以内）
    let from = b.len().saturating_sub(65_557);
    let eocd = (from..b.len().checked_sub(22)? + 1).rev().find(|&i| b[i..].starts_with(&[0x50, 0x4b, 0x05, 0x06]))?;
    let count = le16(b, eocd + 10)?;
    let mut at = le32(b, eocd + 16)?;
    let mut out = Vec::new();
    for _ in 0..count {
        if !b.get(at..)?.starts_with(&[0x50, 0x4b, 0x01, 0x02]) {
            return None;
        }
        let (method, crc, size, full) = (le16(b, at + 10)?, le32(b, at + 16)?, le32(b, at + 20)?, le32(b, at + 24)?);
        let (n, x, c) = (le16(b, at + 28)?, le16(b, at + 30)?, le16(b, at + 32)?);
        let offset = le32(b, at + 42)?;
        let name = String::from_utf8_lossy(b.get(at + 46..at + 46 + n)?).to_string();
        out.push(Entry { name, full, method, size, crc, offset });
        at += 46 + n + x + c;
    }
    Some(out)
}

/// 中身。形が崩れている・大きさか検査値が名乗りと違う（落とす途中で欠けた）なら `None`。
pub fn read_entry(b: &[u8], e: &Entry) -> Option<Vec<u8>> {
    let at = e.offset;
    if !b.get(at..)?.starts_with(&[0x50, 0x4b, 0x03, 0x04]) {
        return None;
    }
    let start = at + 30 + le16(b, at + 26)? + le16(b, at + 28)?;
    let raw = b.get(start..start + e.size)?;
    let out = match e.method {
        0 => raw.to_vec(),
        8 => {
            let mut out = Vec::new();
            // 名乗りより1バイト多くまで（名乗りを超えて膨らむ物は、下の大きさの確かめで断る）
            DeflateDecoder::new(raw).take(e.full as u64 + 1).read_to_end(&mut out).ok()?;
            out
        }
        _ => return None,
    };
    (out.len() == e.full && crc32fast::hash(&out) as usize == e.crc).then_some(out)
}
