//! Первая проверка и повтор внутри транзакции записи используют один алгоритм.
//! Номер строки относится к исходному файлу, порядок строк в БД несущественен.
use std::collections::{BTreeSet, HashMap, HashSet};

use mw_domain::money::Money;
use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};
use mw_domain::search::normalize_search;
use mw_domain::stock::MAX_STOCK_PRICE;
use mw_domain::validation::FieldError;
use sea_orm::ConnectionTrait;
use sha2::{Digest, Sha256};

use super::match_rows::Matches;
use super::table::{MAX_CELLS, MAX_DATA_ROWS, MAX_TABLE_BYTES, fits_json, invalid};
use super::{
    StockLoadAction as Action, StockLoadCategoryChoice as Category, StockLoadChoice,
    StockLoadExisting, StockLoadField as Field, StockLoadInput, StockLoadIssue,
    StockLoadItemChoice as Item, StockLoadOfferChoice as Offer, StockLoadOptions, StockLoadPreview,
    StockLoadReview, StockLoadRow, StockLoadStatus as Status, StockLoadSummary,
    StockSourceCellKind as Kind,
};
use crate::core::read_snapshot;
use crate::import::legacy_stock_state_in;
use crate::money_text::currency_symbol;
use crate::stock::catalog::{self, OfferKey};
use crate::stock::{StockOffer, StockOfferLinkState};
use crate::{Actor, Core, CoreError};

impl Core {
    pub async fn preview_stock_load(
        &self,
        actor: &Actor,
        input: StockLoadInput,
    ) -> Result<StockLoadPreview, CoreError> {
        actor.require(StockView)?;
        actor.require_any(&[StockCreate, StockEdit])?;
        let snapshot = read_snapshot(&self.db).await?;
        let preview = resolve(&snapshot, actor, &input).await?;
        snapshot.commit().await?;
        Ok(preview)
    }
}

const FIELDS: [Field; 9] = [
    Field::Name,
    Field::Sku,
    Field::CategoryPath,
    Field::PartType,
    Field::DeviceType,
    Field::Brand,
    Field::Model,
    Field::Color,
    Field::Price,
];

impl Field {
    fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Sku => "sku",
            Self::CategoryPath => "category_path",
            Self::PartType => "part_type",
            Self::DeviceType => "device_type",
            Self::Brand => "brand",
            Self::Model => "model",
            Self::Color => "color",
            Self::Price => "price",
        }
    }
}

impl StockLoadRow {
    fn text(&self, field: Field) -> &str {
        match field {
            Field::Name => Some(self.name.as_str()),
            Field::Sku => self.sku.as_deref(),
            Field::CategoryPath => self.category_path.as_deref(),
            Field::PartType => self.part_type.as_deref(),
            Field::DeviceType => self.device_type.as_deref(),
            Field::Brand => self.brand.as_deref(),
            Field::Model => self.model.as_deref(),
            Field::Color => self.color.as_deref(),
            Field::Price => self.price.as_deref(),
        }
        .unwrap_or_default()
        .trim()
    }

    fn skipped(&self, options: &StockLoadOptions) -> bool {
        self.choice.as_ref().is_some_and(|c| {
            (!options.catalog || c.offer == Offer::Skip)
                && (!options.stock || c.stock == Item::Skip)
        })
    }

    fn fields(&self, catalog: bool) -> [&str; FIELDS.len()] {
        FIELDS.map(|field| {
            if field == Field::Sku && !catalog {
                ""
            } else {
                self.text(field)
            }
        })
    }
}

impl From<FieldError> for StockLoadIssue {
    fn from(e: FieldError) -> Self {
        let message = e.message_ru().to_owned();
        Self {
            field: e.field,
            code: e.code,
            message,
        }
    }
}

impl StockLoadReview {
    fn issue(&mut self, field: &str, code: &str, message: &'static str) {
        self.errors
            .get_or_insert_default()
            .push(FieldError::with_message(field, code, message).into());
    }

    fn allow(&mut self, action: Action) {
        self.allowed.get_or_insert_default().push(action);
    }
}

fn validate_input(input: &StockLoadInput) -> Result<(), CoreError> {
    let options = &input.options;
    if !options.catalog && !options.stock {
        return Err(invalid(
            "options",
            "required",
            "Выберите справочник, склад или оба назначения",
        ));
    }
    if options.catalog {
        let mut errors = Vec::new();
        // Ограничиваем исходное поле до обработки списка, включая пробелы.
        catalog::validate_text(&mut errors, "supplier", &options.supplier);
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }
    }
    if input.rows.is_empty() {
        return Err(invalid("rows", "required", "Добавьте хотя бы одну строку"));
    }
    if input.rows.len() > MAX_DATA_ROWS as usize {
        return Err(invalid(
            "rows",
            "too_many_rows",
            "Разделите список на части до 50 000 строк",
        ));
    }
    if !fits_json(input, MAX_TABLE_BYTES) {
        return Err(invalid(
            "rows",
            "too_large",
            "Запрос превышает 16 МиБ. Уберите лишние столбцы или разделите файл",
        ));
    }
    let mut numbers = HashSet::new();
    let mut cells = 0;
    for r in &input.rows {
        if !(1..=MAX_DATA_ROWS + 1).contains(&r.source_row) {
            return Err(invalid(
                "source_row",
                "out_of_range",
                "Проверьте исходный номер строки",
            ));
        }
        if !numbers.insert(r.source_row) {
            return Err(invalid(
                "source_row",
                "duplicate",
                "Номер исходной строки повторяется",
            ));
        }
        let marked = r.cells.as_deref().unwrap_or_default();
        if marked.len() > FIELDS.len() {
            return Err(invalid(
                "cells",
                "too_many",
                "Укажите для каждого поля не больше одного признака ячейки",
            ));
        }
        // Число слагаемых и их величина уже ограничены числом строк и полей.
        cells += FIELDS
            .iter()
            .filter(|&&f| !r.text(f).is_empty() || marked.iter().any(|c| c.field == f))
            .count();
        if cells > MAX_CELLS {
            return Err(invalid(
                "rows",
                "too_many_cells",
                "Оставьте не больше 300 000 заполненных ячеек или разделите файл",
            ));
        }
    }
    Ok(())
}

/// У Money::parse есть рублёвые суффиксы. До разбора отделяем знак и сверяем
/// его с валютой предприятия, даже если она отличается от рубля.
fn currency_key(text: &str) -> String {
    let key = normalize_search(text);
    match key.as_str() {
        "р" | "р." | "руб" | "руб." | "rub" => "₽".into(),
        "eur" => "€".into(),
        "kzt" | "тг" => "₸".into(),
        "uah" | "грн" => "₴".into(),
        _ => key,
    }
}

fn parse_price(raw: &str, currency: &str) -> Result<Money, FieldError> {
    let invalid = || {
        FieldError::with_message(
            "price",
            "invalid",
            "Проверьте цену. Укажите число с точностью до двух знаков после запятой",
        )
    };
    let start = raw.find(|c: char| c.is_ascii_digit()).ok_or_else(invalid)?;
    let end = raw
        .rfind(|c: char| c.is_ascii_digit())
        .ok_or_else(invalid)?
        + 1;
    let prefix = raw[..start].trim();
    let suffix = raw[end..].trim();
    if prefix.starts_with('-') {
        return Err(FieldError::with_message(
            "price",
            "out_of_range",
            "Цена не может быть отрицательной",
        ));
    }
    if (!prefix.is_empty() && !suffix.is_empty())
        || (!prefix.is_empty() && currency_key(prefix) != currency)
        || (!suffix.is_empty() && currency_key(suffix) != currency)
    {
        return Err(currency_error());
    }
    let price = Money::parse(&raw[start..end]).map_err(|_| invalid())?;
    if price > MAX_STOCK_PRICE {
        return Err(FieldError::with_message(
            "price",
            "out_of_range",
            "Укажите цену не больше 10 000 000",
        ));
    }
    Ok(price)
}

fn currency_error() -> FieldError {
    FieldError::with_message(
        "price",
        "currency",
        "Укажите цену в валюте мастерской или исправьте обозначение валюты",
    )
}

fn prepare(
    row: &StockLoadRow,
    supplier: Option<&str>,
    currency: &str,
) -> (StockLoadReview, Option<OfferKey>) {
    let mut review = StockLoadReview {
        source_row: row.source_row,
        ..Default::default()
    };
    let mut errors = Vec::new();
    let mut fields = BTreeSet::new();
    for cell in row.cells.iter().flatten() {
        if cell.field == Field::Sku && supplier.is_none() {
            continue;
        }
        let field = cell.field.key();
        if !fields.insert(cell.field) {
            errors.push(FieldError::with_message(
                field,
                "duplicate",
                "Поле назначено повторно",
            ));
        }
        match cell.kind {
            Kind::Formula | Kind::Error | Kind::Unsupported => {
                errors.push(FieldError::with_message(
                    field,
                    "unsupported",
                    "Замените формулу, ошибку или неподдерживаемый формат значением",
                ))
            }
            Kind::Number if row.text(cell.field).is_empty() => {
                errors.push(FieldError::required(field))
            }
            Kind::Number
                if cell.field == Field::Sku
                    && row
                        .choice
                        .as_ref()
                        .is_none_or(|c| c.confirm_numeric_sku != Some(true)) =>
            {
                errors.push(FieldError::with_message(
                    field,
                    "confirm_number",
                    "Проверьте числовой артикул. Excel мог убрать начальные нули",
                ));
            }
            _ => {}
        }
        if cell.field == Field::Price
            && let Some(symbol) = &cell.currency
            && currency_key(symbol) != currency
        {
            errors.push(currency_error());
        }
    }
    let mut empty = true;
    for field in FIELDS {
        if field == Field::Sku && supplier.is_none() {
            continue;
        }
        let text = row.text(field);
        if !text.is_empty() {
            empty = false;
            if field == Field::Price {
                match parse_price(text, currency) {
                    Ok(price) => review.price = Some(price),
                    Err(error) => errors.push(error),
                }
            } else {
                catalog::validate_text(&mut errors, field.key(), text);
            }
        }
    }
    if empty && errors.is_empty() {
        review.status = Status::Empty;
        return (review, None);
    }
    if row.name.trim().is_empty() {
        errors.push(FieldError::required("name"));
    }
    if !errors.is_empty() {
        // Числовой код ещё нельзя записывать, но он уже известен для
        // группировки. Ошибка строки не даёт выбрать другую цену по тому же коду.
        let key_field = if supplier.is_some() && !row.text(Field::Sku).is_empty() {
            "sku"
        } else {
            "name"
        };
        let unknown = errors
            .iter()
            .any(|e| e.field == key_field && e.code != "confirm_number");
        review.status = Status::Invalid;
        review.errors = Some(errors.into_iter().map(StockLoadIssue::from).collect());
        if unknown {
            return (review, None);
        }
    }
    let key = if let Some(supplier) = supplier {
        catalog::identity(supplier, row.text(Field::Sku), &row.name)
    } else {
        catalog::identity("", "", &row.name)
    };
    (review, Some(key))
}

/// Сначала убираем точные повторы. Разные варианты одного ключа остаются
/// спорными вплоть до явного пропуска всех вариантов, кроме одного.
fn group_file(
    input: &StockLoadInput,
    reviews: &mut [StockLoadReview],
    keys: &mut [Option<OfferKey>],
) {
    let mut groups = HashMap::<_, Vec<_>>::new();
    for (i, key) in keys.iter().enumerate() {
        if let Some(key) = key {
            groups.entry(key).or_default().push(i);
        }
    }
    for mut indices in groups.into_values().filter(|group| group.len() > 1) {
        indices.sort_unstable_by_key(|&i| input.rows[i].source_row);
        let mut first = HashMap::new();
        indices.retain(|&i| {
            let row = &input.rows[i];
            if reviews[i].status == Status::Invalid {
                return !row.skipped(&input.options);
            }
            let fields = row.fields(input.options.catalog);
            let original = *first.entry(fields).or_insert(row.source_row);
            if row.source_row != original {
                reviews[i].status = Status::Duplicate;
                reviews[i].duplicate_of = Some(original);
                return false;
            }
            !row.skipped(&input.options)
        });
        if indices.len() > 1 {
            for &i in &indices {
                let other = if i == indices[0] {
                    indices[1]
                } else {
                    indices[0]
                };
                if reviews[i].status != Status::Invalid {
                    reviews[i].status = Status::Conflict;
                }
                reviews[i].conflict_with = Some(input.rows[other].source_row);
            }
        }
    }
    for (key, review) in keys.iter_mut().zip(reviews) {
        if matches!(
            review.status,
            Status::Duplicate | Status::Conflict | Status::Invalid
        ) {
            *key = None;
        }
    }
}

/// Заполненные значения предложения и новой позиции. Если меняют только цену,
/// остальные поля берём из предложения, а не из неподтверждённой строки.
#[derive(serde::Serialize)]
pub(super) struct Values<'a> {
    pub name: &'a str,
    pub category_path: &'a str,
    pub part_type: &'a str,
    pub device_type: &'a str,
    pub brand: &'a str,
    pub model: &'a str,
    pub color: &'a str,
    pub price: Option<Money>,
}

impl StockLoadExisting {
    fn from_offer(offer: &StockOffer, row: &StockLoadRow) -> Self {
        let different = |field, value: &str| (row.text(field) != value).then(|| value.to_owned());
        Self {
            id: offer.id,
            version: offer.version,
            link: offer.link.clone(),
            name: different(Field::Name, &offer.name),
            category_path: different(Field::CategoryPath, &offer.category_path),
            part_type: different(Field::PartType, &offer.part_type),
            device_type: different(Field::DeviceType, &offer.device_type),
            brand: different(Field::Brand, &offer.brand),
            model: different(Field::Model, &offer.model),
            color: different(Field::Color, &offer.color),
            price: offer.price,
        }
    }

    fn original(&self, field: Field) -> Option<&str> {
        match field {
            Field::Name => self.name.as_deref(),
            Field::CategoryPath => self.category_path.as_deref(),
            Field::PartType => self.part_type.as_deref(),
            Field::DeviceType => self.device_type.as_deref(),
            Field::Brand => self.brand.as_deref(),
            Field::Model => self.model.as_deref(),
            Field::Color => self.color.as_deref(),
            Field::Sku | Field::Price => None,
        }
    }
}

impl StockLoadReview {
    pub(super) fn values<'a>(&'a self, row: &'a StockLoadRow, choice: &Offer) -> Values<'a> {
        let changed = |field| matches!(choice, Offer::Update(fields) if fields.contains(&field));
        let text = |field| match &self.offer {
            Some(offer) if !changed(field) => {
                offer.original(field).unwrap_or_else(|| row.text(field))
            }
            _ => row.text(field),
        };
        Values {
            name: text(Field::Name),
            category_path: text(Field::CategoryPath),
            part_type: text(Field::PartType),
            device_type: text(Field::DeviceType),
            brand: text(Field::Brand),
            model: text(Field::Model),
            color: text(Field::Color),
            price: match &self.offer {
                Some(offer) if !changed(Field::Price) => offer.price,
                _ => self.price,
            },
        }
    }
}

fn differences(
    row: &StockLoadRow,
    price: Option<Money>,
    offer: &StockLoadExisting,
) -> Option<Vec<Field>> {
    let fields: Vec<_> = FIELDS
        .into_iter()
        .filter(|&field| match field {
            Field::Sku => false,
            Field::Price => price.is_some() && price != offer.price,
            _ => !row.text(field).is_empty() && offer.original(field).is_some(),
        })
        .collect();
    (!fields.is_empty()).then_some(fields)
}

struct Context<'a> {
    options: &'a StockLoadOptions,
    supplier: Option<&'a str>,
    data: &'a Matches,
    currency: &'a str,
    create: bool,
    edit: bool,
}

impl Context<'_> {
    fn select_offer(
        &self,
        row: &StockLoadRow,
        review: &mut StockLoadReview,
        requested: &Offer,
    ) -> Offer {
        let new = self.options.catalog && review.offer.is_none();
        if new {
            review.similar = self.data.similar.get(&normalize_search(&row.name)).cloned();
            if self.create {
                review.allow(Action::Insert);
            }
        } else if let Some(offer) = &review.offer {
            review.differences = differences(row, review.price, offer);
            if self.edit && review.differences.is_some() {
                review.allow(Action::Update);
            }
        }
        match requested {
            Offer::Auto if new && self.create && review.similar.is_none() => Offer::Insert,
            Offer::Auto | Offer::Skip => Offer::Skip,
            Offer::Insert if new && self.create => Offer::Insert,
            Offer::Update(fields)
                if self.edit && !fields.is_empty() && fields.len() < FIELDS.len() =>
            {
                let different = review.differences.as_deref().unwrap_or_default();
                let mut chosen = fields.clone();
                chosen.sort_unstable();
                chosen.dedup();
                if chosen.len() == fields.len() && chosen.iter().all(|f| different.contains(f)) {
                    return Offer::Update(chosen);
                }
                review.issue(
                    "offer",
                    "invalid",
                    "Выберите только изменившиеся непустые поля предложения",
                );
                Offer::Skip
            }
            _ => {
                review.issue(
                    "offer",
                    "not_allowed",
                    "Это действие со справочником недоступно",
                );
                Offer::Skip
            }
        }
    }

    fn select_item(
        &self,
        review: &mut StockLoadReview,
        requested: &StockLoadChoice,
        offer: &Offer,
        name_key: &str,
    ) -> Item {
        let linked = review
            .offer
            .as_ref()
            .is_some_and(|o| o.link != StockOfferLinkState::Free);
        let available = self.options.stock && !linked;
        let compare_code = review.similar.is_some() && requested.offer == Offer::Auto;
        let can_link =
            available && self.edit && (review.offer.is_some() || *offer == Offer::Insert);
        let can_create = available && self.create && !compare_code;
        let compare_fields = review.differences.is_some() && *offer == Offer::Skip;
        let use_saved = requested.use_saved == Some(true);
        if can_create || can_link {
            review.matches = self
                .data
                .items
                .get(name_key)
                .map(|group| group.summary.clone());
        }
        if can_create {
            if compare_fields {
                review.allow(Action::UseSaved);
            }
            review.allow(if review.matches.is_some() {
                Action::CreateSeparate
            } else {
                Action::Create
            });
        }
        if can_link {
            review.allow(Action::Link);
        }
        if use_saved && !(can_create && compare_fields) {
            review.issue(
                "use_saved",
                "not_allowed",
                "Проверьте выбранное сохранённое предложение",
            );
        }
        let create = can_create && (!compare_fields || use_saved);
        match requested.stock {
            Item::Auto if create && review.matches.is_none() => Item::Create,
            Item::Auto | Item::Skip => Item::Skip,
            Item::Create if create && review.matches.is_none() => Item::Create,
            Item::CreateSeparate if create && review.matches.is_some() => Item::CreateSeparate,
            Item::Link(target) if can_link => {
                if let Some(item) = self
                    .data
                    .targets
                    .get(&target.id)
                    .filter(|m| m.version == target.version)
                {
                    review.target = Some(item.clone());
                    return Item::Link(target);
                }
                review.issue(
                    "target",
                    "unavailable",
                    "Выберите действующую позицию заново",
                );
                Item::Skip
            }
            _ => {
                review.issue(
                    "stock",
                    "not_allowed",
                    "Это действие с позицией недоступно. Проверьте совпадения и выбранные поля",
                );
                Item::Skip
            }
        }
    }

    fn resolve_row(
        &self,
        key: &OfferKey,
        row: &StockLoadRow,
        review: &mut StockLoadReview,
    ) -> Result<(), CoreError> {
        if let Some(offer) = self.data.offers.get(key) {
            if offer.hidden {
                review.status = Status::Hidden;
                return Ok(());
            }
            review.offer = Some(StockLoadExisting::from_offer(offer, row));
        }
        let automatic = StockLoadChoice::default();
        let requested = row.choice.as_ref().unwrap_or(&automatic);
        let offer = self.select_offer(row, review, &requested.offer);
        let name_key = normalize_search(review.values(row, &offer).name);
        let stock = self.select_item(review, requested, &offer, &name_key);
        let creating = matches!(stock, Item::Create | Item::CreateSeparate);
        let mut category = Category::None;
        if creating {
            let values = review.values(row, &offer);
            match self.data.categories.resolve(
                requested.category,
                values.category_path,
                self.options.category_id,
            ) {
                Ok(chosen) => category = chosen,
                Err(error) => review.errors.get_or_insert_default().push(error.into()),
            }
            if self.options.service_point_id.is_some_and(|id| id != 0) {
                match &self.data.point {
                    None => {
                        review.issue("service_point_id", "invalid", "Выберите существующую точку")
                    }
                    Some(point) if point.archived => {
                        review.issue("service_point_id", "archived", "Выберите действующую точку")
                    }
                    _ => {}
                }
            }
        }
        if review.errors.is_some() {
            review.status = Status::Invalid;
            review.target = None;
            return Ok(());
        }
        if offer == Offer::Skip && stock == Item::Skip {
            review.status = if row.skipped(self.options) {
                Status::Skipped
            } else if review.similar.is_some()
                || review.differences.is_some()
                || review.matches.is_some()
            {
                Status::Compare
            } else if review
                .offer
                .as_ref()
                .is_some_and(|o| o.link != StockOfferLinkState::Free)
            {
                Status::Linked
            } else if review.offer.is_some() {
                Status::Unchanged
            } else {
                Status::NoAccess
            };
            return Ok(());
        }
        let numeric = self.options.catalog
            && row
                .cells
                .iter()
                .flatten()
                .any(|cell| cell.field == Field::Sku && cell.kind == Kind::Number);
        let choice = StockLoadChoice {
            offer,
            stock,
            category,
            confirm_numeric_sku: numeric.then_some(true),
            use_saved: (creating && requested.use_saved == Some(true)).then_some(true),
        };
        if creating {
            let values = review.values(row, &choice.offer);
            let name = (values.name != row.name.trim()).then(|| values.name.to_owned());
            review.item_price = Some(if self.options.use_price {
                values.price.unwrap_or_default()
            } else {
                Money::ZERO
            });
            review.item_name = name;
        }
        review.status = Status::Ready;
        review.token = Some(self.token(row, review, &choice, &name_key)?);
        review.choice = Some(choice);
        Ok(())
    }

    fn token(
        &self,
        row: &StockLoadRow,
        review: &StockLoadReview,
        choice: &StockLoadChoice,
        name_key: &str,
    ) -> Result<String, CoreError> {
        // У предложений с разными артикулами одно имя допустимо. Соседняя часть
        // может добавить такое предложение, не меняя уже подтверждённый ключ.
        let catalog = self
            .supplier
            .map(|supplier| (supplier, row.text(Field::Sku)));
        let offer = review.offer.as_ref().map(|o| (o.id, o.version));
        let creation = review.item_price.map(|price| {
            let category = match choice.category {
                Category::Id(id) => self.data.categories.paths.get(&id),
                _ => None,
            };
            let point = self
                .data
                .point
                .as_ref()
                .map(|p| (p.id, p.name.as_str(), p.archived));
            let items = self
                .data
                .items
                .get(name_key)
                .map(|m| hex::encode(m.digest.clone().finalize()));
            (
                review.values(row, &choice.offer),
                price,
                self.options.use_price,
                category,
                point,
                items,
            )
        });
        let mut cells: Vec<_> = row
            .cells
            .iter()
            .flatten()
            .filter(|c| self.options.catalog || c.field != Field::Sku)
            .collect();
        cells.sort_unstable_by_key(|c| c.field);
        let source = row.fields(self.options.catalog);
        let currency =
            (review.price.is_some() || review.item_price.is_some()).then_some(self.currency);
        let data = (
            "stock-load-v1",
            row.source_row,
            source,
            cells,
            currency,
            catalog,
            choice,
            offer,
            creation,
        );
        let bytes = serde_json::to_vec(&data)
            .map_err(|_| CoreError::Internal("Ошибка проверки строки импорта".into()))?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }
}

/// По разным артикулам поставщика можно сохранить несколько предложений,
/// но во всём списке разрешаем создать только одну карточку с данным именем.
fn check_creations(input: &StockLoadInput, reviews: &mut [StockLoadReview]) {
    let mut groups = HashMap::<_, Vec<_>>::new();
    for (i, review) in reviews.iter().enumerate() {
        if review.item_price.is_some() {
            let name = review.item_name.as_deref().unwrap_or(&input.rows[i].name);
            groups.entry(normalize_search(name)).or_default().push(i);
        }
    }
    for mut indices in groups.into_values().filter(|g| g.len() > 1) {
        indices.sort_unstable_by_key(|&i| input.rows[i].source_row);
        for &i in &indices {
            let other = if i == indices[0] {
                indices[1]
            } else {
                indices[0]
            };
            let review = &mut reviews[i];
            review.status = Status::Conflict;
            review.conflict_with = Some(input.rows[other].source_row);
            review.issue(
                "stock",
                "duplicate",
                "Оставьте создание одной позиции или уточните наименования",
            );
            review.choice = None;
            review.item_name = None;
            review.item_price = None;
            review.token = None;
        }
    }
}

fn summarize(reviews: &[StockLoadReview]) -> StockLoadSummary {
    let mut summary = StockLoadSummary::default();
    // Каждый счётчик ограничен MAX_DATA_ROWS.
    for row in reviews {
        let Some(choice) = &row.choice else {
            summary.skipped += 1;
            summary.empty += u32::from(row.status == Status::Empty);
            continue;
        };
        summary.selected += 1;
        match choice.offer {
            Offer::Insert => summary.insert_offers += 1,
            Offer::Update(_) => summary.update_offers += 1,
            _ => {}
        }
        match choice.stock {
            Item::Create | Item::CreateSeparate => summary.create_items += 1,
            Item::Link(_) => summary.link_existing += 1,
            _ => {}
        }
    }
    summary
}

fn too_large() -> CoreError {
    invalid(
        "rows",
        "preview_too_large",
        "Результат проверки превышает 16 МиБ. Разделите файл и проверьте части отдельно",
    )
}

/// Проверка всей таблицы или уже выбранных строк в транзакции записи.
pub(super) async fn resolve(
    conn: &impl ConnectionTrait,
    actor: &Actor,
    input: &StockLoadInput,
) -> Result<StockLoadPreview, CoreError> {
    actor.require(StockView)?;
    actor.require_any(&[StockCreate, StockEdit])?;
    validate_input(input)?;
    // Пустой поставщик допустим для справочника. В режиме одного склада
    // поставщик и внешний артикул не участвуют в сопоставлении или отпечатке.
    let supplier = input.options.catalog.then(|| input.options.supplier.trim());
    let settings = crate::settings::load(conn).await?;
    let currency = currency_symbol(&settings);
    let key = currency_key(currency);
    let (mut rows, mut keys): (Vec<_>, Vec<_>) = input
        .rows
        .iter()
        .map(|row| prepare(row, supplier, &key))
        .unzip();
    group_file(input, &mut rows, &mut keys);
    let data = Matches::load(conn, actor, input, &keys).await?;
    let context = Context {
        options: &input.options,
        supplier,
        data: &data,
        currency,
        create: actor.permissions().contains(StockCreate),
        edit: actor.permissions().contains(StockEdit),
    };
    let mut remaining = MAX_TABLE_BYTES;
    for ((row, key), review) in input.rows.iter().zip(&keys).zip(&mut rows) {
        if let Some(key) = key {
            context.resolve_row(key, row, review)?;
        }
        // Многократное совпадение одного имени не должно размножить примеры
        // в памяти на весь файл до проверки общего размера ответа.
        let size = serde_json::to_vec(review).map_err(|_| too_large())?.len();
        remaining = remaining.checked_sub(size).ok_or_else(too_large)?;
    }
    check_creations(input, &mut rows);
    let summary = summarize(&rows);
    let pending_import_id = if summary.create_items > 0 {
        let state = legacy_stock_state_in(conn).await?;
        state.import_id.filter(|_| state.available)
    } else {
        None
    };
    let preview = StockLoadPreview {
        rows,
        summary,
        currency: currency.to_owned(),
        pending_import_id,
    };
    if !fits_json(&preview, MAX_TABLE_BYTES) {
        return Err(too_large());
    }
    Ok(preview)
}
