"""Только синтетические фрагменты входных таблиц."""

import csv
import io
import struct
import unittest

import prepare


OPTUS = ["TAC", "Blocked", "Model"]
MOAZ = ["Brand", "TAC", "SPECS"]


def table(header, rows):
    data = io.StringIO()
    writer = csv.writer(data)
    writer.writerows([header, *rows])
    data.seek(0)
    return data


def compile_samples(optus, moaz):
    return prepare.merge(
        table(OPTUS, [(t, "0", s) for t, s in optus]),
        table(MOAZ, moaz),
    )


class CatalogTests(unittest.TestCase):
    def test_strict_key_and_clean_names(self):
        rows = compile_samples(
            [("01234567", "SAMSUNG GALAXY A56 5G"), ("1234567", "APPLE BROKEN"),
             ("100000000", "APPLE BROKEN"), ("00000000", "SAMSUNG UNKNOWN"),
             ("12345678", "TEST DEVICE"), ("11112222", "APPLE"),
             ("22223333", "APPLE IPHONE 15 PRO MAX"), ("1234567X", "APPLE INVALID")],
            [("Samsung", "01234567", "Samsung Galaxy A56 5G, SAMSUNG SM-A566B/DS2025"),
             ("Apple", "1234567", "APPLE UNKNOWN")],
        )
        self.assertEqual(set(rows), {"01234567", "22223333"})
        self.assertEqual(rows["01234567"], [("B", "Samsung", "Galaxy A56 5G", "Samsung Electronics")])
        self.assertEqual(rows["22223333"][0][:3], ("O", "Apple", "iPhone 15 Pro Max"))

    def test_one_source_aliases_and_inseparable_label(self):
        rows = compile_samples(
            [("22223334", "SONY ERICSSON K700i"), ("22223335", "SHENZHEN BOX M46"),
             ("22223336", "REDMI NOTE 14 PRO"), ("22223337", "GOOGLE PIXEL 10 PRO")],
            [("Nokia", "22223333", "NOKIA, NOKIA N90, 2005"),
             ("Xiaomi", "22223336", "XIAOMI REDMI NOTE 14 PRO, Xiaomi A456"),
             ("Google", "22223337", "Google AA123, Google AA123, Pixel 10 Pro?")],
        )
        self.assertEqual(rows["22223333"][0][:3], ("M", "Nokia", "N90"))
        self.assertEqual(rows["22223334"][0][1], "Sony Ericsson")
        self.assertEqual(rows["22223335"], [("O", "", "SHENZHEN BOX M46", "")])
        self.assertEqual(rows["22223336"], [("B", "Redmi", "Note 14 Pro", "Xiaomi")])
        self.assertEqual(rows["22223337"][0][1:3], ("Google", "Pixel 10 Pro"))

    def test_repeated_and_conflicting_sources_never_choose_last_row(self):
        a = ("Vivo", "01357924", "VIVO V13 5G, REALME RMX3041")
        b = ("Realme", "01357924", "VIVO V13 5G, REALME RMX3041")
        own = [("01357924", "VIVO V13 5G")]
        rows = compile_samples(own, [a, b, a])
        self.assertEqual(rows, compile_samples(own, [b, a]))
        self.assertEqual({r[1] for r in rows["01357924"]}, {"vivo", "realme"})
        self.assertEqual(len(rows["01357924"]), 2)
        rows = compile_samples(
            [("12344321", "APPLE IPHONE 14")],
            [("Apple", "12344321", "Apple iPhone 14 Pro, A0000")],
        )
        self.assertEqual({r[2] for r in rows["12344321"]}, {"iPhone 14", "iPhone 14 Pro"})

    def test_invalid_export_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "столбцы"):
            prepare.merge(io.StringIO("code,label\n"), table(MOAZ, []))
        with self.assertRaisesRegex(ValueError, "столбцы"):
            prepare.merge(table(OPTUS, []), io.StringIO(""))

        valid = ("23451234", "0", "Nokia 7650")
        padded = (*valid[:2], valid[2].ljust(500))
        self.assertIn(valid[0], prepare.merge(table(OPTUS, [padded]), table(MOAZ, [])))
        for row in [valid[:-1], (*valid, "лишнее"), (*valid[:2], "A\0B"), (*valid[:2], "A" * 501)]:
            with self.subTest(row=row), self.assertRaisesRegex(ValueError, "Повреждена строка 2"):
                prepare.merge(table(OPTUS, [row]), table(MOAZ, []))
        with self.assertRaisesRegex(ValueError, "Пустой справочник"):
            prepare.encode({}, "2026-12-15", "2026-12-03")

    def test_minimum_counts_distinct_codes_per_source(self):
        first = [("23451234", "0", "Nokia 7650"), ("23451235", "0", "Nokia 3310")]
        second = [("Nokia", "23451234", "Nokia 7650"), ("Nokia", "23451235", "Nokia 3310")]
        rows = prepare.merge(table(OPTUS, first), table(MOAZ, second), minimum=2)
        self.assertEqual(set(rows), {"23451234", "23451235"})
        for source, optus, moaz in [
            ("Optus", first[:1] * 2, second),
            ("MoazEb", first, second[:1] * 2),
            ("MoazEb", first, []),
        ]:
            with self.subTest(source=source, rows=len(moaz)), self.assertRaisesRegex(ValueError, source):
                prepare.merge(table(OPTUS, optus), table(MOAZ, moaz), minimum=2)

    def test_repeated_brand_and_missing_model_are_not_fields(self):
        rows = compile_samples(
            [("12344321", "ZTE ZTE F286"), ("12344322", "SONY +"),
             ("12344323", "APPLE APPLE"), ("12344324", "REDMI K70 PRO"),
             ("12344325", "REDMI NOTE 14 PRO")],
            [("Xiaomi", "12344324", "MI K70 PRO, Xiaomi M12, Xiaomi Redmi K70 Pro"),
             ("Redmi", "12344325", "REDMI NOTE 14 PRO, XIAOMI M345, 2025")],
        )
        self.assertEqual(set(rows), {"12344321", "12344324", "12344325"})
        self.assertEqual(rows["12344321"][0][2], "F286")
        self.assertEqual(rows["12344324"], [("B", "Redmi", "K70 Pro", "Xiaomi")])
        self.assertEqual(rows["12344325"], [("B", "Redmi", "Note 14 Pro", "Xiaomi")])

    def test_disagreement_even_for_one_word_models(self):
        rows = compile_samples([("12344321", "NOKIA 7650")], [("Nokia", "12344321", "Nokia 3310")])
        self.assertEqual({v[2] for v in rows["12344321"]}, {"3310", "7650"})

    def test_repetition_in_one_source_does_not_imply_two_sources(self):
        rows = compile_samples(
            [("12345671", "SAMSUNG GALAXY A56"), ("12345671", "SAMSUNG SAMSUNG GALAXY A56")],
            [("Apple", "12345672", "iPhone 15, A1111"), ("Apple", "12345672", "iPhone 15, A2222")],
        )
        self.assertEqual(rows["12345671"], [("O", "Samsung", "Galaxy A56", "Samsung Electronics")])
        self.assertEqual(rows["12345672"], [("M", "Apple", "iPhone 15", "Apple Inc.")])

    def test_partial_or_malformed_names_are_never_fillable(self):
        rows = compile_samples(
            [("12345671", "Samsung Galaxy"), ("12345672", "Apple iPhone"),
             ("12345673", "Panasonic Mobile"), ("12345674", "Samsung Galaxy S24")],
            [("Blackview", "12345675", "Blackview, Doke Communication N60002023, MT H G99"),
             ("Motorola", "12345676", "Motorola Inc Inconnu"),
             ("Motorola", "12345677", "Motorola UNKNOWNMC2-41D42"),
             ("Nokia", "12345678", "Nokia 8800E FAKETAC"),
             ("Nokia", "12345679", "Nokia 2000")],
        )
        self.assertEqual(set(rows), {"12345671", "12345672", "12345673", "12345674",
                                     "12345675", "12345679"})
        for code in ["12345671", "12345672", "12345673", "12345675"]:
            self.assertEqual(rows[code][0][1], "")
        self.assertEqual(rows["12345674"][0][1:3], ("Samsung", "Galaxy S24"))
        self.assertEqual(rows["12345679"][0][1:3], ("Nokia", "2000"))

    def test_a_second_commercial_name_is_not_a_technical_code(self):
        rows = compile_samples(
            [("12345671", "Samsung Galaxy S21 Ultra"), ("12345672", "Xiaomi 18 Pro"),
             ("12345673", "Google Pixel 11 Pro"), ("12345674", "Samsung Galaxy S23 Ultra")],
            [("Samsung", "12345671", "Samsung S23"),
             ("Xiaomi", "12345672", "Xiaomi 17"),
             ("Google", "12345673", "Google G7SWN, Google G7SWN"),
             ("Samsung", "12345674", "Samsung S23")],
        )
        for code, models in [
            ("12345671", ["S23", "Galaxy S21 Ultra"]),
            ("12345672", ["17", "18 Pro"]),
            ("12345673", ["Pixel 11 Pro"]),
            ("12345674", ["S23", "Galaxy S23 Ultra"]),
        ]:
            self.assertCountEqual([row[2] for row in rows[code]], models, code)

    def test_offsets_and_deduplication(self):
        rows = compile_samples(
            [("77777771", "NOKIA 1234"), ("00000001", "NOKIA 9999"),
             ("77777772", "NOKIA 1234")], []
        )
        data = prepare.encode(rows, "2026-12-15", "2026-12-03")
        self.assertEqual(data[:24], b"TAC1" + struct.pack(">I", 3) + b"2026121520261203")
        index = list(struct.iter_unpack(">II", data[24:48]))
        first = b"O\tNokia\t9999\t\0"
        self.assertEqual(index, [(1, 0), (77777771, len(first)), (77777772, len(first))])
        self.assertEqual(data[48:], first + b"O\tNokia\t1234\t\0")
        self.assertEqual(data, prepare.encode(dict(reversed(rows.items())), "2026-12-15", "2026-12-03"))

    def test_company_device_type_and_several_model_numbers_are_labels_only(self):
        labels = ["LG ELECTRONICS INC", "HTC TABLET", "AMOI DUAL BAND GSM MOBILE",
                  "LENOVO NA", "NOKIA 5130 & 5146", "ERICSSON F121 AND F151",
                  "NOKIA 2100 / 2200", "SAMSUNG ELECTRONICS CO. LTD."]
        raw = [(str(12345100 + i), name) for i, name in enumerate(labels)]
        rows = compile_samples(raw + [("12345190", "Samsung Galaxy Note 3 4G LTE"),
                                      ("12345191", "Alcatel Movetime Track & Talk")],
                               [("HTC", "12345101", "HTC Tablet, HTC HTC A104 Plus")])
        for code, name in raw:
            with self.subTest(label=name):
                self.assertEqual(rows[code][0][1], "")
                self.assertEqual(rows[code][0][2].upper(), name)
        self.assertEqual(rows["12345190"][0][1], "Samsung")
        self.assertEqual(rows["12345191"][0][1], "Alcatel")

    def test_compact_marketing_names_are_checked_before_technical_codes(self):
        rows = compile_samples(
            [("12345671", "APPLE IPHONE 14"), ("12345672", "SAMSUNG GALAXY S23 ULTRA"),
             ("12345673", "APPLE IPHONE 15"), ("12345674", "GOOGLE PIXEL 10 PRO"),
             ("12345675", "SAMSUNG GALAXY A56 5G")],
            [("Apple", "12345671", "Apple iPhone15"),
             ("Samsung", "12345672", "Samsung S23FE"),
             ("Apple", "12345673", "Apple iPhone15"),
             ("Google", "12345674", "Google Pixel10a"),
             ("Samsung", "12345675", "Samsung SM-A566B/DS")],
        )
        for code, models in [
            ("12345671", ["IPHONE15", "IPHONE 14"]),
            ("12345672", ["S23FE", "GALAXY S23 ULTRA"]),
            ("12345674", ["PIXEL10A", "PIXEL 10 PRO"]),
        ]:
            self.assertCountEqual([row[2].upper() for row in rows[code]], models, code)
        self.assertEqual(rows["12345673"], [("B", "Apple", "iPhone 15", "Apple Inc.")])
        self.assertEqual(rows["12345675"], [("O", "Samsung", "Galaxy A56 5G", "Samsung Electronics")])
