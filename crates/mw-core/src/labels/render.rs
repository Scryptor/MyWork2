use super::*;
use crate::{
    VersionedId,
    auth::sessions::new_token,
    documents::{
        CellStickerRequest, DocumentBatchRequest, DocumentBytes, DocumentFile, DocumentOutput,
    },
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{GrayImage, Luma};
use mw_docs::RenderOptions;
use mw_domain::{
    documents::DocumentKind,
    labels::{LabelProfile, LabelSpec},
    money::Money,
    pages::PageSelection,
};
use mw_thermal::{Bitmap, Images, Prepared, RenderedLabel};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashSet},
    io::Cursor,
    sync::Arc,
};

pub(super) const STALE: &str = "Данные изменились. Обновите предпросмотр этикетки";
const PREVIEW_SECS: i64 = 600;

#[derive(Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LabelSource {
    Form {
        spec: LabelSpec,
    },
    Orders {
        order_ids: Vec<i64>,
        pages: String,
        portrait: bool,
    },
    Cells {
        rack_id: i64,
        #[schema(required = true)]
        #[serde(deserialize_with = "crate::patch::required_nullable")]
        shelf: Option<i32>,
        #[schema(required = true)]
        #[serde(deserialize_with = "crate::patch::required_nullable")]
        cell: Option<i32>,
        pages: String,
        portrait: bool,
    },
    Stock {
        item_id: i64,
        #[schema(required = true)]
        #[serde(deserialize_with = "crate::patch::required_nullable")]
        place: Option<String>,
        #[schema(required = true)]
        #[serde(deserialize_with = "crate::patch::required_nullable")]
        price: Option<Money>,
        portrait: bool,
    },
}

impl std::fmt::Debug for LabelSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Form { .. } => "Form",
            Self::Orders { .. } => "Orders",
            Self::Cells { .. } => "Cells",
            Self::Stock { .. } => "Stock",
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelRequest {
    #[schema(required = true)]
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    pub printer: Option<VersionedId>,
    pub profile: LabelProfile,
    pub source: LabelSource,
    pub copies: u16,
}
#[derive(Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelPreview {
    pub token: String,
    pub title: String,
    pub index: u32,
    pub total: u32,
    pub copies: u16,
    pub width: u32,
    pub height: u32,
    pub png: String,
    pub warnings: Vec<String>,
    pub blockers: Vec<String>,
    pub codes: Vec<String>,
}

pub(super) struct Frame {
    pub bitmap: Bitmap,
    rotated: bool,
    codes: Vec<String>,
}
pub(super) struct Snapshot {
    pub owner: i64,
    pub request: LabelRequest,
    pub stamp: String,
    pub frames: Vec<Frame>,
    driver_width: Option<u32>,
    pub images: BTreeSet<String>,
    pub blockers: Vec<String>,
    pub expires: i64,
    pub size: usize,
    pub digest: String,
    title: String,
    warnings: Vec<String>,
}

pub(super) fn checked_bitmap(
    profile: &LabelProfile,
    rendered: &mut RenderedLabel,
) -> mw_thermal::Result<Bitmap> {
    let bitmap = mw_thermal::raster(profile, &rendered.image, rendered.rotated)?;
    if bitmap.clipped {
        rendered
            .warnings
            .push("После сдвига макет выходит за край. Проверьте поля и калибровку".into());
    }
    if bitmap.data.iter().all(|b| *b == 0) {
        rendered
            .warnings
            .push("На этикетке нет печатных точек".into());
    }
    Ok(bitmap)
}

impl Snapshot {
    fn new(actor: &Actor, request: LabelRequest, stamp: String) -> Result<Self> {
        let size = encode(&request)?.len() + 1024;
        Ok(Self {
            owner: owner(actor),
            request,
            stamp,
            size,
            frames: vec![],
            driver_width: None,
            images: BTreeSet::new(),
            blockers: vec![],
            expires: 0,
            digest: String::new(),
            title: String::new(),
            warnings: vec![],
        })
    }
    fn add(&mut self, mut rendered: RenderedLabel) -> Result<()> {
        let bitmap = checked_bitmap(&self.request.profile, &mut rendered).map_err(invalid)?;
        if let Some(width) = self.driver_width
            && bitmap.exceeds_width(width)
        {
            rendered.warnings.push("Макет выходит за правый край этикетки. Уменьшите сдвиг вправо или оставьте больше места у края".into());
        }
        for issue in rendered.warnings {
            if self.blockers.len() < 12 {
                self.blockers
                    .push(format!("Этикетка №{} — {issue}", self.frames.len() + 1));
            }
        }
        self.size +=
            bitmap.data.len() + rendered.codes.iter().map(String::len).sum::<usize>() + 128;
        self.frames.push(Frame {
            bitmap,
            rotated: rendered.rotated,
            codes: rendered.codes,
        });
        Ok(())
    }
    fn draw(mut self, form: Prepared, images: Images) -> Result<Self> {
        self.images = form.image_ids();
        for i in 0..form.pages.len() {
            self.add(
                form.render(&self.request.profile, i, &images)
                    .map_err(invalid)?,
            )?;
        }
        Ok(self)
    }

    fn document(mut self, file: DocumentFile, rotated: bool) -> Result<Self> {
        let DocumentBytes::Png(pages) = file.bytes else {
            return Err(invalid("Не удалось построить растр документа"));
        };
        mw_thermal::check_batch(pages.len(), self.request.copies, &self.request.profile)
            .map_err(invalid)?;
        if file.barcode_text_only {
            self.warnings
                .push("Штрихкод не помещается. Напечатан будет только его номер".into());
        }
        if let Some(size) = file.qr_min_size_mm {
            self.warnings.push(format!(
                "Для QR-кода нужно не менее {size} мм. Проверьте макет"
            ));
        }
        if file.standard_fallback {
            self.warnings
                .push("Ошибка в шаблоне мастерской. Показан стандартный шаблон".into());
        }
        let (w, h) = self.request.profile.dimensions().map_err(invalid)?;
        let (w, h) = if rotated { (h, w) } else { (w, h) };
        for data in pages {
            let pic = image::load_from_memory_with_format(&data, image::ImageFormat::Png)
                .map_err(|_| invalid("Ошибка чтения страницы документа"))?
                .into_luma8();
            // Typst округляет размер страницы вверх. Не масштабируем модули кода.
            if pic.width().abs_diff(w) > 1 || pic.height().abs_diff(h) > 1 {
                return Err(invalid("Размер страницы документа не соответствует рулону"));
            }
            let mut image = GrayImage::from_pixel(w, h, Luma([255]));
            image::imageops::replace(&mut image, &pic, 0, 0);
            let clipped = (pic.width() > w || pic.height() > h)
                && pic
                    .enumerate_pixels()
                    .any(|(x, y, p)| (x >= w || y >= h) && p[0] < 150);
            self.add(RenderedLabel {
                image,
                rotated,
                warnings: if clipped {
                    vec!["Часть документа выходит за край рулона".into()]
                } else {
                    vec![]
                },
                codes: vec![],
            })?;
        }
        Ok(self)
    }

    fn page(&self, token: String, index: u32) -> Result<LabelPreview> {
        let f = self
            .frames
            .get(index as usize)
            .ok_or_else(|| invalid("Номер вне диапазона серии"))?;
        let pic = f
            .bitmap
            .preview(&self.request.profile, f.rotated)
            .map_err(invalid)?;
        let (width, height) = pic.dimensions();
        let mut png = Cursor::new(Vec::new());
        pic.write_to(&mut png, image::ImageFormat::Png)
            .map_err(|_| invalid("Не удалось подготовить изображение"))?;
        Ok(LabelPreview {
            token,
            title: self.title.clone(),
            index,
            total: self.frames.len() as u32,
            copies: self.request.copies,
            width,
            height,
            png: STANDARD.encode(png.into_inner()),
            warnings: self.warnings.clone(),
            blockers: self.blockers.clone(),
            codes: f.codes.clone(),
        })
    }
}

fn selected(pages: &str) -> Result<Option<PageSelection>> {
    if pages.trim().is_empty() {
        Ok(None)
    } else if pages.len() > 1000 {
        Err(invalid("Слишком длинный список страниц"))
    } else {
        PageSelection::parse(pages).map(Some).map_err(invalid)
    }
}

fn options(profile: &LabelProfile, portrait: bool) -> (RenderOptions, DocumentOutput, bool) {
    let (w, h) = (profile.width_mm as f32, profile.height_mm as f32);
    let rotated = if portrait { w > h } else { w < h };
    let dpi = u32::from(profile.dpi);
    (
        RenderOptions {
            label_mm: Some(if rotated { (h, w) } else { (w, h) }),
            dpi: Some(dpi),
            ..Default::default()
        },
        DocumentOutput::Png { dpi },
        rotated,
    )
}
impl Core {
    async fn form_snapshot(
        &self,
        actor: &Actor,
        mut snapshot: Snapshot,
        spec: LabelSpec,
    ) -> Result<Snapshot> {
        let today = self.now().date();
        let form = self
            .render_gate
            .run(move || mw_thermal::prepare(&spec, today))
            .await?
            .map_err(invalid)?;
        mw_thermal::check_batch(
            form.pages.len(),
            snapshot.request.copies,
            &snapshot.request.profile,
        )
        .map_err(invalid)?;
        if let LabelSource::Form { spec } = &mut snapshot.request.source {
            let meta = mw_thermal::catalog()
                .iter()
                .find(|t| t.id == spec.template)
                .ok_or_else(|| invalid("Неизвестный шаблон"))?;
            snapshot.title = meta.name.clone();
            // В истории сохраняется введённое содержание с датой изготовления на момент печати.
            for field in &meta.fields {
                if field["type"] == "date"
                    && let Some(key) = field["name"].as_str()
                {
                    spec.values[key] = form.spec.values[key].clone();
                }
            }
        }
        let images = self.label_images(actor, &form.image_ids()).await?;
        self.render_gate
            .run(move || snapshot.draw(form, images))
            .await?
    }

    async fn snapshot(&self, actor: &Actor, mut request: LabelRequest) -> Result<Snapshot> {
        check(&self.db, actor, USE).await?;
        request.source.access(actor, false)?;
        mw_thermal::check_batch(1, request.copies, &request.profile).map_err(invalid)?;
        let driver_width = if let Some(id) = &request.printer {
            let p = printers::find_printer(&self.db, id.id).await?;
            if p.version != id.version || encode(&request.profile)? != p.profile {
                return Err(invalid(STALE));
            }
            p.system_driver
                .then_some(request.profile.dimensions().map_err(invalid)?.0)
        } else {
            None
        };
        if let LabelSource::Orders { order_ids, .. } = &mut request.source {
            let mut seen = HashSet::new();
            order_ids.retain(|id| seen.insert(*id));
            if !(1..=100).contains(&order_ids.len()) || request.copies > 99 {
                return Err(invalid("Выберите до 100 заказов и до 99 копий"));
            }
        }
        let source = request.source.clone();
        let stamp = self.label_stamp(&self.db, &source).await?;
        let mut s = Snapshot::new(actor, request, stamp)?;
        s.driver_width = driver_width;
        let (file, rotated) = match source {
            LabelSource::Form { spec } => return self.form_snapshot(actor, s, spec).await,
            LabelSource::Stock {
                item_id,
                place,
                price,
                portrait,
            } => {
                let item = self.get_stock_item(actor, item_id).await?;
                if place
                    .as_ref()
                    .is_some_and(|p| !item.places.iter().any(|l| &l.code == p))
                {
                    return Err(invalid("Выберите место хранения этой позиции"));
                }
                let mut fields = vec![item.display_name.clone()];
                fields.extend(place);
                if let Some(value) = price {
                    if value < Money::ZERO || !value.is_json_safe() {
                        return Err(invalid("Проверьте цену на этикетке"));
                    }
                    fields.push(format!(
                        "{} {}",
                        value.format_ru(),
                        crate::money_text::currency_symbol(&self.settings())
                    ));
                }
                s.title = format!("Арт. {item_id} · {}", item.display_name);
                let spec = LabelSpec::new(
                    "barcode",
                    json!({"kind":"code128","data":item_id.to_string(),"caption":fields.join("\n"),
                    "orientation":if portrait{"portrait"}else{"landscape"}}),
                );
                return self.form_snapshot(actor, s, spec).await;
            }
            LabelSource::Orders {
                order_ids,
                pages,
                portrait,
            } => {
                s.title = if order_ids.len() == 1 {
                    format!("Заказ №{}", order_ids[0])
                } else {
                    format!("Заказов в партии · {}", order_ids.len())
                };
                let (options, output, rotated) = options(&s.request.profile, portrait);
                let req = DocumentBatchRequest {
                    kind: DocumentKind::Sticker,
                    order_ids,
                    options,
                };
                (
                    self.export_order_batch(actor, req, output, selected(&pages)?)
                        .await?,
                    rotated,
                )
            }
            LabelSource::Cells {
                rack_id,
                shelf,
                cell,
                pages,
                portrait,
            } => {
                if s.request.copies != 1 || shelf.is_some() != cell.is_some() {
                    return Err(invalid(
                        "Укажите полку и ячейку или выберите весь шкаф. Печатается один комплект",
                    ));
                }
                let (options, output, rotated) = options(&s.request.profile, portrait);
                let req = CellStickerRequest {
                    rack_id,
                    cell: shelf.zip(cell),
                    options,
                    pages: selected(&pages)?,
                };
                s.title = if cell.is_some() {
                    "Ячейка".into()
                } else {
                    "Шкаф и ячейки".into()
                };
                (
                    self.export_cell_stickers(actor, req, output).await?,
                    rotated,
                )
            }
        };
        self.render_gate
            .run(move || s.document(file, rotated))
            .await?
    }

    pub async fn preview_label(
        &self,
        actor: &Actor,
        request: LabelRequest,
    ) -> Result<LabelPreview> {
        let mut s = self.snapshot(actor, request).await?;
        if s.stamp != self.label_stamp(&self.db, &s.request.source).await? {
            return Err(invalid(STALE));
        }
        let now = self.now_utc().timestamp();
        s.expires = now + PREVIEW_SECS;
        let mut hash = Sha256::new();
        for f in &s.frames {
            hash.update(&f.bitmap.data);
        }
        s.digest = hex::encode(hash.finalize());
        let token = new_token()?;
        let s = Arc::new(s);
        self.labels.insert(now, token.clone(), s.clone())?;
        self.render_gate.run(move || s.page(token, 0)).await?
    }

    pub async fn label_preview_page(
        &self,
        actor: &Actor,
        token: &str,
        index: u32,
    ) -> Result<LabelPreview> {
        check(&self.db, actor, USE).await?;
        let s = self
            .labels
            .preview(token, actor, self.now_utc().timestamp())?;
        s.request.source.access(actor, false)?;
        let token = token.to_owned();
        self.render_gate.run(move || s.page(token, index)).await?
    }
}
