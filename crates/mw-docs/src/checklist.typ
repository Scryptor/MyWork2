// Сводка и фотоприложение. Все размеры отсчитываются от печатного поля 186 × 273 мм.
#let d = json("data.json")
#let ink = rgb("#172c39")
#let muted = rgb("#526670")
#let rule = rgb("#c4d2d7")
#let accent = rgb("#006766")
#let defect = rgb("#9c331d")
#set page(paper: "a4", margin: 12mm)
#set text(font: "Libertinus Serif", lang: "ru", fill: ink, size: 10pt, hyphenate: false)
#set par(leading: 0.25em, spacing: 0pt)
#set block(spacing: 0pt, breakable: false)

#let phase = if d.outgoing { "при выдаче" } else { "при приёме" }
#let total = 1 + calc.ceil(d.photos.len() / 2)
#let stripe = rgb("#f2f6f7")
#let line = 0.4pt + rule
#let clean(s) = s.split(regex("\\s+")).join(" ").trim()
#let port-suffix = regex(" · (слева|справа|сверху|снизу|спереди|сзади)( [1-9][0-9]?)?$")

// Длинный текст ограничиваем целыми графемами и показываем многоточие.
// Одна строка измеряется без переноса, многострочное поле — по высоте.
#let field(s, h, size: 10pt, color: ink, bold: false, wrap: false, keep: none) = layout(area => {
  let styled(value, pt) = text(size: pt, fill: color, weight: if bold { "bold" } else { "regular" }, value)
  let w = area.width - 0.6pt
  let label = clean(s)
  if wrap {
    // По слитным словам, которые длиннее строки, разрешаем перенос целыми графемами.
    label = label.replace(regex("\\S{10,}"), m =>
      if measure(styled(m.text, size)).width > w {
        m.text.clusters().join("\u{200b}")
      } else { m.text })
  }
  let fits(value, pt) = if wrap {
    measure(styled(value, pt), width: w).height <= h - 1.4pt
  } else { measure(styled(value, pt)).width <= w }
  let pt = size
  if not fits(label, pt) {
    pt = calc.min(size, 8pt)
  }
  if not fits(label, pt) {
    // У разъёмов оставляем место для стороны и номера при каждом замере.
    let suffix = if keep != none { label.match(keep) }
    let tail = if suffix == none { "…" } else { "…" + suffix.text }
    if suffix != none { label = label.slice(0, suffix.start) }
    let chars = label.clusters()
    let shortened(n) = chars.slice(0, n).join(default: "").trim(at: end) + tail
    let (a, b) = (0, chars.len())
    while a < b {
      let mid = calc.div-euclid(a + b + 1, 2)
      if fits(shortened(mid), pt) { a = mid } else { b = mid - 1 }
    }
    label = shortened(a)
  }
  block(width: 100%, height: h, clip: true, align(horizon + left, styled(label, pt)))
})

#let title(name, number) = block(height: 17mm, width: 100%, stroke: (bottom: 1.2pt + ink), {
  grid(columns: (1fr, auto), align: horizon,
    text(size: 19pt, weight: "bold", name),
    text(size: 14pt, fill: accent, weight: "bold")[Заказ №#d.number])
  v(2mm)
  grid(columns: (1fr, auto), align: horizon, column-gutter: 3mm,
    field(d.template + if d.saved == "" { "" } else { "   /   " + d.saved }, 5mm, color: muted),
    text(size: 9pt, fill: muted)[Лист #number из #total])
})
#let meta(label, value, detail) = stack(dir: ttb,
  field(label, 4mm, color: muted, size: 9pt),
  field(if value == "" { "—" } else { value }, 7mm, bold: true, size: 11pt, wrap: true),
  field(detail, 7mm, color: muted, size: 9pt, wrap: true),
)
#let statuses = (
  ok: ("Исправно", accent), defect: ("Дефект", defect),
  skipped: ("Пропущено", muted), absent: ("Нет в модели", muted),
  pending: ("Не проверено", muted),
)
#let count(status) = d.rows.filter(r => r.status == status).len()
#let stat(label, n, color) = align(center + horizon)[#text(size: 9pt, label) #h(0.8mm) #text(fill: color, weight: "bold", size: 13pt, str(n))]
#let n = d.rows.len()
#let extra(r) = if n <= 30 and r.note.clusters().len() > 42 { 2.5mm } else { 0mm }
#let regular = calc.min(9.5mm, (174mm - d.rows.map(extra).sum()) / n)
#let type-size = calc.min(10.5pt, regular * 0.79)
#let columns = (33mm, 48mm, 26mm, 1fr)
#let row(i, r) = {
  let row-height = regular + extra(r)
  let first = i == 0 or r.group != d.rows.at(i - 1).group
  let (result, color) = statuses.at(r.status)
  let bad = r.status == "defect"
  let shade = if bad { rgb("#fdf0eb") } else if calc.even(i) { stripe } else { white }
  let cell(s, size: type-size, ..options) = field(s, row-height, size: size, wrap: row-height >= 6.5mm, ..options)
  block(width: 100%, height: row-height, fill: shade, stroke: (top: if first { line } else { none }), inset: (x: 2mm),
    grid(columns: columns, column-gutter: 2mm,
      cell(if first { r.group } else { "" }, color: muted, size: type-size * 0.9),
      cell(r.label, bold: bad, keep: port-suffix),
      cell(result, color: color, bold: true, size: type-size * 0.9),
      cell(r.note, size: type-size * 0.92)))
}
#let signature(label, name) = stack(dir: ttb, spacing: 1mm,
  block(width: 100%, height: 7mm, stroke: (bottom: 0.6pt + muted)),
  field(label + if name == "" { "" } else { "   /   " + name }, 5mm, color: muted, size: 9pt))
#let signatures = grid(columns: (1fr, 1fr), column-gutter: 17mm,
  signature("Сотрудник", d.employee), signature("Клиент", d.client))

#block(width: 100%, height: 272mm, {
  title("Проверка " + phase, 1)
  v(2mm)
  grid(columns: (1fr, 1fr, 1.2fr), column-gutter: 5mm,
    meta("Сервис",d.firm,d.contact),
    meta("Клиент", d.client, d.phone),
    meta("Устройство",d.device,if d.serial == "" { "" } else { "Серийный № " + d.serial }))
  v(2mm)
  block(width: 100%, height: 10mm, fill: stripe, align(horizon, grid(
    columns: (1fr, 1fr, 1.2fr, 1.2fr, 1.3fr), align: horizon,
    stat("Исправно", count("ok"), accent), stat("Дефекты", count("defect"), defect),
    stat("Пропущено", count("skipped"), muted), stat("Нет в модели", count("absent"), muted),
    stat("Не проверено", count("pending"), muted))))
  v(3mm)
  block(width: 100%, height: 7mm, inset: (x: 2mm), stroke: (bottom: line), align(horizon,
    grid(columns: columns, column-gutter: 2mm, ..("Раздел", "Проверка", "Результат", "Примечание").map(
      label => text(size: 9pt, weight: "bold", label)))))
  for (i, r) in d.rows.enumerate() { row(i, r) }
  v(3mm)
  block(width: 100%, height: 22mm, stroke: (top: line), {
    v(2mm)
    grid(columns: (1fr, auto), [*Комментарий*], if d.photos.len() > 0 { text(size: 9pt, fill: muted)[Фото в приложении #h(1mm) *#d.photos.len()*] } else { [] })
    v(1mm)
    field(d.note, 15mm, size: 9pt, wrap: true)
  })
  place(bottom, signatures)
})

#for (i, pair) in d.photos.chunks(2).enumerate() {
  pagebreak()
  block(width: 100%, height: 272mm, {
    title("Фото дефектов " + phase, i + 2)
    for (j, photo) in pair.enumerate() {
      if photo == none { continue }
      v(5mm)
      let h = if pair.len() == 1 { 206mm } else { 92mm }
      block(width: 100%, height: h, fill: stripe,
        image(bytes(photo.svg), format: "svg", width: 100%, height: h, fit: "contain"))
      v(1mm)
      grid(columns: (23mm, 1fr),
        field("Фото " + str(i*2+j+1), 14mm, color: accent, bold: true),
        field(photo.description, 14mm, wrap: true))
    }
    place(bottom, signatures)
  })
}
