//! 元のソフトなら画面操作に連動して埋まる欄（登記所・管轄・入力方法）を、同じ規則で埋める。

use super::{Editor, Request, descend};
use crate::catalog::{OfficeKind, Offices};
use crate::error::Result;
use crate::form::{Field, Form, Kind, parse_path};
use crate::xml::Element;

const LAND_CERTIFICATE_ID: &str = "HM0500000100001";

/// 登記所の選択に連動して元のソフトが埋める欄（id で見分ける）。
const OFFICE_IDS: [&str; 9] = [
    "atesakiToukizyoName",
    "atesakiToukizyoCode",
    "seigyoTeisyutuSakiName",
    "seigyoTeisyutuSakiCode",
    "depositPlaceName",
    "depositPlaceCode",
    "uketoriBashoKubun",
    "serviceCenterName",
    "serviceCenterCode",
];

pub fn is_office_field(field: &Field) -> bool {
    field.ids.iter().any(|id| OFFICE_IDS.contains(&id.as_str()))
}

fn paths_with_id(form: &Form, id: &str) -> Vec<String> {
    form.fields
        .iter()
        .filter(|f| f.ids.iter().any(|i| i == id))
        .map(|f| f.path.clone())
        .collect()
}

pub fn office_kind(form: &Form) -> Option<OfficeKind> {
    let code = form.template.root.find("提出先情報識別")?.text();
    let has_office = !paths_with_id(form, "atesakiToukizyoCode").is_empty()
        || !paths_with_id(form, "depositPlaceCode").is_empty();
    has_office.then(|| OfficeKind::from_code(&code)).flatten()
}

impl Editor<'_> {
    fn put_all(&mut self, id: &str, value: &str) -> Result<()> {
        for path in paths_with_id(self.form, id) {
            self.put(&path, &parse_path(&path)?, value)?;
        }
        Ok(())
    }

    /// 元のソフトの `Set_OfficeData` と `Set_ServiceCenterData` と同じ欄へ書く。
    pub(super) fn set_office(
        &mut self,
        offices: &Offices,
        request: &Request,
    ) -> Result<(String, String)> {
        let Some(mut kind) = office_kind(self.form) else {
            if !request.office_code.is_empty() || !request.service_center_code.is_empty() {
                self.errors.push(
                    "この様式には登記所を選ぶ欄がありません。office_code は指定しないでください"
                        .to_owned(),
                );
            }
            return Ok(Default::default());
        };
        if self.form.id == LAND_CERTIFICATE_ID {
            kind = self.certificate_kind(request);
        }
        let mut code = request.office_code.clone();
        if !request.service_center_code.is_empty() {
            let center = match offices.center(kind, &request.service_center_code) {
                Ok(center) => center,
                Err(error) => {
                    self.errors.push(error.to_string());
                    return Ok(Default::default());
                }
            };
            if paths_with_id(self.form, "serviceCenterCode").is_empty() {
                self.errors
                    .push("この様式では証明サービスセンターを選べません".to_owned());
                return Ok(Default::default());
            }
            if !code.is_empty() && code != center.office_code {
                self.errors.push(format!(
                    "{} の証明書は登記所コード {} が受け持ちます。office_code は空にしてください",
                    center.name, center.office_code
                ));
            }
            code = center.office_code.clone();
            self.put_all("uketoriBashoKubun", "サービスセンター")?;
            self.put_all("serviceCenterName", &center.name)?;
            self.put_all("serviceCenterCode", &center.code)?;
        }
        if code.is_empty() {
            return Ok(Default::default());
        }
        let office = match offices.get(kind, &code) {
            Ok(office) => office,
            Err(error) => {
                self.errors.push(error.to_string());
                return Ok(Default::default());
            }
        };
        for (id, value) in [
            ("atesakiToukizyoName", &office.name),
            ("seigyoTeisyutuSakiName", &office.name),
            ("depositPlaceName", &office.name),
            ("atesakiToukizyoCode", &office.code),
            ("seigyoTeisyutuSakiCode", &office.code),
            ("depositPlaceCode", &office.code),
        ] {
            self.put_all(id, value)?;
        }
        if let Some(slot) = self.document.root.find_mut("提出先情報識別") {
            slot.set_text(kind.code());
        }
        Ok((office.code.clone(), office.name.clone()))
    }

    /// 図面が 1 件でもあれば図面、次に地図、どちらも無ければ登記事項の一覧から選ぶ。
    fn certificate_kind(&self, request: &Request) -> OfficeKind {
        let mut kind = OfficeKind::RealEstate;
        for item in self.items() {
            match certificate_code(item, &request.office_code) {
                "03" => return OfficeKind::Drawing,
                "02" => kind = OfficeKind::Map,
                _ => {}
            }
        }
        kind
    }

    fn items(&self) -> impl Iterator<Item = &Element> {
        self.document
            .root
            .elements()
            .flat_map(Element::elements)
            .filter(|e| matches!(e.name.as_str(), "申請物件" | "申請対象"))
    }

    /// 元のソフトなら画面操作に連動して埋まる欄を、同じ規則で埋める。
    pub(super) fn follow_original(&mut self, offices: &Offices) -> Result<()> {
        let kind = office_kind(self.form);
        let destination = self
            .document
            .root
            .find("宛先登記所")
            .and_then(|e| {
                Some((
                    e.child("登記所コード")?.text(),
                    e.child("宛先登記所名")?.text(),
                ))
            })
            .unwrap_or_default();
        let is_certificate = self.form.id == LAND_CERTIFICATE_ID;
        let mut errors = Vec::new();
        for item in self
            .document
            .root
            .elements_mut()
            .flat_map(Element::elements_mut)
            .filter(|e| matches!(e.name.as_str(), "申請物件" | "申請対象"))
        {
            let identifier = certificate_code(item, &destination.0);
            let Some(office) = item.find_mut("管轄登記所") else {
                continue;
            };
            let code = office.child("管轄登記所コード").map(Element::text);
            let Some(code) = code else { continue };
            let (code, name) = if code.is_empty() {
                destination.clone()
            } else {
                match offices.get(kind.unwrap_or(OfficeKind::RealEstate), &code) {
                    Ok(found) => (found.code.clone(), found.name.clone()),
                    Err(error) => {
                        errors.push(error.to_string());
                        continue;
                    }
                }
            };
            for (slot, value) in [("管轄登記所コード", &code), ("管轄登記所名", &name)]
            {
                if let Some(slot) = office.find_mut(slot) {
                    slot.set_text(value);
                }
            }
            if is_certificate && let Some(slot) = office.find_mut("管轄情報識別") {
                slot.set_text(identifier);
            }
        }
        self.errors.extend(errors);
        self.record_filled_offices()?;
        self.set_direct_input()
    }

    /// 空と書かれた管轄を補ったら、書いた値の記録も補った値にする。
    /// 空のままだと、編集画面との突き合わせで食い違いと見なされるため。
    fn record_filled_offices(&mut self) -> Result<()> {
        for (path, value) in &mut self.written {
            let filled = ["/管轄登記所/管轄登記所コード", "/管轄登記所/管轄登記所名"]
                .iter()
                .any(|slot| path.ends_with(slot));
            if filled
                && value.is_empty()
                && let Some(slot) = descend(
                    &mut self.document.root,
                    &parse_path(path)?,
                    &self.form.places,
                )
            {
                *value = slot.text();
            }
        }
        Ok(())
    }

    /// 物件や会社の情報を自分で書くときの入力方法「直接入力」に切り替える。
    /// 「オンライン」のままだと、元のソフトの検索結果しか入れられない欄になる。
    fn set_direct_input(&mut self) -> Result<()> {
        for (switch, section) in [("操作制御", ""), ("他管轄操作制御", "/他管轄物件情報")]
        {
            let path = format!("/{}/制御情報/{switch}", self.document.root.name);
            let touched = self.written.keys().any(|p| p.contains(section));
            let selectable = self.form.field(&path).is_some_and(
                |f| matches!(&f.kind, Kind::Choice(c) if c.iter().any(|x| x == "直接入力")),
            );
            if touched && selectable {
                self.put(&path, &parse_path(&path)?, "直接入力")?;
            }
        }
        Ok(())
    }
}

impl OfficeKind {
    fn code(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

fn certificate_code(item: &Element, destination: &str) -> &'static str {
    let kind = item
        .child("請求種類")
        .map(Element::text)
        .unwrap_or_default();
    let office = item
        .find("管轄登記所コード")
        .map(Element::text)
        .unwrap_or_default();
    match kind.as_str() {
        "図面" => "03",
        "地図" if office.is_empty() || office == destination => "02",
        "地図" => "03",
        _ => "01",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::Document;

    #[test]
    fn 請求の種類と管轄から提出先の一覧を選ぶ() {
        for (kind, office, expected) in [
            ("図面", "", "03"),
            ("図面", "0100", "03"),
            ("地図", "", "02"),
            ("地図", "0100", "02"),
            ("地図", "0101", "03"),
            ("登記事項", "0101", "01"),
            ("", "", "01"),
        ] {
            let item = Document::parse(&format!(
                "<申請物件><請求種類>{kind}</請求種類><管轄登記所><管轄登記所コード>{office}</管轄登記所コード></管轄登記所></申請物件>"
            ))
            .unwrap();
            assert_eq!(
                certificate_code(&item.root, "0100"),
                expected,
                "{kind} {office}"
            );
        }
    }

    #[test]
    fn 種類から様式の提出先の番号に戻せる() {
        for (kind, code, ..) in OfficeKind::ALL {
            assert_eq!(kind.code(), code);
        }
    }
}
