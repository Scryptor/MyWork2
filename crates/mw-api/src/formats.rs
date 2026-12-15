//! Уточнения стандартных схем utoipa для форматов, используемых MyWork.
use utoipa::openapi::{
    Content, RefOr, Schema,
    schema::{ArrayItems, KnownFormat, ObjectBuilder, SchemaFormat, Type},
};

pub(super) fn media(mime: &str, content: &mut RefOr<Content>) {
    if let RefOr::T(content) = content {
        if matches!(
            mime,
            "application/pdf"
                | "application/octet-stream"
                | "image/jpeg"
                | "image/png"
                | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                | "text/csv"
                | "text/vcard"
        ) {
            content.schema = Some(
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
                    .build()
                    .into(),
            );
        } else if let Some(schema) = &mut content.schema {
            local_dates(schema);
        }
    }
}

pub(super) fn local_dates(schema: &mut RefOr<Schema>) {
    let RefOr::T(schema) = schema else { return };
    let items = match schema {
        Schema::Object(obj) => {
            if obj.format == Some(SchemaFormat::KnownFormat(KnownFormat::DateTime)) {
                obj.format = Some(SchemaFormat::Custom("local-date-time".into()));
                obj.pattern.get_or_insert_with(|| {
                    r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?$".into()
                });
            }
            obj.properties.values_mut().for_each(local_dates);
            return;
        }
        Schema::Array(array) => {
            if let ArrayItems::RefOrSchema(item) = &mut array.items {
                local_dates(item);
            }
            return;
        }
        Schema::OneOf(s) => &mut s.items,
        Schema::AllOf(s) => &mut s.items,
        Schema::AnyOf(s) => &mut s.items,
        _ => return,
    };
    items.iter_mut().for_each(local_dates);
}
