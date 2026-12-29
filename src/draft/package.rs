//! 点検済みの下書きから、申請用総合ソフトの取り込みファイルを作って保存する。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use super::Checked;
use crate::archive;
use crate::error::{Error, IoContext, Result};
use crate::xml::{Document, Element};

/// 事前通知に基づく申出書だけは、一覧での申請書区分が異なる。
const PRIOR_NOTICE_ID: &str = "HM0506000100001";

impl Checked {
    /// 申請用総合ソフトの「データの取り込み」が読むファイルを作る。
    pub fn package(&self, now: DateTime<Local>) -> Result<Vec<u8>> {
        if !self.errors.is_empty() {
            return Err(Error::msg(format!(
                "直す必要がある点が残っています:\n{}",
                self.errors.join("\n")
            )));
        }
        let id = &self.form_id;
        let folder = "署名・送信";
        let case = archive::write(&[
            ("info.xml".to_owned(), self.info(now).to_xml().into_bytes()),
            (
                format!("{folder}/{id}.xml"),
                self.document.to_xml().into_bytes(),
            ),
            (
                format!("{folder}/index.rdf"),
                self.index.to_xml().into_bytes(),
            ),
            (format!("{folder}/{id}.xsl"), self.display_xsl.clone()),
        ])?;
        let case_name = format!("001{id}.zip");
        let export = tree(
            "export",
            vec![
                leaf("バージョン", "1.0.0.0"),
                leaf("データ種類", "申請データ"),
                tree(
                    "申請データ",
                    vec![
                        leaf("ファイル名", &case_name),
                        leaf("申請番号", ""),
                        leaf("手続ID", id),
                    ],
                ),
            ],
        );
        let export = Document {
            prolog: Vec::new(),
            root: export,
        };
        archive::write(&[
            ("export.xml".to_owned(), export.to_xml().into_bytes()),
            (case_name, case),
        ])
    }

    /// 案件 1 件分の一覧情報。処理状況は必ず「作成中」、申請番号は必ず空にする。
    /// これにより既存の案件を上書きせず、本人が編集画面で確認するまで先へ進めない。
    fn info(&self, now: DateTime<Local>) -> Document {
        let updated = now.format("%Y/%m/%d %H:%M:%S").to_string();
        let category = if self.form_id == PRIOR_NOTICE_ID {
            "4"
        } else {
            "1"
        };
        let fields = [
            ("UketsukeJohoList", ""),
            ("OshiraseList", ""),
            ("ShutokuKobunshoList", ""),
            ("NofuJohoList", ""),
            ("TempuFileList", ""),
            ("TetsuzukiID", self.form_id.as_str()),
            ("ShinseiBango", ""),
            ("ShokaiShinseiBango", ""),
            ("ShoriJokyoKubun", "1"),
            ("NofuJokyoKubun", ""),
            ("Kemmei", self.title.as_str()),
            ("SaishuKoshinNichiji", updated.as_str()),
            ("TotatsuNichiji", ""),
            ("TempuFileUmuFlag", "0"),
            ("ShomeiUmuFlag", "0"),
            ("RenkenDoJuniBango", "0"),
            ("RenkenIshiKakuteiFlag", "1"),
            ("TotatsuTsuchiUmuFlag", "0"),
            ("UketsukeNoOshiraseUmuFlag", "0"),
            ("OshiraseUmuFlag", "0"),
            ("HoseiNoOshiraseUmuFlag", "0"),
            ("KobunshoUmuFlag", "0"),
            ("NofuJohoUmuFlag", "0"),
            ("ShinseisakiTokishoCode", self.office_code.as_str()),
            ("ShinseisakiTokishoMeisho", self.office_name.as_str()),
            ("UketsukeTokisho", ""),
            ("UketsukeNengappi", ""),
            ("UketsukeKekka", ""),
            ("SoshinshaID", ""),
            ("SoshinshaMei", ""),
            ("SoshinNichiji", ""),
            ("ShinseishoKubun", category),
        ];
        let case = fields
            .iter()
            .map(|(name, value)| leaf(name, value))
            .collect();
        Document {
            prolog: Vec::new(),
            root: tree("info", vec![tree("ShinseiAnken", case)]),
        }
    }

    pub fn save(&self, dir: &Path, now: DateTime<Local>) -> Result<PathBuf> {
        let bytes = self.package(now)?;
        std::fs::create_dir_all(dir).context("下書きの保存先を作れません")?;
        let stem = format!("{}_{}", now.format("%Y%m%d_%H%M%S"), self.form_id);
        for serial in 1.. {
            let name = if serial == 1 {
                format!("{stem}.zip")
            } else {
                format!("{stem}_{serial}.zip")
            };
            let path = dir.join(name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    use std::io::Write;
                    file.write_all(&bytes).context("下書きを保存できません")?;
                    return Ok(path);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e).context("下書きを保存できません"),
            }
        }
        unreachable!("番号は必ず見つかる")
    }
}

fn leaf(name: &str, value: &str) -> Element {
    let mut element = Element::new(name);
    element.set_text(value);
    element
}

fn tree(name: &str, children: Vec<Element>) -> Element {
    let mut element = Element::new(name);
    element.children = children
        .into_iter()
        .map(crate::xml::Node::Element)
        .collect();
    element
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::Archive;
    use chrono::TimeZone;

    fn checked(id: &str) -> Checked {
        Checked {
            form_id: id.to_owned(),
            procedure_name: "手続".to_owned(),
            title: "見本".to_owned(),
            office_name: "東京法務局".to_owned(),
            office_code: "0100".to_owned(),
            document: Document::parse("<申請書><氏名>法務</氏名></申請書>").unwrap(),
            index: Document::parse("<索引/>").unwrap(),
            display_xsl: b"xsl".to_vec(),
            errors: Vec::new(),
            missing: Vec::new(),
            conditional: Vec::new(),
            untouched: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 29, 1, 2, 3).unwrap()
    }

    fn names(archive: &Archive) -> Vec<&str> {
        archive.entries.iter().map(|(n, _)| n.as_str()).collect()
    }

    #[test]
    fn 番号のない作成中の案件として取り込みファイルを作る() {
        for (id, category) in [("HM0500000100001", "1"), (PRIOR_NOTICE_ID, "4")] {
            let bytes = checked(id).package(now()).unwrap();
            let outer = Archive::read(&bytes, "outer").unwrap();
            let case_name = format!("001{id}.zip");
            assert_eq!(names(&outer), ["export.xml", case_name.as_str()]);
            let export = Document::parse(&outer.text("export.xml").unwrap()).unwrap();
            for (name, expected) in [
                ("バージョン", "1.0.0.0"),
                ("データ種類", "申請データ"),
                ("ファイル名", case_name.as_str()),
                ("申請番号", ""),
                ("手続ID", id),
            ] {
                assert_eq!(export.root.find(name).unwrap().text(), expected, "{name}");
            }

            let case = Archive::read(outer.get(&case_name).unwrap(), "case").unwrap();
            assert_eq!(
                names(&case),
                [
                    "info.xml".to_owned(),
                    format!("署名・送信/{id}.xml"),
                    "署名・送信/index.rdf".to_owned(),
                    format!("署名・送信/{id}.xsl"),
                ]
            );
            assert_eq!(case.get(&format!("署名・送信/{id}.xsl")).unwrap(), b"xsl");
            let info = Document::parse(&case.text("info.xml").unwrap()).unwrap();
            for (name, expected) in [
                ("TetsuzukiID", id),
                ("ShinseiBango", ""),
                ("ShoriJokyoKubun", "1"),
                ("Kemmei", "見本"),
                ("SaishuKoshinNichiji", "2026/12/29 01:02:03"),
                ("ShinseisakiTokishoCode", "0100"),
                ("ShinseisakiTokishoMeisho", "東京法務局"),
                ("ShinseishoKubun", category),
            ] {
                assert_eq!(info.root.find(name).unwrap().text(), expected, "{name}");
            }
        }
    }

    #[test]
    fn 直す点が残っていれば取り込みファイルを作らない() {
        let mut checked = checked("HM0500000100001");
        checked.errors = vec!["甲".to_owned(), "乙".to_owned()];
        assert_eq!(
            checked.package(now()).unwrap_err().to_string(),
            "直す必要がある点が残っています:\n甲\n乙"
        );
    }

    #[test]
    fn 同じ時刻に保存しても前の下書きを上書きしない() {
        let dir = std::env::temp_dir().join(format!("touki-save-{}", std::process::id()));
        let mut checked = checked("HM0500000100001");
        let first = checked.save(&dir, now()).unwrap();
        let before = std::fs::read(&first).unwrap();
        checked.title = "別の見本".to_owned();
        let second = checked.save(&dir, now()).unwrap();
        let after = std::fs::read(&first).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(first, dir.join("20261229_010203_HM0500000100001.zip"));
        assert_eq!(second, dir.join("20261229_010203_HM0500000100001_2.zip"));
        assert!(before == after);
    }
}
