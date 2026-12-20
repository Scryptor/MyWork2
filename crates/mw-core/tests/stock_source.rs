//! Источник читается отдельно от сопоставления столбцов и не создаёт позиции.
#![allow(clippy::unwrap_used)]
mod common;

use std::io::{Cursor, Write};

use calamine::{Reader, Xlsx};
use common::{actor_with, admin, assert_validation, cores};
use mw_core::{
    Core, CoreError, StockSourceCellKind as Kind, StockSourceDelimiter as Delimiter,
    StockSourceEncoding as Encoding, StockSourceFormat as Format, StockSourceOptions,
    StockSourceTable,
};
use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};
use rust_xlsxwriter::{Chart, ChartType, Formula, Workbook};
use serde_json::json;
use zip::{ZipWriter, write::SimpleFileOptions};

const MIB: usize = 1024 * 1024;

fn options(format: Format) -> StockSourceOptions {
    StockSourceOptions {
        format,
        ..Default::default()
    }
}

async fn read(
    core: &Core,
    format: Format,
    data: impl Into<Vec<u8>>,
) -> Result<StockSourceTable, CoreError> {
    core.read_stock_source(&admin(), options(format), data.into())
        .await
}

#[test]
fn source_parameters_are_strict() {
    for invalid in [
        json!({}),
        json!({"format":"xls"}),
        json!({"format":"paste","file_name":"лишнее"}),
        json!({"format":"csv","delimiter":"space"}),
        json!({"format":"xlsx","sheet":-1}),
    ] {
        assert!(serde_json::from_value::<StockSourceOptions>(invalid).is_err());
    }
    let csv = json!({"format":"csv","delimiter":"semicolon","encoding":"windows1251"});
    let parsed: StockSourceOptions = serde_json::from_value(csv.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), csv);
}

#[tokio::test]
async fn source_requires_view_and_either_write_permission() -> Result<(), CoreError> {
    for t in cores().await {
        let opts = options(Format::Paste);
        for (permissions, missing) in [
            (vec![StockView], StockCreate),
            (vec![StockCreate, StockEdit], StockView),
        ] {
            let denied = t
                .core
                .read_stock_source(&actor_with(&permissions), opts, vec![0; 8 * MIB + 1])
                .await;
            assert!(matches!(denied, Err(CoreError::Forbidden(p)) if p == missing));
        }
        for p in [StockCreate, StockEdit] {
            t.core
                .read_stock_source(&actor_with(&[StockView, p]), opts, b"x".to_vec())
                .await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn paste_keeps_first_line_and_commas() -> Result<(), CoreError> {
    for t in cores().await {
        let table = read(
            &t.core,
            Format::Paste,
            " Модуль, белый \t\t0012\r\n\r\n\"Крышка\r\nзадняя\"\t6.5\"\r\n",
        )
        .await?;
        assert_eq!(
            serde_json::to_value(table).unwrap(),
            json!({
                "sheets": [],
                "empty_rows": 1,
                "options": {"format":"paste","encoding":"utf8","delimiter":"tab"},
                "rows":[
                    {"source_row":1,"cells":[
                        {"column":0,"text":" Модуль, белый ","kind":"text"},
                        {"column":2,"text":"0012","kind":"text"}
                    ]},
                    {"source_row":3,"cells":[
                        {"column":0,"text":"Крышка\r\nзадняя","kind":"text"},
                        {"column":1,"text":"6.5\"","kind":"text"}
                    ]}
                ]
            })
        );
        let trailing = read(&t.core, Format::Paste, "A\r\n\t\r\n\r\n").await?;
        assert_eq!(trailing.empty_rows, 2);
        assert_eq!(trailing.rows.len(), 1);
        assert_validation(
            read(&t.core, Format::Paste, [0xff]).await,
            &[("encoding", "invalid")],
        );
        assert_validation(
            read(&t.core, Format::Paste, "\"не закрыто").await,
            &[("source", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn csv_quotes_bom_and_cp1251() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let table = read(
            c,
            Format::Csv,
            "\u{feff}Товар;Цена\r\n\"Шлейф \"\"А\"\"; белый\r\nмалый\";1,005\r\nПлата;200",
        )
        .await?;
        assert_eq!(table.options.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(table.options.encoding, Some(Encoding::Utf8));
        assert_eq!(table.rows[0].cells[0].text, "Товар");
        assert_eq!(table.rows[1].cells[0].text, "Шлейф \"А\"; белый\r\nмалый");
        assert_eq!(table.rows[1].cells[1].text, "1,005");
        assert_eq!(table.rows[2].source_row, 3);
        for (text, delimiter) in [
            ("Товар,Код\nМодуль,0012", Delimiter::Comma),
            ("Товар\tКод\nМодуль\t0012", Delimiter::Tab),
        ] {
            let table = read(c, Format::Csv, text).await?;
            assert_eq!(table.options.delimiter, Some(delimiter));
            assert_eq!(table.rows[1].cells[1].text, "0012");
        }

        let ambiguous = "A;B,C\nD;E,F";
        assert_validation(
            read(c, Format::Csv, ambiguous).await,
            &[("delimiter", "required")],
        );
        let mut opts = options(Format::Csv);
        opts.delimiter = Some(Delimiter::Semicolon);
        let table = c
            .read_stock_source(&admin(), opts, ambiguous.into())
            .await?;
        assert_eq!(table.rows[0].cells[1].text, "B,C");

        let price = b"\xcf\xeb\xe0\xf2\xe0;0012\r\n".to_vec();
        assert_validation(
            read(c, Format::Csv, price.clone()).await,
            &[("encoding", "invalid")],
        );
        opts.encoding = Some(Encoding::Windows1251);
        let table = c.read_stock_source(&admin(), opts, price).await?;
        assert_eq!(table.rows[0].cells[0].text, "Плата");
        assert_eq!(table.options.encoding, Some(Encoding::Windows1251));
        assert_validation(
            c.read_stock_source(&admin(), opts, vec![0x98]).await,
            &[("encoding", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn quoted_single_column_csv_keeps_delimiters_in_names() -> Result<(), CoreError> {
    for t in cores().await {
        let table = read(
            &t.core,
            Format::Csv,
            "\"Шлейф, оригинал\"\n\"Плата; белая\"",
        )
        .await?;
        assert_eq!(table.rows[0].cells[0].text, "Шлейф, оригинал");
        assert_eq!(table.rows[1].cells[0].text, "Плата; белая");
    }
    Ok(())
}

#[tokio::test]
async fn csv_late_delimiter_requires_a_choice() -> Result<(), CoreError> {
    let first = "Модуль\n".repeat(16);
    for t in cores().await {
        for (delimiter, separator) in [
            (Delimiter::Tab, "\t"),
            (Delimiter::Comma, ","),
            (Delimiter::Semicolon, ";"),
        ] {
            let text = format!("{first}Экран{separator}0012");
            assert_validation(
                read(&t.core, Format::Csv, text.clone()).await,
                &[("delimiter", "required")],
            );
            let mut opts = options(Format::Csv);
            opts.delimiter = Some(delimiter);
            let table = t
                .core
                .read_stock_source(&admin(), opts, text.into_bytes())
                .await?;
            assert_eq!(table.rows[16].cells[1].text, "0012");
        }
        let quoted = read(&t.core, Format::Csv, format!("{first}\"Экран, белый\"")).await?;
        assert_eq!(quoted.rows[16].cells[0].text, "Экран, белый");
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_reads_selected_sheet() -> Result<(), CoreError> {
    let mut workbook = Workbook::new();
    workbook
        .add_worksheet()
        .set_name("Старая")
        .unwrap()
        .write_string(0, 0, "Не брать")
        .unwrap();
    let sheet = workbook.add_worksheet().set_name("Платы & АКБ").unwrap();
    sheet.write_string(2, 0, "  Ёмкость & цвет <1>  ").unwrap();
    sheet.write_string(2, 2, "0012").unwrap();
    sheet.write_number(3, 1, 12).unwrap();
    sheet
        .write_formula(3, 3, Formula::new("1+1").set_result("777"))
        .unwrap();
    let bytes = workbook.save_to_buffer().unwrap();
    let mut reference = Xlsx::new(Cursor::new(&bytes)).unwrap();
    let range = reference.worksheet_range("Платы & АКБ").unwrap();
    for t in cores().await {
        let mut opts = options(Format::Xlsx);
        let first = t
            .core
            .read_stock_source(&admin(), opts, bytes.clone())
            .await?;
        assert_eq!(first.options.sheet, Some(0));
        assert_eq!(first.rows[0].cells[0].text, "Не брать");
        opts.sheet = Some(1);
        let table = t
            .core
            .read_stock_source(&admin(), opts, bytes.clone())
            .await?;
        assert_eq!(table.sheets, reference.sheet_names());
        assert_eq!(table.options, opts);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].source_row, 3);
        assert_eq!(table.rows[0].cells[0].text, range[(0, 0)].to_string());
        assert_eq!(table.rows[0].cells[0].text, "  Ёмкость & цвет <1>  ");
        assert_eq!(table.rows[0].cells[1].column, 2);
        assert_eq!(table.rows[0].cells[1].text, "0012");
        assert_eq!(table.rows[0].cells[1].kind, Kind::Text);
        assert_eq!(table.rows[1].cells[0].kind, Kind::Number);
        assert_eq!(table.rows[1].cells[0].text, "12");
        assert_eq!(table.rows[1].cells[1].kind, Kind::Formula);
        assert_eq!(table.rows[1].cells[1].text, "=1+1");
        opts.sheet = Some(2);
        assert_validation(
            t.core
                .read_stock_source(&admin(), opts, bytes.clone())
                .await,
            &[("sheet", "out_of_range")],
        );
    }
    Ok(())
}

const BOOK: &str = r#"<workbook xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Склад" r:id="id1"/></sheets></workbook>"#;
const REL: &str = r#"<Relationship Id="id1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/price.xml"/>"#;
const SHEET: &str = r#"<worksheet><sheetData><row><c><v>1</v></c></row></sheetData></worksheet>"#;

fn archive(relationships: &str, sheet: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    archive_book(BOOK, relationships, sheet, extra)
}

fn archive_book(book: &str, relationships: &str, sheet: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let rels = format!("<Relationships>{relationships}</Relationships>");
    for &(name, text) in [
        ("xl/workbook.xml", book),
        ("xl/_rels/workbook.xml.rels", rels.as_str()),
        ("xl/worksheets/price.xml", sheet),
    ]
    .iter()
    .chain(extra)
    {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn xlsx_skips_chartsheets_and_preserves_worksheet_indices() -> Result<(), CoreError> {
    let mut workbook = Workbook::new();
    workbook.add_worksheet().write_number(0, 0, 123).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Sheet1!$A$1:$A$1");
    workbook
        .add_chartsheet()
        .insert_chart(0, 0, &chart)
        .unwrap();
    workbook
        .add_worksheet()
        .set_name("Прайс")
        .unwrap()
        .write_string(0, 0, "Экран")
        .unwrap();
    let bytes = workbook.save_to_buffer().unwrap();
    let book = BOOK.replace(
        "<sheets>",
        r#"<sheets><sheet name="Диаграмма" r:id="id2"/>"#,
    );
    let chart_link = r#"<Relationship Id="id2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="/xl/chartsheets/plot.xml"/>"#;
    let chart_book = |link: &str| {
        archive_book(
            &book,
            &format!("{link}{REL}"),
            SHEET,
            &[("xl/chartsheets/plot.xml", "<chartsheet/>")],
        )
    };
    for t in cores().await {
        let mut opts = options(Format::Xlsx);
        opts.sheet = Some(1);
        let table = t
            .core
            .read_stock_source(&admin(), opts, bytes.clone())
            .await?;
        assert_eq!(table.sheets, ["Sheet1", "Прайс"]);
        assert_eq!(table.options.sheet, Some(1));
        assert_eq!(table.rows[0].cells[0].text, "Экран");
        let table = read(&t.core, Format::Xlsx, chart_book(chart_link)).await?;
        assert_eq!(table.sheets, ["Склад"]);
        for link in [
            chart_link.replace("/relationships/chartsheet", "/relationships/unknown"),
            chart_link.replace(
                "/relationships/chartsheet",
                "/relationships/other/chartsheet",
            ),
            chart_link.replace("Target=", r#"TargetMode="External" Target="#),
            chart_link.replace("/xl/chartsheets/plot.xml", "/xl/worksheets/price.xml"),
            chart_link.replace("/xl/chartsheets/plot.xml", "/xl/chartsheets/missing.xml"),
        ] {
            assert!(matches!(
                read(&t.core, Format::Xlsx, chart_book(&link)).await,
                Err(CoreError::Validation(_))
            ));
        }
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_formula_ranges_never_read_cached_values() -> Result<(), CoreError> {
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.write_array_formula(0, 1, 1, 2, "=A1:A2*10").unwrap();
    sheet.write_number(2, 1, 50).unwrap();
    let bytes = workbook.save_to_buffer().unwrap();
    let data_table = r#"<worksheet><sheetData>
        <row><c r="B1"><f t="dataTable" ref="B1:BL50001"/><v>42</v></c><c r="C1"><v>7</v></c></row>
        <row r="50001"><c r="A50001"><v>13</v></c><c r="BL50001" t="str"><v>Значение</v></c></row>
        </sheetData></worksheet>"#;
    for t in cores().await {
        let table = read(&t.core, Format::Xlsx, bytes.clone()).await?;
        for row in &table.rows[..2] {
            assert_eq!(row.cells.len(), 2);
            for cell in &row.cells {
                assert_eq!(cell.kind, Kind::Formula);
                assert!(cell.text.starts_with('='));
            }
        }
        assert_eq!(table.rows[2].cells[0].kind, Kind::Number);
        let table = read(&t.core, Format::Xlsx, archive(REL, data_table, &[])).await?;
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.empty_rows, 49_999);
        assert_eq!(table.rows[0].cells.len(), 2);
        assert_eq!(table.rows[1].cells.len(), 2);
        assert_eq!(table.rows[1].cells[0].kind, Kind::Number);
        for cell in table.rows[0].cells.iter().chain(&table.rows[1].cells[1..]) {
            assert_eq!(cell.kind, Kind::Formula);
            assert_eq!(cell.text, "=");
        }
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_formula_ranges_reject_bad_or_unknown_references() {
    for t in cores().await {
        for formula in [
            r#"<f t="array"/>"#,
            r#"<f t="dataTable" ref="A1:B5"/>"#,
            r#"<f t="array" ref="B1:A2"/>"#,
            r#"<f t="array" ref="B1:B0"/>"#,
            r#"<f t="array" ref="B1:B2:C2"/>"#,
            r#"<f t="array" ref="B1:BM1"/>"#,
            r#"<f t="array" ref="B1:B50002"/>"#,
            r#"<f t="unknown" ref="B1:B2"/>"#,
        ] {
            let sheet = format!(
                r#"<worksheet><sheetData><row><c r="B1">{formula}<v>0</v></c></row></sheetData></worksheet>"#
            );
            assert!(
                matches!(
                    read(&t.core, Format::Xlsx, archive(REL, &sheet, &[])).await,
                    Err(CoreError::Validation(_))
                ),
                "{formula}"
            );
        }
    }
}

#[tokio::test]
async fn scaled_number_formats_need_review() -> Result<(), CoreError> {
    let masks = [
        ("#,##0,", Kind::Unsupported),
        ("0.0,,", Kind::Unsupported),
        ("0,\" тыс\"", Kind::Unsupported),
        ("0,.0", Kind::Unsupported),
        ("#,##0.00", Kind::Number),
        ("#,##0 ;(#,##0)", Kind::Number),
    ];
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    for (column, (mask, _)) in masks.iter().enumerate() {
        let style = rust_xlsxwriter::Format::new().set_num_format(*mask);
        sheet
            .write_number_with_format(0, column as u16, 1_500_000, &style)
            .unwrap();
    }
    let bytes = workbook.save_to_buffer().unwrap();
    for t in cores().await {
        let table = read(&t.core, Format::Xlsx, bytes.clone()).await?;
        let cells = &table.rows[0].cells;
        assert_eq!(cells.len(), masks.len());
        for (cell, (mask, expected)) in cells.iter().zip(&masks) {
            assert_eq!(cell.kind, *expected, "маска {mask}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn typed_cells_keep_exact_text() -> Result<(), CoreError> {
    let styles = r##"<styleSheet><numFmts>
        <numFmt numFmtId="164" formatCode="yyyy-mm-dd"/>
        <numFmt numFmtId="165" formatCode="#,##0.00 [$€-407]"/>
        <numFmt numFmtId="166" formatCode="0.00 &quot;руб.&quot;"/>
        <numFmt numFmtId="167" formatCode="&quot;USD&quot;0.00"/>
        </numFmts><cellXfs>
        <xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/>
        <xf numFmtId="166"/><xf numFmtId="167"/><xf numFmtId="10"/>
        </cellXfs></styleSheet>"##;
    let sheet = r#"<worksheet><dimension ref="A1:XFD1048576"/><sheetData>
        <row r="5">
        <c r="A5" t="inlineStr"><is><r><t xml:space="preserve"> A&#x42; </t></r><r><t>&amp; В</t></r><rPh><t>не брать</t></rPh></is></c>
        <c/><c t="n"><v>1.005</v></c><c><v>12345678901234567890.10</v></c>
        <c t="e"><v>#DIV/0!</v></c><c t="b"><v>1</v></c><c t="d"><v>2026-12-19</v></c>
        <c s="1"><v>45678</v></c><c s="2"><v>45678</v></c>
        <c s="3"><v>1.00</v></c><c s="4"><v>2</v></c><c s="5"><v>3</v></c>
        <c s="6"><v>0.99</v></c><c t="str"><f t="shared" si="0"/><v>42</v></c>
        </row></sheetData></worksheet>"#;
    for t in cores().await {
        let table = read(
            &t.core,
            Format::Xlsx,
            archive(REL, sheet, &[("xl/styles.xml", styles)]),
        )
        .await?;
        assert_eq!(table.rows[0].source_row, 5);
        let cells = &table.rows[0].cells;
        assert_eq!(cells.len(), 13);
        assert_eq!(cells[0].text, " AB & В");
        assert_eq!(cells[1].column, 2);
        assert_eq!(cells[1].text, "1.005");
        assert_eq!(cells[2].text, "12345678901234567890.10");
        assert_eq!(cells[3].kind, Kind::Error);
        assert_eq!(cells[3].text, "#DIV/0!");
        assert!(
            cells[4..8]
                .iter()
                .all(|cell| cell.kind == Kind::Unsupported)
        );
        assert_eq!(cells[8].text, "1.00");
        for (cell, code) in cells[8..11].iter().zip(["€", "руб.", "USD"]) {
            assert_eq!(cell.kind, Kind::Number);
            assert_eq!(cell.currency.as_deref(), Some(code));
        }
        assert_eq!(cells[11].kind, Kind::Unsupported);
        assert_eq!(cells[12].kind, Kind::Formula);
        assert_ne!(cells[12].text, "42");
    }
    Ok(())
}

#[tokio::test]
async fn rich_shared_strings_and_formatted_numbers_are_unambiguous() -> Result<(), CoreError> {
    let strings = r#"<sst count="1000000000"><si><r><t>строка_x000D_</t></r><r><t>_x005F_x1234_</t></r></si></sst>"#;
    let styles = r#"<styleSheet><numFmts>
        <numFmt numFmtId="165" formatCode="[$-409]0.00"/>
        <numFmt numFmtId="166" formatCode="0.00\ ₽;[Red]0.00\ ₽"/>
        <numFmt numFmtId="167" formatCode="0.00 [$€-407];0.00 [$$-409]"/>
        <numFmt numFmtId="168" formatCode="[h]:mm"/>
        </numFmts><cellXfs><xf/><xf numFmtId="165"/><xf numFmtId="166"/>
        <xf numFmtId="167"/><xf numFmtId="168"/></cellXfs></styleSheet>"#;
    let sheet = r#"<worksheet><sheetData><row>
        <c t="s"><v>0</v></c><c s="1"><v>4</v></c><c s="2"><v>0</v></c>
        <c s="3"><v>2</v></c><c s="4"><v>3</v></c><c><v>не число</v></c>
        </row></sheetData></worksheet>"#;
    for t in cores().await {
        let table = read(
            &t.core,
            Format::Xlsx,
            archive(
                REL,
                sheet,
                &[("xl/sharedStrings.xml", strings), ("xl/styles.xml", styles)],
            ),
        )
        .await?;
        let cells = &table.rows[0].cells;
        assert_eq!(cells[0].text, "строка\r_x1234_");
        assert_eq!((cells[1].kind, &cells[1].currency), (Kind::Number, &None));
        assert_eq!(cells[2].currency.as_deref(), Some("₽"));
        assert!(cells[3..].iter().all(|cell| cell.kind == Kind::Unsupported));
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_uses_inherited_styles_and_ignores_non_cell_formulas() -> Result<(), CoreError> {
    let styles = r#"<styleSheet><numFmts>
        <numFmt numFmtId="164" formatCode="[$₸-43F]0.00"/>
        <numFmt numFmtId="165" formatCode="0.00 &quot;EUR"/>
        </numFmts><cellXfs><xf/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>"#;
    let sheet = r#"<worksheet><cols><col min="1" max="16384" style="1"/></cols><sheetData>
        <row><c><v>45555</v></c><c s="0"><v>2</v></c></row>
        <row s="2" customFormat="1"><c><v>3</v></c><c s="3"><v>4</v></c></row>
        </sheetData><extLst><ext><xm:f xmlns:xm="urn:test">A1</xm:f></ext></extLst></worksheet>"#;
    for t in cores().await {
        let table = read(
            &t.core,
            Format::Xlsx,
            archive(REL, sheet, &[("xl/styles.xml", styles)]),
        )
        .await?;
        assert_eq!(table.rows[0].cells[0].kind, Kind::Unsupported);
        assert_eq!(table.rows[0].cells[1].kind, Kind::Number);
        assert_eq!(table.rows[1].cells[0].currency.as_deref(), Some("₸"));
        assert_eq!(table.rows[1].cells[1].kind, Kind::Unsupported);
    }
    Ok(())
}

#[tokio::test]
async fn rejects_broken_or_unsafe_workbooks_without_echoing_contents() {
    let deep = SHEET.replace(
        "</worksheet>",
        &format!("{}{}</worksheet>", "<a>".repeat(128), "</a>".repeat(128)),
    );
    let unsafe_inputs = [
        b"private".to_vec(),
        archive(REL, "<worksheet><sheetData>private", &[]),
        archive(REL, &format!("<!DOCTYPE worksheet>{SHEET}"), &[]),
        archive(REL, &deep, &[]),
        archive(REL, SHEET, &[("xl/vbaProject.bin", "private")]),
        archive(
            REL,
            SHEET,
            &[(
                "[Content_Types].xml",
                r#"<Types><Override ContentType="application/vnd.ms-excel.sheet.macroEnabled.main+xml"/></Types>"#,
            )],
        ),
        archive(&REL.repeat(2), SHEET, &[]),
        archive(
            &REL.replace("Target=", r#"TargetMode="External" Target="#),
            SHEET,
            &[],
        ),
        archive(&REL.replace("/xl/", "https://private/"), SHEET, &[]),
        archive(&REL.replace("/xl/", "../xl/"), SHEET, &[]),
        archive(
            REL,
            r#"<worksheet><sheetData><row r="3"><c r="A2"/></row></sheetData></worksheet>"#,
            &[],
        ),
        archive(
            REL,
            r#"<worksheet><sheetData><row><c r="A1"/><c r="A1"/></row></sheetData></worksheet>"#,
            &[],
        ),
    ];
    for t in cores().await {
        for data in &unsafe_inputs {
            let error = read(&t.core, Format::Xlsx, data.clone()).await.unwrap_err();
            assert!(matches!(error, CoreError::Validation(_)));
            assert!(!format!("{error:?}").contains("private"));
        }
    }
}

#[tokio::test]
async fn source_limits() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        assert_validation(
            read(c, Format::Paste, vec![b'x'; 8 * MIB + 1]).await,
            &[("source", "too_large")],
        );
        assert_eq!(
            read(c, Format::Paste, vec![b'x'; 8 * MIB]).await?.rows[0].cells[0]
                .text
                .len(),
            8 * MIB
        );
        assert_validation(
            read(c, Format::Paste, "x\n".repeat(50_002)).await,
            &[("source", "too_many_rows")],
        );
        assert_validation(
            read(c, Format::Paste, "\t".repeat(64)).await,
            &[("source", "too_many_columns")],
        );
        let table = read(c, Format::Paste, "x\tx\tx\tx\tx\tx\n".repeat(50_000)).await?;
        assert_eq!(table.rows.len(), 50_000);
        assert!(serde_json::to_vec(&table).unwrap().len() < 16 * MIB);
        drop(table);
        let over = "x\tx\tx\tx\tx\tx\n".repeat(50_000) + "x";
        assert_validation(
            read(c, Format::Paste, over).await,
            &[("source", "too_many_cells")],
        );
        let sparse = |row: u32, col: &str| {
            archive(
                REL,
                &format!(
                    r#"<worksheet><sheetData><row r="{row}"><c r="{col}{row}"><v>1</v></c></row></sheetData></worksheet>"#
                ),
                &[],
            )
        };
        let table = read(c, Format::Xlsx, sparse(50_001, "BL")).await?;
        assert_eq!(table.empty_rows, 50_000);
        assert_eq!(table.rows[0].source_row, 50_001);
        assert_eq!(table.rows[0].cells[0].column, 63);
        assert_validation(
            read(c, Format::Xlsx, sparse(50_002, "A")).await,
            &[("source", "too_many_rows")],
        );
        assert_validation(
            read(c, Format::Xlsx, sparse(1, "BM")).await,
            &[("source", "too_many_columns")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn counts_unpacked_bytes_and_expanded_shared_strings() -> Result<(), CoreError> {
    let overhead = BOOK.len() + REL.len() + "<Relationships></Relationships>".len() + SHEET.len();
    let padding = " ".repeat(32 * MIB + 1 - overhead);
    let full = archive(REL, SHEET, &[("padding.bin", &padding[1..])]);
    let over = archive(REL, SHEET, &[("padding.bin", &padding)]);
    let sheet = format!(
        r#"<worksheet><sheetData>{}</sheetData></worksheet>"#,
        r#"<row><c t="s"><v>0</v></c></row>"#.repeat(1024)
    );
    let shared = format!("<sst><si><t>{}</t></si></sst>", "А".repeat(8192));
    let expanded = archive(REL, &sheet, &[("xl/sharedStrings.xml", &shared)]);
    for t in cores().await {
        read(&t.core, Format::Xlsx, full.clone()).await?;
        assert_validation(
            read(&t.core, Format::Xlsx, over.clone()).await,
            &[("source", "unpacked_too_large")],
        );
        assert_validation(
            read(&t.core, Format::Xlsx, expanded.clone()).await,
            &[("source", "table_too_large")],
        );

        // Проверяем именно размер JSON вместе с экранированием и обёрткой.
        let sample = read(&t.core, Format::Paste, "x").await?;
        let overhead = serde_json::to_vec(&sample).unwrap().len() - 1;
        let available = 16 * MIB - overhead;
        let exact = "\\".repeat(available / 2) + &"x".repeat(available % 2);
        assert_eq!(
            serde_json::to_vec(&read(&t.core, Format::Paste, exact.clone()).await?)
                .unwrap()
                .len(),
            16 * MIB
        );
        assert_validation(
            read(&t.core, Format::Paste, exact + "x").await,
            &[("source", "table_too_large")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_can_discover_sheets_before_reading_an_oversized_first_sheet() -> Result<(), CoreError>
{
    let mut workbook = Workbook::new();
    workbook
        .add_worksheet()
        .set_name("Старая")
        .unwrap()
        .write_string(0, 64, "Лишняя")
        .unwrap();
    workbook
        .add_worksheet()
        .set_name("Прайс")
        .unwrap()
        .write_string(0, 0, "Плата")
        .unwrap();
    let bytes = workbook.save_to_buffer().unwrap();
    for t in cores().await {
        let discovery = json!({"format":"xlsx","sheets_only":true});
        let opts: StockSourceOptions = serde_json::from_value(discovery.clone()).unwrap();
        let table = t
            .core
            .read_stock_source(&admin(), opts, bytes.clone())
            .await?;
        assert_eq!(
            serde_json::to_value(table).unwrap(),
            json!({
                "sheets":["Старая","Прайс"],"options":discovery,"empty_rows":0,"rows":[]
            })
        );
        assert_validation(
            read(&t.core, Format::Xlsx, bytes.clone()).await,
            &[("source", "too_many_columns")],
        );
        let opts = StockSourceOptions {
            sheet: Some(1),
            ..options(Format::Xlsx)
        };
        let table = t
            .core
            .read_stock_source(&admin(), opts, bytes.clone())
            .await?;
        assert_eq!(table.rows[0].cells[0].text, "Плата");
        let invalid = serde_json::from_value(json!({"format":"csv","sheets_only":true})).unwrap();
        assert_validation(
            t.core
                .read_stock_source(&admin(), invalid, b"a".to_vec())
                .await,
            &[("sheets_only", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_addresses_sheets_by_index_even_with_similar_names() -> Result<(), CoreError> {
    let mut workbook = Workbook::new();
    for name in ["Ёлка", "Елка", "Два  слова", "Два слова"] {
        workbook
            .add_worksheet()
            .set_name(name)
            .unwrap()
            .write_string(0, 0, name)
            .unwrap();
    }
    let bytes = workbook.save_to_buffer().unwrap();
    for t in cores().await {
        for (sheet, name) in [(1, "Елка"), (2, "Два  слова")] {
            let opts = StockSourceOptions {
                sheet: Some(sheet),
                ..options(Format::Xlsx)
            };
            let table = t
                .core
                .read_stock_source(&admin(), opts, bytes.clone())
                .await?;
            assert_eq!(table.rows[0].cells[0].text, name);
        }
    }
    Ok(())
}

#[tokio::test]
async fn xlsx_limits_shared_strings_to_the_selected_sheet() -> Result<(), CoreError> {
    let sheet =
        r#"<worksheet><sheetData><row><c t="s"><v>300001</v></c></row></sheetData></worksheet>"#;
    let strings = format!(
        "<sst><si><t>{}</t></si>{}<si><t>Выбрана</t></si></sst>",
        "x".repeat(16 * MIB + 1),
        "<si/>".repeat(300_000)
    );
    let bytes = archive(REL, sheet, &[("xl/sharedStrings.xml", &strings)]);
    for t in cores().await {
        let table = read(&t.core, Format::Xlsx, bytes.clone()).await?;
        assert_eq!(table.rows[0].cells[0].text, "Выбрана");
        let invalid = sheet.replace("300001", "300002");
        assert_validation(
            read(
                &t.core,
                Format::Xlsx,
                archive(REL, &invalid, &[("xl/sharedStrings.xml", "<sst/>")]),
            )
            .await,
            &[("source", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn quoted_single_column_csv_reports_row_limit_before_delimiter() {
    for t in cores().await {
        assert_validation(
            read(&t.core, Format::Csv, "\"Плата, синяя\"\n".repeat(50_002)).await,
            &[("source", "too_many_rows")],
        );
    }
}
