"""Сборка локального справочника из двух полных снимков CSV перед выпуском."""

import argparse
import csv
import hashlib
import re
import struct
from collections import defaultdict
from datetime import date
from pathlib import Path

# У производителей из нескольких слов сначала проверяем полное название.
# Неизвестные подписи сохраняются для сверки. Отделять первое слово небезопасно.
BRANDS = {
    name.upper(): name
    for name in """
    Acer Advan Alcatel Amoi Apple Archos ASUS BlackBerry Blackview BLU BQ Casio
    CAT Celkon Cinterion Coolpad Cubot DELL DEXP Doogee Ericsson Fairphone Fibocom Fly
    Fujitsu Garmin GFive Gionee Google Haier Hisense HMD Honor HP HTC Huawei
    Infinix Intex iQOO itel Jolla Jugate Karbonn Kenxinda K-Touch Kyocera Lava Lenovo LG Meizu
    Micromax Microsoft Motorola NEC Neoway Nokia Nothing Nubia Oukitel OnePlus OPPO
    Panasonic Philips POCO QMobile Quectel realme Redmi Sagem Samsung Sharp
    Siemens SIMCom Sony Spice Symphony TCL TECNO Telit Ulefone Umidigi vivo
    Vodafone Walton Wiko Wileyfox Xiaomi Yota ZTE
    """.split()
}
BRANDS.update({"SONY ERICSSON": "Sony Ericsson", "SIERRA WIRELESS": "Sierra Wireless"})
WORDS = {
    word.upper(): word
    for word in """
    Air Apple Classic Edge Edition FE Flip Fold Galaxy Go Honor iPad iPhone
    iPod Lite Max mini Mix Moto Note Nord One Pixel Play Plus Power Pro
    Series Smart Tab Ultra Watch Wi-Fi Zoom
    """.split()
}
INVALID = re.compile(r"\b(?:UNKNOWN\w*|INCONNU|FAKETAC|TEST(?:ING)?|PROTOTYPE|DUMMY|TBD)\b")
GLUED_YEAR = re.compile(r"\d{3,}20[0-2]\d$")
KEY = re.compile(r"[0-9]{8}")
# Если кроме признаков производителя, типа или радиосети ничего нет,
# название не позволяет считать модель установленной.
GENERIC_WORDS = set("""
    NA NIL NULL UNDEFINED INC CO COMPANY LTD CORP CORPORATION LIMITED ELECTRONICS
    TECHNOLOGY COMMUNICATION COMMUNICATIONS MOBILE PHONE HANDSET DEVICE SMART
    SMARTPHONE FEATURE TABLET ROUTER MODULE MODEM POCKET WIFI WIRELESS SIP
    SINGLE DUAL TRI QUAD BAND MODE SIM GSM WCDMA UMTS LTE GPRS 2G 3G 4G 5G
""".split())
MODEL_LIST = re.compile(r"\d.* (?:&|AND|OR|ET)(?: |$)|^\d{3,} */ *\d{3,}$")

# Только узнаваемые форматы артикула при наличии развёрнутого названия.
# В частности, iPhone15, Pixel10a и S23FE могут сами обозначать другую модель.
MODEL_CODES = {
    "Apple": r"A\d{4}",
    "Samsung": r"(?:SM|GT|SGH|SCH)-[A-Z0-9/]+",
    "Google": r"G[A-Z0-9]{4}|[A-Z]{2}\d{3}",
    "OPPO": r"CPH\d{4}",
    "realme": r"RMX\d{4}",
    "vivo": r"V\d{4}[A-Z]{0,2}",
    "OnePlus": r"CPH\d{4}",
    "Xiaomi": r"\d{4}[A-Z0-9]{4,8}",
    "Redmi": r"\d{4}[A-Z0-9]{4,8}",
    "POCO": r"\d{4}[A-Z0-9]{4,8}",
    "Huawei": r"[A-Z0-9]{3}-(?:A|L)[A-Z0-9]{2,4}",
    "Honor": r"[A-Z0-9]{3}-(?:A|L)[A-Z0-9]{2,4}",
    "Nokia": r"TA-\d{4}",
    "HMD": r"TA-\d{4}",
}


def clean(field):
    return " ".join(field.split()).upper()


def records(stream, columns):
    reader = csv.reader(stream, strict=True)
    if next(reader, None) != columns:
        raise ValueError(f"Ожидались столбцы {columns}")
    for row in reader:
        if len(row) != len(columns) or any("\0" in s or len(s) > 500 for s in row):
            raise ValueError(f"Повреждена строка {reader.line_num}")
        fields = dict(zip(columns, map(clean, row)))
        tac = fields["TAC"]
        if KEY.fullmatch(tac) and len(set(tac)) > 1:
            yield fields


def split_brand(text):
    first, _, tail = text.partition(" ")
    second, _, rest = tail.partition(" ")
    compound = f"{first} {second}"
    if compound in BRANDS:
        return BRANDS[compound], rest
    if first in BRANDS:
        return BRANDS[first], tail
    return "", text


def parse_moaz(brand, specs):
    # В SPECS встречаются как «Nokia N90, …», так и «Nokia, Nokia N90, …».
    parts = [part.strip() for part in specs.split(",")]
    name = next((p for p in parts if p and p != brand), "")
    if not name:
        return "", ""
    if brand not in BRANDS:
        return split_brand(name)
    if name.startswith(brand + " "):
        return BRANDS[brand], name[len(brand) + 1:]
    # Например, VIVO V13 5G, REALME RMX3041. Нельзя скрестить две марки.
    matching = next((p for p in parts if p.startswith(brand + " ")), "")
    if matching:
        return BRANDS[brand], matching[len(brand) + 1:]
    if split_brand(name)[0]:
        return "", name
    return BRANDS[brand], name


def variant(source, brand, model, maker=""):
    if brand:
        model = model.removeprefix(brand.upper() + " ")
    if (not any(c.isalnum() for c in model) or INVALID.search(model)
            or model in {"N/A", "0", brand.upper()}):
        return None
    # Не дописываем модель по названию линейки. Год вплотную к артикулу
    # оставляем в исходном виде для сверки, не отрезаем цифры наугад.
    if (not brand or "?" in model or MODEL_LIST.search(model)
            or set(re.findall(r"[A-Z0-9]+", model)) <= GENERIC_WORDS
            or (brand, model) in {("Samsung", "GALAXY"), ("Apple", "IPHONE")}
            or (source == "M" and GLUED_YEAR.search(model))):
        return source, "", " ".join(filter(None, (brand, model))), ""
    if brand == "Samsung" and model.startswith("GALAXY "):
        maker = "Samsung Electronics"
    if brand == "Apple" and model.startswith(("IPHONE", "IPAD", "WATCH")):
        maker = "Apple Inc."
    return source, brand, " ".join(WORDS.get(w, w) for w in model.split()), maker


def different_name(brand, model, name):
    if not name or (name == "GALAXY" and model.startswith("GALAXY ")):
        return False
    # У развёрнутого названия бывает только код исполнения во втором
    # источнике (Pixel 11 Pro и G7SWN). Короткие S23 и 17 считаем моделями.
    code = MODEL_CODES.get(brand)
    return not (" " in model and code and re.fullmatch(code, name))


def combine(label, details):
    brand, model = split_brand(label)
    primary = variant("O", brand, model)
    if not primary:
        return [v for b, s in details if (v := variant("M", *parse_moaz(b, s)))]
    if not details or not primary[1]:
        return [primary]

    variants = []
    for other, specs in details:
        alternate, name = parse_moaz(other, specs)
        parts = {part.strip() for part in specs.split(",")}
        if (brand in {"Redmi", "POCO"}
                and (("XIAOMI " + label) in parts
                     or (other == brand.upper() and label in parts
                         and any(p.startswith("XIAOMI ") for p in parts)))):
            variants.append(variant("B", brand, model, "Xiaomi"))
        elif other == brand.upper() and (name.replace(" ", "") == model.replace(" ", "")
                                        or model in parts or label in parts):
            variants.append(variant("B", brand, model))
        elif alternate and (alternate != brand or different_name(brand, model, name)):
            # Разные марки или разные развёрнутые названия. Оставить обе версии.
            variants.append(primary)
            if item := variant("M", alternate, name):
                variants.append(item)
        else:
            # Дополнительные сведения не уточняют модель.
            variants.append(primary)
    return variants


def merge(optus, moaz, minimum=0):
    labels = defaultdict(set)
    for row in records(optus, ["TAC", "Blocked", "Model"]):
        labels[row["TAC"]].add(row["Model"])
    specs = defaultdict(set)
    for row in records(moaz, ["Brand", "TAC", "SPECS"]):
        specs[row["TAC"]].add((row["Brand"], row["SPECS"]))

    for name, values in (("Optus", labels), ("MoazEb", specs)):
        if len(values) < minimum:
            raise ValueError(f"Неполная выгрузка {name}, всего {len(values)} кодов")

    rows = {}
    for tac in labels.keys() | specs.keys():
        options = {}
        for label in sorted(labels.get(tac, {""})):
            for item in combine(label, sorted(specs.get(tac, ()))):
                source, brand, model, maker = item
                key = brand, model
                if key in options:
                    if source != options[key][0]:
                        source = "B"
                    maker = maker or options[key][3]
                options[key] = source, brand, model, maker
        if options:
            rows[tac] = sorted(options.values())
    return rows


def encode(rows, optus_date, moaz_date):
    if not rows:
        raise ValueError("Пустой справочник")
    index = bytearray(struct.pack(">4sI", b"TAC1", len(rows)))
    for stamp in (optus_date, moaz_date):
        index.extend(date.fromisoformat(stamp).strftime("%Y%m%d").encode("ascii"))
    offsets = {}
    strings = bytearray()
    for tac in sorted(rows):
        record = "\n".join("\t".join(fields) for fields in rows[tac]).encode("utf-8")
        if record not in offsets:
            offsets[record] = len(strings)
            strings.extend(record + b"\0")
        index.extend(struct.pack(">II", int(tac), offsets[record]))
    return index + strings


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("optus", "moaz"):
        parser.add_argument(f"--{key}", required=True, type=Path)
        parser.add_argument(f"--{key}-date", required=True, metavar="ГГГГ-ММ-ДД")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    with args.optus.open(encoding="utf-8-sig", newline="") as optus, \
            args.moaz.open(encoding="utf-8-sig", newline="") as moaz:
        rows = merge(optus, moaz, minimum=250_000)
    if len(rows) < 250_000:
        parser.error("Неожиданно мало кодов. Проверьте полноту обеих выгрузок.")
    content = encode(rows, args.optus_date, args.moaz_date)
    print("Всего кодов", len(rows))
    print("Спорные", sum(len(v) > 1 for v in rows.values()))
    print("С одной парой", sum(len(v) == 1 and bool(v[0][1]) for v in rows.values()))
    for path in (args.optus, args.moaz):
        print(path.name, hashlib.sha256(path.read_bytes()).hexdigest())
    print(args.output.name, len(content), "байт", hashlib.sha256(content).hexdigest())
    args.output.write_bytes(content)


if __name__ == "__main__":
    main()
