//! Сводный лист и приложение с фрагментами фотографий сохранённого чек-листа.

use mw_docs::checklist::{ChecklistImage, ChecklistRow, ChecklistSheet, Outcome};

use super::*;
use crate::{ChecklistStatus, attachments, checklists::PhotoOwner};

impl Core {
    /// Права на просмотр как у актов заказа. Печатается один сохранённый снимок,
    /// включая шаблон и имя сотрудника на тот момент. Версию для сверки при
    /// печати берём из того же заказа, по которому строится предпросмотр.
    pub async fn export_checklist(
        &self,
        actor: &Actor,
        (id, expected_version): (i64, Option<i64>),
        outgoing: bool,
        options: RenderOptions,
        pages: Option<PageSelection>,
        output: DocumentOutput,
    ) -> Result<(DocumentFile, DocumentOutput, i64), CoreError> {
        check_options(&options)?;
        if let DocumentOutput::Png { dpi } = output
            && !RASTER_DPI.contains(&dpi)
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "dpi",
                "out_of_range",
            )]));
        }
        let order = Order::from(self.get_order_model(actor, id).await?);
        let version = order.version;
        if expected_version.is_some_and(|expected| expected != version) {
            return Err(CoreError::Conflict {
                entity: "заказ",
                id,
                current_version: version,
            });
        }
        let (sheet, stamp, point, kind) = if outgoing {
            (
                order.outgoing_checklist,
                order.outgoing_checklist_stamp,
                order.pickup_point_id.or(order.service_point_id),
                DocumentKind::IssueAct,
            )
        } else {
            (
                order.checklist,
                order.checklist_stamp,
                order.service_point_id,
                DocumentKind::IntakeAct,
            )
        };
        let (mut sheet, stamp) = sheet.zip(stamp).ok_or(CoreError::NotFound {
            entity: "чек-лист",
            id,
        })?;
        // На первом листе только сводка, далее по два фрагмента. Не проверяем и
        // не читаем файлы для пропущенных страниц, но сохраняем нумерацию и счётчик.
        let photo_count = sheet.photos.len();
        let mut positions = Vec::new();
        sheet.photos = sheet
            .photos
            .into_iter()
            .enumerate()
            .filter_map(|(i, photo)| {
                if pages.as_ref().is_none_or(|p| p.contains(2 + i / 2)) {
                    positions.push(i);
                    Some(photo)
                } else {
                    None
                }
            })
            .collect();
        let images = sheet
            .check(self, &self.db, "checklist", PhotoOwner::Order(id))
            .await?;
        // Tauri для Windows принимает не более 64 МиБ на всё задание.
        // Ограничиваем суммарный несжатый растр 15 млн пикселей (60 МБ RGBA),
        // оставляя запас на округление размеров и упаковку PNG. У текстовой
        // сводки без приложения остаётся штатное разрешение принтера актов.
        let output = match output {
            DocumentOutput::Png { dpi } if !images.is_empty() => {
                let count = pages.as_ref().map_or_else(
                    || 1 + photo_count.div_ceil(2),
                    |selection| selection.as_slice().len(),
                );
                let square_inches = 210.0 * 297.0 / (25.4 * 25.4);
                let limit = (15_000_000.0 / (square_inches * count as f64)).sqrt() as u32;
                DocumentOutput::Png {
                    dpi: dpi.min(limit),
                }
            }
            other => other,
        };
        let mut crops = Vec::new();
        for (i, photo) in positions.into_iter().zip(sheet.photos) {
            let dir = self.data_dir()?;
            let path = images
                .iter()
                .find(|row| row.id == photo.attachment_id)
                .and_then(|row| attachments::resolve(dir, &row.path))
                .ok_or(CoreError::NotFound {
                    entity: "фото",
                    id: photo.attachment_id,
                })?;
            crops.push((i, photo, path));
        }
        let client = self.get_client(actor, order.client_id).await?;
        let point = self.document_point(point).await?;
        let firm = firm_values(&self.settings(), point.as_ref());
        let join = |left: &str, right: &str| {
            [firm[left].as_str(), firm[right].as_str()]
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
        };
        let mut form = ChecklistSheet {
            number: id,
            outgoing,
            template: sheet.template.name,
            firm: join("firm.name", "point.name"),
            contact: join("point.phone", "point.address"),
            client: client.full_name,
            phone: client
                .phones
                .first()
                .map(|p| format_phone(&p.phone))
                .unwrap_or_default(),
            device: device_line(&order.device_type, &order.brand, &order.model),
            serial: order.serial,
            saved: stamp.at.format("%d.%m.%Y %H:%M").to_string(),
            employee: stamp.by,
            note: sheet.note,
            rows: sheet
                .template
                .items
                .into_iter()
                .map(|item| {
                    let result = sheet.results.iter().find(|r| r.key == item.key);
                    let status = match result.map(|r| r.status) {
                        Some(ChecklistStatus::Ok) => Outcome::Ok,
                        Some(ChecklistStatus::Defect) => Outcome::Defect,
                        Some(ChecklistStatus::Skipped) => Outcome::Skipped,
                        Some(ChecklistStatus::Absent) => Outcome::Absent,
                        None => Outcome::Pending,
                    };
                    ChecklistRow {
                        group: item.group,
                        label: item.label,
                        status,
                        note: result.map(|r| r.note.clone()).unwrap_or_default(),
                    }
                })
                .collect(),
            photos: (0..photo_count).map(|_| None).collect(),
        };
        self.render_gate
            .run(move || {
                for (i, photo, path) in crops {
                    form.photos[i] = Some(ChecklistImage {
                        svg: attachments::checklist_crop(&path, &photo)?,
                        description: photo.description,
                    });
                }
                form.export(output.into(), pages.as_ref(), job_limits(MAX_PAGES))
                    .map(|job| {
                        (
                            DocumentFile::from_job(job, Layout::OnePerPage),
                            output,
                            version,
                        )
                    })
                    .map_err(|e| docs_error(e, kind))
            })
            .await?
    }
}
