//! LLM に渡す機能の一覧と、その実行。会話アプリからも外部の AI からも同じものを使う。

mod format;
mod schema;

use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::Value;

pub use schema::definitions;
use schema::{flag, parse_request, required, text};

use crate::catalog::{Catalog, Example, OfficeKind, Offices, examples};
use crate::draft::{self, Checked};
use crate::error::{Error, Result};
use crate::export_reader;
use crate::form::FormLibrary;
use crate::import_guide::how_to_import;
use crate::install::Install;

pub struct Bridge {
    library: FormLibrary,
    catalog: Catalog,
    offices: Offices,
    examples: Vec<Example>,
    drafts: PathBuf,
}

impl Bridge {
    pub fn new(install: Install, drafts: PathBuf) -> Result<Self> {
        Ok(Self {
            catalog: Catalog::load(&install)?,
            offices: Offices::load(&install, Local::now().date_naive())?,
            examples: examples(&install)?,
            library: FormLibrary::new(install)?,
            drafts,
        })
    }

    pub fn call(&self, name: &str, args: &Value) -> Result<String> {
        match name {
            "list_categories" => Ok(format::categories(&self.catalog)),
            "search_procedures" => Ok(format::procedures(
                &self.catalog.search(text(args, "query")),
            )),
            "get_form" => self.get_form(required(args, "procedure_id")?, text(args, "section")),
            "writing_examples" => Ok(self.writing_examples(text(args, "query"))),
            "find_office" => self.find_office(args),
            "check_draft" => Ok(format::report(&self.check(args)?)),
            "create_draft" => self.create(args),
            "read_export" => read_export(args),
            "how_to_import" => Ok(how_to_import()),
            _ => Err(Error::msg(format!("{name} という機能はありません"))),
        }
    }

    fn get_form(&self, id: &str, section: &str) -> Result<String> {
        format::form(self.catalog.get(id)?, &self.library.load(id)?, section)
    }

    fn writing_examples(&self, query: &str) -> String {
        let hits: Vec<&Example> = self
            .examples
            .iter()
            .filter(|e| {
                query
                    .split_whitespace()
                    .all(|w| e.title.contains(w) || e.group.contains(w))
            })
            .collect();
        format::examples(&hits, &self.examples)
    }

    fn find_office(&self, args: &Value) -> Result<String> {
        let query = text(args, "query");
        let label = text(args, "kind");
        let hit = |prefecture: &str, name: &str, code: &str| {
            query
                .split_whitespace()
                .all(|w| prefecture.contains(w) || name.contains(w) || code == w)
        };
        let rows: Vec<String> = if label == "証明サービスセンター" {
            self.offices
                .centers
                .iter()
                .filter(|c| hit(&c.prefecture, &c.name, &c.code))
                .map(format::center)
                .collect()
        } else {
            let kind = OfficeKind::from_label(label).ok_or_else(|| {
                Error::msg(format!(
                    "kind は {} / 証明サービスセンター のどれかです",
                    OfficeKind::ALL.map(|k| k.3).join(" / ")
                ))
            })?;
            self.offices
                .list(kind)
                .iter()
                .filter(|o| hit(&o.prefecture, &o.name, &o.code))
                .map(format::office)
                .collect()
        };
        Ok(format::offices(rows))
    }

    fn check(&self, args: &Value) -> Result<Checked> {
        let request = parse_request(args)?;
        draft::check(&self.library, &self.catalog, &self.offices, &request)
    }

    fn create(&self, args: &Value) -> Result<String> {
        let checked = self.check(args)?;
        let body = format::report(&checked);
        if !checked.errors.is_empty() {
            return Err(Error::msg(format!("下書きはまだ作っていません。\n{body}")));
        }
        if !checked.is_complete() && !flag(args, "allow_incomplete") {
            return Err(Error::msg(format!(
                "必須の欄が空なので、下書きはまだ作っていません。本人に確認して埋めるか、本人が後で編集画面で埋めると了承した場合だけ allow_incomplete を true にしてください。\n{body}"
            )));
        }
        let path = checked.save(&self.drafts, Local::now())?;
        Ok(format::created(&path, &body))
    }
}

fn read_export(args: &Value) -> Result<String> {
    let cases = export_reader::read(Path::new(required(args, "path")?))?;
    let number = args.get("number").and_then(Value::as_u64);
    Ok(format::cases(&cases, number))
}
