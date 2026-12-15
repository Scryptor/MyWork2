//! Фиксированная форма проверки устройства. Типографика встроена в программу,
//! а данные и уже обрезанные снимки приходят в виртуальном data.json.
use std::time::Instant;

use mw_domain::pages::PageSelection;
use serde::Serialize;

use crate::{DocsError, JobLimits, JobOutput, JobResult, Rendered, fonts, job, render};

#[derive(Serialize)]
pub struct ChecklistSheet {
    pub number: i64,
    pub outgoing: bool,
    pub template: String,
    pub firm: String,
    pub contact: String,
    pub client: String,
    pub phone: String,
    pub device: String,
    pub serial: String,
    pub saved: String,
    pub employee: String,
    pub note: String,
    pub rows: Vec<ChecklistRow>,
    /// Пропущенные при выборе страниц фрагменты занимают свои места без данных фото.
    pub photos: Vec<Option<ChecklistImage>>,
}

#[derive(Serialize)]
pub struct ChecklistImage {
    pub description: String,
    pub svg: String,
}

#[derive(Serialize)]
pub struct ChecklistRow {
    pub group: String,
    pub label: String,
    pub status: Outcome,
    pub note: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Defect,
    Absent,
    Skipped,
    Pending,
}

impl ChecklistSheet {
    pub(crate) fn render(&self) -> Result<Rendered, DocsError> {
        let data = serde_json::to_vec(self).map_err(|_| {
            DocsError::Compile(vec!["Не удалось подготовить данные чек-листа".into()])
        })?;
        render::compile(
            include_str!("checklist.typ").to_owned(),
            None,
            vec![("data.json".into(), data)],
            fonts::shared(),
        )
    }

    /// Один лист результатов плюс один лист на каждую пару снимков.
    pub fn export(
        &self,
        output: JobOutput,
        pages: Option<&PageSelection>,
        limits: JobLimits,
    ) -> Result<JobResult, DocsError> {
        let start = Instant::now();
        let count = 1 + self.photos.len().div_ceil(2);
        if count > limits.max_pages.min(limits.max_total_pages) {
            return Err(DocsError::TooManyPages(count));
        }
        let doc = self.render()?;
        if doc.page_count() != count {
            return Err(DocsError::Compile(vec![
                "Неверное число листов чек-листа".into(),
            ]));
        }
        job::export_rendered(
            doc,
            pages,
            output,
            &limits,
            || {
                if start.elapsed() > limits.budget {
                    Err(DocsError::TooSlow)
                } else {
                    Ok(())
                }
            },
            false,
            None,
        )
    }
}
