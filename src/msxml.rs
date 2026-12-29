//! 様式の編集用スタイルシートを、Windows 標準の MSXML 6.0 で実行する。
//! 元のソフトと同じ入力画面を得て、入力欄の一覧と表示結果の確認に使う。

use std::path::Path;

use windows::Win32::Data::Xml::MsXml::{
    DOMDocument60, FreeThreadedDOMDocument60, IXMLDOMDocument2, IXSLTemplate, XSLTemplate60,
};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IDispatch,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface};

use crate::error::{Error, Result};
use crate::rules::url_decode;

/// 元のソフトの `STR_SEIGYO_TSUJO_GAMEN`（通常の編集画面）。`Utility.XmlToHtml` 0x468bd0 が渡す。
const DISPLAY_PARAM: &str = "画面制御";
const DISPLAY_NORMAL: &str = "0";

pub struct Stylesheet {
    template: IXSLTemplate,
}

fn wrap(context: &str) -> impl Fn(windows::core::Error) -> Error + '_ {
    move |source| Error::Msxml {
        context: context.to_owned(),
        source,
    }
}

/// 呼び出したスレッドで COM を使えるようにする。初期化済みでも問題ない。
fn ensure_com() {
    // SAFETY: 引数は定数のみ。同じスレッドで重ねて呼んでも、既に別モードで初期化済みでも、
    // MSXML の同一スレッド内での利用には影響しないため戻り値は見ない。
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

impl Stylesheet {
    pub fn load(path: &Path) -> Result<Self> {
        ensure_com();
        let name = path.display().to_string();
        let err = wrap(&name);
        // SAFETY: すべて COM の標準的な呼び出しで、受け渡す値はこの関数内で生存している。
        unsafe {
            let doc: IXMLDOMDocument2 =
                CoCreateInstance(&FreeThreadedDOMDocument60, None, CLSCTX_INPROC_SERVER)
                    .map_err(&err)?;
            doc.Setasync(VARIANT_FALSE).map_err(&err)?;
            // 共通スタイルシートの xsl:import に必要。スクリプトは既定どおり無効のまま。
            doc.SetresolveExternals(VARIANT_TRUE).map_err(&err)?;
            let loaded = doc
                .load(&VARIANT::from(BSTR::from(name.as_str())))
                .map_err(&err)?;
            if loaded != VARIANT_TRUE {
                return Err(parse_error(&doc, "様式の画面定義"));
            }
            let template: IXSLTemplate =
                CoCreateInstance(&XSLTemplate60, None, CLSCTX_INPROC_SERVER).map_err(&err)?;
            template.putref_stylesheet(&doc).map_err(&err)?;
            Ok(Self { template })
        }
    }

    /// 申請書 XML から、元のソフトの編集画面と同じ HTML を作る。
    pub fn render(&self, xml: &str) -> Result<String> {
        let err = wrap("様式の描画");
        // SAFETY: 同上。`Stylesheet` は Send ではないので、作成したスレッドでだけ使われる。
        unsafe {
            let doc: IXMLDOMDocument2 =
                CoCreateInstance(&DOMDocument60, None, CLSCTX_INPROC_SERVER).map_err(&err)?;
            doc.Setasync(VARIANT_FALSE).map_err(&err)?;
            // 文字列として渡すので、宣言の encoding と食い違わないよう宣言を外す。
            let body = xml
                .trim_start_matches('\u{feff}')
                .split_once("?>")
                .filter(|(head, _)| head.starts_with("<?xml "))
                .map_or(xml, |(_, rest)| rest)
                .trim_start();
            if doc.loadXML(&BSTR::from(body)).map_err(&err)? != VARIANT_TRUE {
                return Err(parse_error(&doc, "申請書"));
            }
            let processor = self.template.createProcessor().map_err(&err)?;
            let input: IDispatch = doc.cast().map_err(&err)?;
            processor.Setinput(&VARIANT::from(input)).map_err(&err)?;
            processor
                .addParameter(
                    &BSTR::from(DISPLAY_PARAM),
                    &VARIANT::from(BSTR::from(DISPLAY_NORMAL)),
                    &BSTR::new(),
                )
                .map_err(&err)?;
            processor.transform().map_err(&err)?;
            let output = processor.output().map_err(&err)?;
            let html = BSTR::try_from(&output).map_err(&err)?;
            Ok(url_decode(&String::from_utf16_lossy(&html)))
        }
    }
}

fn parse_error(doc: &IXMLDOMDocument2, what: &str) -> Error {
    // SAFETY: 読み込みに失敗した文書からエラー内容を取り出すだけ。
    let reason = unsafe { doc.parseError().and_then(|e| e.reason()) };
    Error::msg(format!(
        "{what}を読めません: {}",
        reason
            .map(|r| String::from_utf16_lossy(&r))
            .unwrap_or_default()
            .trim()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 申請用総合ソフトが無い環境でも、MSXML から受け取る文字列の変換を確かめる。
    #[test]
    fn 描画結果と失敗の理由を文字列で受け取れる() {
        let path = std::env::temp_dir().join(format!("touki-msxml-{}.xsl", std::process::id()));
        std::fs::write(
            &path,
            r#"<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
<xsl:output method="text"/>
<xsl:template match="/"><xsl:value-of select="/*"/></xsl:template>
</xsl:stylesheet>"#,
        )
        .unwrap();
        let sheet = Stylesheet::load(&path);
        std::fs::remove_file(&path).unwrap();
        let sheet = sheet.unwrap();

        assert_eq!(sheet.render("<a>申請𠮷%20欄</a>").unwrap(), "申請𠮷 欄");

        let message = sheet.render("<a>").unwrap_err().to_string();
        let reason = message.strip_prefix("申請書を読めません: ").unwrap();
        assert!(!reason.is_empty());
    }
}
