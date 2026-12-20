//! XLSX без вычисления формул и преобразования десятичных строк в числа.
//! В памяти только части архива и разреженные данные выбранного листа.
use std::collections::{HashMap, HashSet};
use std::io::{self, Cursor, Read};

use mw_domain::search::normalize_search;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion, escape::resolve_predefined_entity};
use zip::ZipArchive;

use super::table::{
    MAX_CELLS, MAX_COLUMNS, MAX_TABLE_BYTES, Rows, StockSourceCellKind as Kind, StockSourceFormat,
    StockSourceOptions, StockSourceTable, check_row, invalid, table_too_large, too_many_cells,
    too_many_columns,
};
use crate::CoreError;

type Result<T> = std::result::Result<T, CoreError>;
const MAX_UNPACKED: u64 = 32 * 1024 * 1024;
const MAX_PARTS: usize = 4096;
const MAX_STYLES: usize = 65_536;

fn broken() -> CoreError {
    invalid(
        "source",
        "invalid",
        "Не удалось прочитать книгу. Сохраните её как XLSX без пароля и макросов",
    )
}

fn unsupported() -> CoreError {
    invalid(
        "source",
        "unsupported",
        "Используйте XLSX без пароля, макросов и внешних ссылок на листы",
    )
}

fn too_large() -> CoreError {
    invalid(
        "source",
        "unpacked_too_large",
        "Распакованная книга превышает 32 МиБ. Разделите файл",
    )
}

type Parts = HashMap<String, String>;

/// Проверяем размер и контрольную сумму каждой части, даже на других листах.
/// Размер из каталога ZIP не используется для выделения памяти.
fn unpack(bytes: &[u8]) -> Result<Parts> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    if zip.len() > MAX_PARTS {
        return Err(unsupported());
    }
    zip.validate_header_consistency().map_err(|_| broken())?;
    let mut parts = Parts::new();
    let mut names = HashSet::new();
    let mut left = MAX_UNPACKED;
    for i in 0..zip.len() {
        let meta = zip.by_index_data(i).map_err(|_| broken())?;
        let name = meta.name().map_err(|_| broken())?.into_owned();
        if meta.encrypted() || meta.is_symlink() || !safe_path(name.trim_end_matches('/')) {
            return Err(unsupported());
        }
        let key = normalize_search(&name);
        if !names.insert(key.clone()) || key.contains("vbaproject") || key.contains("macrosheets/")
        {
            return Err(unsupported());
        }
        if meta.size() > left {
            return Err(too_large());
        }
        let mut file = zip.by_index(i).map_err(|_| broken())?.take(left + 1);
        if key.ends_with(".xml") || key.ends_with(".rels") {
            let mut xml = String::new();
            file.read_to_string(&mut xml).map_err(|_| broken())?;
            left = left.checked_sub(xml.len() as u64).ok_or_else(too_large)?;
            if xml.contains("<!DOCTYPE") || xml.contains('\0') {
                return Err(unsupported());
            }
            if name == "[Content_Types].xml" {
                check_content_types(&xml)?;
            } else if name.starts_with("xl/") {
                parts.insert(name, xml);
            }
        } else {
            let count = io::copy(&mut file, &mut io::sink()).map_err(|_| broken())?;
            left = left.checked_sub(count).ok_or_else(too_large)?;
        }
    }
    Ok(parts)
}

fn safe_path(path: &str) -> bool {
    path.len() <= 1024
        && !path.contains(['\\', ':', '?', '#', '\0'])
        && path.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

enum Node<'a> {
    Start(&'a BytesStart<'a>),
    Text(&'a str),
    End,
}

/// Не доверяем глубине, количеству атрибутов и заявленным размерам коллекций.
/// Путь из локальных имён отличает данные ячейки от примечаний и других разделов.
fn walk(
    input: &str,
    root: &str,
    mut visit: impl FnMut(&str, Node<'_>) -> Result<()>,
) -> Result<()> {
    let mut reader = Reader::from_str(input);
    reader.config_mut().expand_empty_elements = true;
    let mut path = String::new();
    let mut seen = false;
    let mut depth = 0;
    loop {
        match reader.read_event().map_err(|_| broken())? {
            Event::Start(tag) => {
                let name = tag.local_name().into_inner();
                if depth == 0 {
                    if seen || name != root {
                        return Err(broken());
                    }
                    seen = true;
                }
                depth += 1;
                if depth > 64 || name.len() > 256 || name.contains('/') || tag.len() > 128 * 1024 {
                    return Err(unsupported());
                }
                for (i, attr) in tag.attributes().enumerate() {
                    if i >= 128 || attr.is_err() {
                        return Err(broken());
                    }
                }
                path.push('/');
                path.push_str(name);
                visit(&path, Node::Start(&tag))?;
            }
            Event::End(_) => {
                visit(&path, Node::End)?;
                path.truncate(path.rfind('/').ok_or_else(broken)?);
                depth -= 1;
            }
            Event::Text(text) if depth != 0 => visit(&path, Node::Text(&text.xml10_content()))?,
            Event::Text(text) if text.trim().is_empty() => {}
            Event::CData(text) if depth != 0 => visit(&path, Node::Text(&text.xml10_content()))?,
            Event::GeneralRef(entity) if depth != 0 => {
                if let Some(c) = entity.resolve_char_ref().map_err(|_| broken())? {
                    visit(&path, Node::Text(c.encode_utf8(&mut [0; 4])))?;
                } else {
                    visit(
                        &path,
                        Node::Text(resolve_predefined_entity(&entity).ok_or_else(broken)?),
                    )?;
                }
            }
            Event::Comment(_) | Event::PI(_) => {}
            Event::Decl(_) if !seen => {}
            Event::Eof if seen && depth == 0 => return Ok(()),
            _ => return Err(broken()),
        }
    }
}

fn attr(tag: &BytesStart<'_>, key: &str) -> Result<Option<String>> {
    let mut value = None;
    for item in tag.attributes().with_checks(false) {
        let item = item.map_err(|_| broken())?;
        if item.key.local_name().into_inner() == key {
            if value.is_some() {
                return Err(broken());
            }
            value = Some(
                item.normalized_value(XmlVersion::Implicit1_0)
                    .map_err(|_| broken())?
                    .into_owned(),
            );
        }
    }
    Ok(value)
}

fn required(tag: &BytesStart<'_>, key: &str) -> Result<String> {
    attr(tag, key)?.filter(|s| !s.is_empty()).ok_or_else(broken)
}

fn check_content_types(xml: &str) -> Result<()> {
    walk(xml, "Types", |_, node| {
        if let Node::Start(tag) = node
            && let Some(content) = attr(tag, "ContentType")?
        {
            let kind = normalize_search(&content);
            if kind.contains("macroenabled")
                || kind.contains("vbaproject")
                || kind.contains("macrosheet")
            {
                return Err(unsupported());
            }
        }
        Ok(())
    })
}

/// Допускаются пути относительно xl/workbook.xml и от корня самого пакета.
fn relationship_target(target: &str) -> Result<String> {
    let relative = target.strip_prefix("/xl/").unwrap_or(target);
    if !safe_path(relative) || relative.contains('%') || !relative.ends_with(".xml") {
        return Err(unsupported());
    }
    Ok(format!("xl/{relative}"))
}

#[derive(Default)]
struct Workbook {
    sheets: Vec<String>,
    paths: Vec<String>,
    styles: Option<String>,
    strings: Option<String>,
}

fn workbook(parts: &Parts) -> Result<Workbook> {
    let mut book = Workbook::default();
    let mut links = HashMap::new();
    let mut ids = HashSet::new();
    let mut targets = HashSet::new();
    let rels = parts.get("xl/_rels/workbook.xml.rels").ok_or_else(broken)?;
    walk(rels, "Relationships", |path, node| {
        if let ("/Relationships/Relationship", Node::Start(tag)) = (path, node) {
            let id = required(tag, "Id")?;
            if ids.len() >= MAX_PARTS || !ids.insert(id.clone()) {
                return Err(broken());
            }
            let relation = required(tag, "Type")?;
            let (namespace, kind) = relation.rsplit_once('/').unwrap_or(("", &relation));
            if matches!(kind, "vbaProject" | "xlMacrosheet" | "xlIntlMacrosheet") {
                return Err(unsupported());
            }
            if !matches!(
                kind,
                "worksheet" | "chartsheet" | "styles" | "sharedStrings"
            ) {
                return Ok(());
            }
            if !matches!(
                namespace,
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                    | "http://purl.oclc.org/ooxml/officeDocument/relationships"
            ) {
                return Err(unsupported());
            }
            if attr(tag, "TargetMode")?.is_some_and(|mode| mode != "Internal") {
                return Err(unsupported());
            }
            let target = relationship_target(&required(tag, "Target")?)?;
            if !parts.contains_key(&target) || !targets.insert(target.clone()) {
                return Err(broken());
            }
            match kind {
                "worksheet" if target.starts_with("xl/worksheets/") => {
                    links.insert(id, Some(target));
                }
                "chartsheet" if target.starts_with("xl/chartsheets/") => {
                    links.insert(id, None);
                }
                "styles" if book.styles.is_none() => book.styles = Some(target),
                "sharedStrings" if book.strings.is_none() => book.strings = Some(target),
                _ => return Err(broken()),
            }
        }
        Ok(())
    })?;
    let mut names = HashSet::new();
    walk(
        parts.get("xl/workbook.xml").ok_or_else(broken)?,
        "workbook",
        |path, node| {
            if let ("/workbook/sheets/sheet", Node::Start(tag)) = (path, node) {
                let name = required(tag, "name")?;
                // Выбор по номеру. «Ёлка» и «Елка» могут быть разными листами книги.
                if name.len() > 1024 || !names.insert(name.clone()) {
                    return Err(broken());
                }
                // У листа диаграммы тоже есть имя и связь. В выбор источника
                // попадают только обычные листы, с их собственными путями.
                if let Some(target) = links.remove(&required(tag, "id")?).ok_or_else(broken)? {
                    book.sheets.push(name);
                    book.paths.push(target);
                }
            }
            Ok(())
        },
    )?;
    if book.sheets.is_empty() {
        return Err(broken());
    }
    Ok(book)
}

/// Управляющие знаки в строках Excel кодируются как _x000D_, буквальный
/// текст такого вида начинается с _x005F_. Повторного декодирования нет.
fn excel_text(text: String) -> Result<String> {
    if !text.contains("_x") {
        return Ok(text);
    }
    let mut rest = text.as_str();
    let mut result = String::with_capacity(text.len());
    while let Some(i) = rest.find("_x") {
        result.push_str(&rest[..i]);
        rest = &rest[i + 2..];
        if let Some(digits) = rest.get(..4)
            && rest.as_bytes().get(4) == Some(&b'_')
            && digits.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let code = u32::from_str_radix(digits, 16).map_err(|_| broken())?;
            result.push(
                char::from_u32(code)
                    .filter(|&c| c != '\0')
                    .ok_or_else(broken)?,
            );
            rest = &rest[5..];
        } else {
            result.push_str("_x");
        }
    }
    result.push_str(rest);
    Ok(result)
}

fn append(value: &mut String, text: &str) -> Result<()> {
    if value.len() + text.len() > MAX_TABLE_BYTES {
        return Err(table_too_large());
    }
    value.push_str(text);
    Ok(())
}

/// Общий словарь содержит также значения с остальных листов. Не копируем
/// и не включаем в размер выбранной таблицы неиспользуемые строки.
fn shared_strings(xml: &str, sheet: &str) -> Result<HashMap<u32, String>> {
    let mut used = HashSet::new();
    let mut shared = false;
    let mut value = String::new();
    walk(sheet, "worksheet", |path, node| {
        match (path, node) {
            ("/worksheet/sheetData/row/c", Node::Start(tag)) => {
                shared = attr(tag, "t")?.as_deref() == Some("s");
                value.clear();
            }
            ("/worksheet/sheetData/row/c/f", Node::Start(_)) => shared = false,
            ("/worksheet/sheetData/row/c/v", Node::Text(text)) if shared => {
                append(&mut value, text)?;
            }
            ("/worksheet/sheetData/row/c", Node::End) if shared && !value.is_empty() => {
                used.insert(parse_index(value.trim())?);
                if used.len() > MAX_CELLS {
                    return Err(too_many_cells());
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    let mut strings = HashMap::new();
    let mut index = 0;
    let mut bytes = 0;
    value.clear();
    walk(xml, "sst", |path, node| {
        match (path, node) {
            ("/sst/si/t" | "/sst/si/r/t", Node::Text(text)) if used.contains(&index) => {
                append(&mut value, text)?;
            }
            ("/sst/si", Node::End) => {
                if used.contains(&index) {
                    let text = excel_text(std::mem::take(&mut value))?;
                    bytes += text.len();
                    if bytes > MAX_TABLE_BYTES {
                        return Err(table_too_large());
                    }
                    strings.insert(index, text);
                }
                index += 1;
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(strings)
}

enum Format {
    Number,
    Currency(String),
    Unsupported,
}

#[derive(Default)]
struct Styles {
    custom: HashMap<u32, Format>,
    cells: Vec<u32>,
}

fn parse_index(text: &str) -> Result<u32> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(broken());
    }
    text.parse().map_err(|_| broken())
}

impl Styles {
    fn read(xml: &str) -> Result<Self> {
        let mut styles = Styles::default();
        walk(xml, "styleSheet", |path, node| {
            match (path, node) {
                ("/styleSheet/numFmts/numFmt", Node::Start(tag)) => {
                    let id = parse_index(&required(tag, "numFmtId")?)?;
                    let code = required(tag, "formatCode")?;
                    if code.len() > 4096
                        || styles.custom.len() >= MAX_STYLES
                        || styles.custom.insert(id, custom_format(&code)).is_some()
                    {
                        return Err(broken());
                    }
                }
                ("/styleSheet/cellXfs/xf", Node::Start(tag)) => {
                    if styles.cells.len() >= MAX_STYLES {
                        return Err(unsupported());
                    }
                    let id = attr(tag, "numFmtId")?
                        .as_deref()
                        .map(parse_index)
                        .transpose()?
                        .unwrap_or(0);
                    styles.cells.push(id);
                }
                _ => {}
            }
            Ok(())
        })?;
        Ok(styles)
    }

    fn get(&self, style: u32) -> &Format {
        let Some(&id) = self.cells.get(style as usize) else {
            return if style == 0 {
                &Format::Number
            } else {
                &Format::Unsupported
            };
        };
        self.custom.get(&id).unwrap_or(match id {
            // Даты, время, проценты и локализованные форматы валюты
            // нельзя молча принимать за число в валюте мастерской.
            0..=4 | 11..=13 | 37..=41 | 43 | 48 | 49 => &Format::Number,
            _ => &Format::Unsupported,
        })
    }
}

/// Числовые маски могут включать литералы, символы валюты и код локали.
/// Даты, проценты и разные обозначения в одной маске требуют исправления.
fn custom_format(code: &str) -> Format {
    let mut symbol = String::new();
    let mut literal = String::new();
    let mut has_digit = false;
    let mut pending_comma = false;
    let mut chars = code.chars().chain([';']).peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '0' | '#' | '?' => {
                has_digit = true;
                pending_comma = false;
            }
            // Без следующего разряда до точки или конца секции Excel делит число на 1000.
            ',' if has_digit => pending_comma = true,
            '.' | ';' if pending_comma => return Format::Unsupported,
            ';' => {
                has_digit = false;
                let value = literal.trim();
                if !value.is_empty() && value != "-" {
                    if !symbol.is_empty() && symbol != value {
                        return Format::Unsupported;
                    }
                    symbol = value.to_owned();
                }
                literal.clear();
            }
            '_' | '*' => {
                chars.next();
            }
            '\\' => {
                if let Some(c) = chars.next() {
                    literal.push(c);
                }
            }
            '"' => {
                literal.extend(chars.by_ref().take_while(|&c| c != '"'));
                if chars.peek().is_none() {
                    return Format::Unsupported;
                }
            }
            '[' => {
                let part: String = chars.by_ref().take_while(|&c| c != ']').collect();
                if chars.peek().is_none() {
                    return Format::Unsupported;
                }
                if let Some(currency) = part.strip_prefix('$') {
                    literal.push_str(currency.split('-').next().unwrap_or_default());
                } else if matches!(
                    normalize_search(&part).as_str(),
                    "h" | "hh" | "m" | "mm" | "s" | "ss"
                ) {
                    return Format::Unsupported;
                }
            }
            '%' | '‰' => return Format::Unsupported,
            'e' | 'E' if matches!(chars.peek(), Some('+' | '-')) => {}
            c if c.is_alphabetic() => {
                let mut word = String::from(c);
                while chars.peek().is_some_and(|ch| ch.is_alphabetic()) {
                    if let Some(letter) = chars.next() {
                        word.push(letter);
                    }
                }
                let lower = normalize_search(&word);
                if lower.chars().all(|ch| "ymdhs".contains(ch)) {
                    return Format::Unsupported;
                }
                if lower != "general" {
                    literal.push_str(&word);
                }
            }
            c if !c.is_whitespace() && !"0123456789#?.,@()-+/:".contains(c) => literal.push(c),
            _ => {}
        }
    }
    if symbol.is_empty() {
        Format::Number
    } else {
        Format::Currency(symbol)
    }
}

/// A1, B1, …, BL50001. Ограничиваем столбец до умножения на следующие 26.
fn address(text: &str) -> Result<(u32, u32)> {
    let mut column = 0;
    let mut n = 0;
    for ch in text.bytes().take_while(u8::is_ascii_uppercase) {
        column = column * 26 + u32::from(ch - b'A' + 1);
        if column > MAX_COLUMNS {
            return Err(too_many_columns());
        }
        n += 1;
    }
    if column == 0 {
        return Err(broken());
    }
    let row = parse_index(&text[n..])?;
    check_row(row)?;
    Ok((row, column - 1))
}

/// У формулы массива и таблицы данных собственный f есть только у верхней
/// левой ячейки. Так как строки идут по порядку, для каждого столбца
/// достаточно помнить последнюю строку с результатом, включая пропуски.
fn register_formula(
    tag: &BytesStart<'_>,
    row: u32,
    column: u32,
    ends: &mut [u32; MAX_COLUMNS as usize],
) -> Result<()> {
    let reference = match (attr(tag, "t")?.as_deref(), attr(tag, "ref")?) {
        (None | Some("normal" | "shared"), None) => return Ok(()),
        (Some("array" | "dataTable" | "shared"), Some(reference)) => reference,
        _ => return Err(broken()),
    };
    let (first, last) = reference
        .split_once(':')
        .unwrap_or((&reference, &reference));
    let (last_row, last_column) = address(last)?;
    if address(first)? != (row, column) || last_row < row || last_column < column {
        return Err(broken());
    }
    let covered = &mut ends[column as usize..=last_column as usize];
    if covered.iter().any(|&end| end >= row) {
        return Err(broken());
    }
    covered.fill(last_row);
    Ok(())
}

/// Проверка синтаксиса, без округления и без определения денежного поля.
fn is_number(value: &str) -> bool {
    let unsigned = value.strip_prefix(['+', '-']).unwrap_or(value);
    let mantissa = if let Some((base, exponent)) = unsigned.split_once(['e', 'E']) {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        if digits.is_empty() || !digits.bytes().all(|ch| ch.is_ascii_digit()) {
            return false;
        }
        base
    } else {
        unsigned
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    (!whole.is_empty() || !fraction.is_empty())
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|ch| ch.is_ascii_digit())
}

#[derive(Default)]
struct Cell {
    data_type: String,
    style: u32,
    value: Option<String>,
    inline: Option<String>,
    formula: Option<String>,
}

impl Cell {
    fn read(tag: &BytesStart<'_>, inherited_style: u32) -> Result<Self> {
        Ok(Self {
            data_type: attr(tag, "t")?.unwrap_or_default(),
            style: attr(tag, "s")?
                .as_deref()
                .map(parse_index)
                .transpose()?
                .unwrap_or(inherited_style),
            ..Default::default()
        })
    }

    fn write(
        self,
        rows: &mut Rows,
        row: u32,
        column: u32,
        strings: &HashMap<u32, String>,
        styles: &Styles,
    ) -> Result<()> {
        if let Some(formula) = self.formula {
            // В том числе общая формула без тела. Сохранённый ответ никогда не берём.
            return rows.push(row, column, Kind::Formula, &formula, None);
        }
        if self.inline.is_some() && (self.value.is_some() || self.data_type != "inlineStr") {
            return Err(broken());
        }
        let value = self.value.or(self.inline).unwrap_or_default();
        if value.is_empty() && self.data_type != "e" {
            return Ok(());
        }
        let (kind, currency) = match self.data_type.as_str() {
            "s" => {
                let index = parse_index(value.trim())?;
                let text = strings.get(&index).ok_or_else(broken)?;
                return rows.push(row, column, Kind::Text, text, None);
            }
            "inlineStr" | "str" => {
                return rows.push(row, column, Kind::Text, &excel_text(value)?, None);
            }
            "e" => (Kind::Error, None),
            "n" | "" if is_number(value.trim()) => match styles.get(self.style) {
                Format::Number => (Kind::Number, None),
                Format::Currency(symbol) => (Kind::Number, Some(symbol.as_str())),
                Format::Unsupported => (Kind::Unsupported, None),
            },
            _ => (Kind::Unsupported, None),
        };
        rows.push(row, column, kind, &value, currency)
    }
}

fn worksheet(
    xml: &str,
    strings: &HashMap<u32, String>,
    styles: &Styles,
    options: StockSourceOptions,
    sheets: Vec<String>,
) -> Result<StockSourceTable> {
    let mut rows = Rows::default();
    let mut data_seen = false;
    let mut row = 0;
    let mut implicit = false;
    let mut row_style = None;
    let mut column_styles = [0; MAX_COLUMNS as usize];
    let mut formula_ends = [0; MAX_COLUMNS as usize];
    let mut next_column = 0;
    let mut cell = Cell::default();
    walk(xml, "worksheet", |path, node| {
        match (path, node) {
            ("/worksheet/cols/col", Node::Start(tag)) => {
                if let Some(style) = attr(tag, "style")? {
                    let start = parse_index(&required(tag, "min")?)?;
                    let end = parse_index(&required(tag, "max")?)?;
                    if start == 0 || start > end || data_seen {
                        return Err(broken());
                    }
                    // Стиль на всю ширину листа не означает, что все эти столбцы заполнены.
                    if start <= MAX_COLUMNS {
                        column_styles[(start - 1) as usize..end.min(MAX_COLUMNS) as usize]
                            .fill(parse_index(&style)?);
                    }
                }
            }
            ("/worksheet/sheetData", Node::Start(_)) => {
                if data_seen {
                    return Err(broken());
                }
                data_seen = true;
            }
            ("/worksheet/sheetData/row", Node::Start(tag)) => {
                let index = attr(tag, "r")?.as_deref().map(parse_index).transpose()?;
                implicit = index.is_none();
                let next = index.unwrap_or(row + 1);
                check_row(next)?;
                if next <= row {
                    return Err(broken());
                }
                row = next;
                row_style = match attr(tag, "customFormat")?.as_deref() {
                    Some("false" | "0") => None,
                    _ => attr(tag, "s")?.as_deref().map(parse_index).transpose()?,
                };
                next_column = 0;
            }
            ("/worksheet/sheetData/row/c", Node::Start(tag)) => {
                if let Some(reference) = attr(tag, "r")? {
                    let (r, c) = address(&reference)?;
                    if implicit && next_column == 0 && r >= row {
                        row = r;
                    }
                    if r != row || c < next_column {
                        return Err(broken());
                    }
                    next_column = c;
                }
                if next_column >= MAX_COLUMNS {
                    return Err(too_many_columns());
                }
                cell = Cell::read(
                    tag,
                    row_style.unwrap_or(column_styles[next_column as usize]),
                )?;
                next_column += 1;
            }
            ("/worksheet/sheetData/row/c/f", Node::Start(tag)) if cell.formula.is_none() => {
                register_formula(tag, row, next_column - 1, &mut formula_ends)?;
                cell.formula = Some("=".into())
            }
            ("/worksheet/sheetData/row/c/f", Node::Text(text)) => {
                append(cell.formula.as_mut().ok_or_else(broken)?, text)?
            }
            ("/worksheet/sheetData/row/c/v", Node::Start(_)) if cell.value.is_none() => {
                cell.value = Some(String::new())
            }
            ("/worksheet/sheetData/row/c/v", Node::Text(text)) => {
                append(cell.value.as_mut().ok_or_else(broken)?, text)?
            }
            ("/worksheet/sheetData/row/c/is", Node::Start(_)) if cell.inline.is_none() => {
                cell.inline = Some(String::new())
            }
            (
                "/worksheet/sheetData/row/c/is/t" | "/worksheet/sheetData/row/c/is/r/t",
                Node::Text(text),
            ) => {
                append(cell.inline.as_mut().ok_or_else(broken)?, text)?;
            }
            ("/worksheet/sheetData/row/c", Node::End) => {
                let column = next_column - 1;
                if cell.formula.is_none() && formula_ends[column as usize] >= row {
                    cell.formula = Some("=".into());
                }
                std::mem::take(&mut cell).write(&mut rows, row, column, strings, styles)?;
            }
            (_, Node::Start(tag))
                if path.starts_with("/worksheet/sheetData/")
                    && matches!(
                        tag.local_name().into_inner(),
                        "c" | "row" | "f" | "v" | "is"
                    ) =>
            {
                return Err(broken());
            }
            _ => {}
        }
        Ok(())
    })?;
    if !data_seen {
        return Err(broken());
    }
    rows.finish(options, sheets, row)
}

pub(super) fn read(options: StockSourceOptions, bytes: &[u8]) -> Result<StockSourceTable> {
    let mut parts = unpack(bytes)?;
    let book = workbook(&parts)?;
    if options.sheets_only == Some(true) {
        let options = StockSourceOptions {
            format: StockSourceFormat::Xlsx,
            sheets_only: Some(true),
            ..Default::default()
        };
        return Rows::default().finish(options, book.sheets, 0);
    }
    let index = options.sheet.unwrap_or(0);
    let path = book
        .paths
        .get(index as usize)
        .ok_or_else(|| invalid("sheet", "out_of_range", "Выберите существующий лист книги"))?;
    let sheet = parts.remove(path).ok_or_else(broken)?;
    let styles = parts.remove(book.styles.as_deref().unwrap_or("xl/styles.xml"));
    let strings = parts.remove(book.strings.as_deref().unwrap_or("xl/sharedStrings.xml"));
    drop(parts);
    let styles = styles
        .map(|s| Styles::read(&s))
        .transpose()?
        .unwrap_or_default();
    let strings = strings
        .map(|s| shared_strings(&s, &sheet))
        .transpose()?
        .unwrap_or_default();
    let options = StockSourceOptions {
        format: StockSourceFormat::Xlsx,
        sheet: Some(index),
        ..Default::default()
    };
    worksheet(&sheet, &strings, &styles, options, book.sheets)
}
