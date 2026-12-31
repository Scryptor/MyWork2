#![allow(clippy::unwrap_used)]
use chrono::NaiveDate;
use mw_thermal::{LabelSpec, Prepared, catalog, prepare};
use serde_json::{Value, json};

fn parse(name: &str, values: Value) -> mw_thermal::Result<Prepared> {
    prepare(
        &LabelSpec::new(name, values),
        NaiveDate::from_ymd_opt(2027, 1, 31).unwrap(),
    )
}

#[test]
fn all_forms_are_electronics_ready() {
    assert_eq!(catalog().len(), 19);
    let raw = serde_json::to_string(catalog()).unwrap();
    for unwanted in ["http", "Claude", "zander", "за 1 кг", "Сыр"] {
        assert!(!raw.contains(unwanted));
    }
    let example = parse("editor", json!({})).unwrap();
    let layout = example.spec.values["layout"].to_string();
    for text in ["NE555", "DIP-8", "fx:el_ic", "A-12"] {
        assert!(layout.contains(text));
    }
    assert!(parse("text", json!({})).is_err());
}

#[test]
fn nominal_and_smd_codes_are_not_confused_with_part_numbers() {
    for input in ["4700", "4k7", "4,7 кОм"] {
        let p = parse("electronics", json!({"values":input})).unwrap();
        assert_eq!(p.pages.len(), 1);
        assert_eq!(p.pages[0].lines[0], "4,7 кОм");
        assert!(p.pages[0].lines.join(" ").contains("472 · 4701"));
    }
    let e = parse("electronics", json!({"values":"E6: 10–100"})).unwrap();
    assert_eq!(e.pages.len(), 7);
    assert_eq!(e.pages[2].lines[0], "22 Ом");
    let c = parse(
        "electronics",
        json!({"kind":"capacitor","values":"104\n100n; 0805; X7R\n10u/25V"}),
    )
    .unwrap();
    let row = |i: usize| c.pages[i].lines.join(" ");
    assert_eq!(c.pages.len(), 3);
    assert!(row(0).starts_with("100 нФ") && row(0).contains("0,1 мкФ · 104"));
    assert!(row(1).contains("0805") && row(1).contains("X7R"));
    assert!(row(2).contains("10 мкФ") && row(2).contains("25 В"));
    let chip = parse("electronics", json!({"kind":"ic","values":"ATmega 328P"})).unwrap();
    assert_eq!(chip.pages[0].lines[0], "ATmega 328P");
    assert!(
        parse("electronics", json!({"values":"4k7\n10pF"}))
            .unwrap_err()
            .contains('2')
    );
}

#[test]
fn series_respect_decimal_comma_and_date_is_frozen() {
    for (text, count) in [("6×20,6×25", 2), ("2 2,5 3", 3), ("1–3 шаг 0,5", 5)] {
        assert_eq!(
            parse("series", json!({"values":text})).unwrap().pages.len(),
            count
        );
    }
    let bolts = parse("fastener_set", json!({"sizes":"M4: 6 8 10"})).unwrap();
    assert_eq!(bolts.pages.len(), 3);
    assert_eq!(bolts.pages[2].lines[0], "M4×10");
    let screw = parse("fastener_set", json!({"kind":"wood_screw","sizes":"4: 6"})).unwrap();
    assert_eq!(screw.pages[0].lines[0], "4×6");
    let threads = parse("threads", json!({"sizes":"M10×1,25"})).unwrap();
    assert_eq!(threads.pages[0].lines[0], "M10×1,25");
    let m = parse("maintenance", json!({"every":1})).unwrap();
    assert_eq!(m.spec.values["done"], "2027-01-31");
    assert!(m.pages[0].lines.join(" ").contains("28.02.2027"));
    assert_eq!(parse("probe", json!({})).unwrap().pages.len(), 3);
}

#[test]
fn invalid_tail_or_silent_truncation_must_block_entire_series() {
    for (template, input) in [
        ("unknown", json!({})),
        ("series", json!({"values":"1–501"})),
        ("text", json!({"text":"1\n2\n3\n4\n5\n6\n7\n8\n9"})),
        ("price", json!({"price":"0,123"})),
        ("serial", json!({"count":501})),
        ("serial", json!({"code_source":"full","prefix":"№ "})),
        (
            "chemicals",
            json!({"hazards":["flammable","oxidizer","gas","toxic","health"]}),
        ),
        ("probe", json!({"count":11})),
        ("maintenance", json!({"done":"2027-02-30"})),
        ("text", json!({"font":"missing","text":"А"})),
        ("series", json!({"values":"1–10 шаг 0"})),
    ] {
        assert!(parse(template, input).is_err(), "{}", template)
    }
}

#[test]
fn workshop_tables_and_intervals_are_preserved() {
    for (form, v, reference) in [
        ("threads", json!({"sizes":"G1/4"}), "Ø11,8"),
        ("threads", json!({"sizes":"M10×1,25"}), "Ø8,8"),
        ("sockets", json!({"sizes":"17"}), "M10 DIN"),
        (
            "sockets",
            json!({"sizes":"5","tool":"hex_key"}),
            "M6 DIN 912",
        ),
        (
            "maintenance",
            json!({"unit":"hours","every":121}),
            "+121 моточас",
        ),
        ("chemicals", json!({"shelf":1}), "28.02.2027"),
        (
            "fastener_set",
            json!({"sizes":"M4×10; DIN 7985; A2; яч. 12"}),
            "A2 · яч. 12",
        ),
        (
            "electronics",
            json!({"kind":"inductor","values":"10мкГн"}),
            "10 мкГн",
        ),
    ] {
        let p = parse(form, v).unwrap();
        assert!(
            p.pages[0].lines.join(" ").contains(reference),
            "{form} {reference}"
        );
    }
    assert_eq!(
        parse("threads", json!({"sizes":"M3–M12"}))
            .unwrap()
            .pages
            .len(),
        7
    );
    let socket = parse("sockets", json!({"sizes":"99"})).unwrap();
    assert_eq!(socket.pages[0].lines.len(), 2);
    for (name, n) in [("E3", 4), ("E6", 7), ("E12", 13), ("E24", 25)] {
        assert_eq!(
            parse("electronics", json!({"values":format!("{name}: 1k–10k")}))
                .unwrap()
                .pages
                .len(),
            n
        );
    }
}

#[test]
fn qr_icon_field_is_optional_and_only_for_qr_forms() {
    let fields: Vec<_> = catalog()
        .iter()
        .filter(|form| {
            form.fields.iter().any(|field| {
                field["type"] == "qr_icon" && field["name"] == "qr_icon" && field["default"] == ""
            })
        })
        .map(|form| form.id.as_str())
        .collect();
    assert_eq!(fields, ["text_qr", "code2d", "serial"]);
    for name in fields {
        let old = parse(name, json!({})).unwrap();
        let empty = parse(name, json!({"qr_icon":""})).unwrap();
        assert_eq!(old.spec.values, empty.spec.values);
        assert!(old.spec.values.get("qr_icon").is_none());
    }
    let batch = parse(
        "serial",
        json!({"code":"qr","qr_icon":"2gis","count":2,"start":99}),
    )
    .unwrap();
    for (page, expected) in batch.pages.iter().zip(["0099", "0100"]) {
        assert_eq!(page.code.as_ref().unwrap().data, expected);
    }
}
