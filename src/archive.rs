//! ZIP の読み書き。元のソフトはファイル名を Shift_JIS として扱うため、書き込みは自前で行う。

use std::io::{Cursor, Read};

use encoding_rs::SHIFT_JIS;

use crate::error::{Error, Result};

const MAX_ENTRY_BYTES: u64 = 50 * 1024 * 1024;

pub struct Archive {
    pub entries: Vec<(String, Vec<u8>)>,
}

impl Archive {
    pub fn read(bytes: &[u8], context: &str) -> Result<Self> {
        let wrap = |source| Error::Zip {
            context: context.to_owned(),
            source,
        };
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(wrap)?;
        let mut entries = Vec::new();
        for index in 0..zip.len() {
            let mut file = zip.by_index(index).map_err(wrap)?;
            if file.is_dir() {
                continue;
            }
            let name = decode_name(file.name_raw());
            if file.size() > MAX_ENTRY_BYTES {
                return Err(Error::msg(format!("{name} が大きすぎるため読めません")));
            }
            let mut data = Vec::new();
            file.by_ref()
                .take(MAX_ENTRY_BYTES)
                .read_to_end(&mut data)
                .map_err(|source| Error::Io {
                    context: format!("{context} の {name} を読めません"),
                    source,
                })?;
            entries.push((name, data));
        }
        Ok(Self { entries })
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| d.as_slice())
    }

    pub fn text(&self, name: &str) -> Result<String> {
        let data = self
            .get(name)
            .ok_or_else(|| Error::msg(format!("ファイルの中に {name} がありません")))?;
        Ok(decode_text(data))
    }
}

fn decode_name(raw: &[u8]) -> String {
    decode_text(raw).replace('\\', "/")
}

/// UTF-8 として正しければ UTF-8、そうでなければ Shift_JIS として読む。
pub fn decode_text(raw: &[u8]) -> String {
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    match std::str::from_utf8(raw) {
        Ok(text) => text.to_owned(),
        Err(_) => SHIFT_JIS.decode_without_bom_handling(raw).0.into_owned(),
    }
}

/// 無圧縮の ZIP を作る。
pub fn write(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let too_big = || Error::msg("取り込みファイルが大きすぎます");
    let mut out = Vec::new();
    let mut central = Vec::new();
    // DOS 形式の 2026-01-01 00:00。日時は中の info.xml が正本なので固定値でよい。
    let stamp: [u8; 4] = [0, 0, 0x21, 0x5c];
    for (name, data) in entries {
        let (encoded, _, unmappable) = SHIFT_JIS.encode(name);
        if unmappable {
            return Err(Error::msg(format!(
                "ファイル名 {name} に使えない文字があります"
            )));
        }
        let offset = u32::try_from(out.len()).map_err(|_| too_big())?;
        let size = u32::try_from(data.len()).map_err(|_| too_big())?;
        let name_len = u16::try_from(encoded.len()).map_err(|_| too_big())?;
        let mut common = Vec::new();
        common.extend_from_slice(&20u16.to_le_bytes());
        common.extend_from_slice(&[0; 4]);
        common.extend_from_slice(&stamp);
        common.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&size.to_le_bytes());
        common.extend_from_slice(&name_len.to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&common);
        out.extend_from_slice(&encoded);
        out.extend_from_slice(data);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&common);
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&encoded);
    }
    let count = u16::try_from(entries.len()).map_err(|_| too_big())?;
    let start = u32::try_from(out.len()).map_err(|_| too_big())?;
    let size = u32::try_from(central.len()).map_err(|_| too_big())?;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 日本語名の_zip_を往復できる() {
        let entries = vec![
            ("info.xml".to_owned(), b"<info/>".to_vec()),
            (
                "署名・送信/index.rdf".to_owned(),
                "内容".as_bytes().to_vec(),
            ),
        ];
        let read = Archive::read(&write(&entries).unwrap(), "test").unwrap();
        assert_eq!(read.entries, entries);
    }

    #[test]
    fn shift_jis_にない名前は拒否する() {
        assert!(write(&[("𠮷😀.xml".to_owned(), vec![])]).is_err());
    }
}
