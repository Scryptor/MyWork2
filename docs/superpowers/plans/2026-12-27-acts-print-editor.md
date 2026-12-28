# План реализации пяти актов и редактора на печатном листе

> Для исполнителя обязателен навык `superpowers:subagent-driven-development` или `superpowers:executing-plans`. Выполнять задачи по порядку, отмечать проверенные шаги флажками `- [ ]`.

**Цель** — дать мастерской возможность править пять видов актов прямо на листе и печатать по два экземпляра на альбомном А4, сохранив собственные шаблоны и условия.

**Архитектура** — `mw-docs` собирает оба экземпляра в Typst и получает из тех же страниц картинку и координаты. Core проверяет доступ, выбирает данные и принимает подтверждённые правки. Svelte управляет локальным черновиком и отображает поверх картинки элементы управления.

**Технологии** — Rust, Typst 0.15.1, SeaORM, SQLite и PostgreSQL, Axum, OpenAPI и ts-rs, Svelte 5, SvelteKit 3, TypeScript, HTML, SVG, Pointer Events, Tauri 2, Vitest и Playwright. Новых зависимостей нет.

**Спецификация** — [пять актов, схемы экранов, точные формулировки и 13 пунктов](../specs/2026-12-27-acts-print-editor-design.md). Проект согласован 27 декабря 2026 года. Изменения вошли в [MyWork 3.0.3](../../releases/3.0.3.md). [Лист результатов](#лист-результатов) содержит замеры файлов и границы проверки.

## Общие условия

- А4, 297 × 210 мм, `TwoAcross`, поля сверху, слева и справа по 6 мм, снизу 0 мм. Между экземплярами 8 мм. Область каждого 138,5 × 204 мм. Сервис слева, клиент справа. Текст остаётся в своей половине.
- Оба договора заполнять независимо один раз. В тексте пункта 10 сохранить `*Правила`. Отдельно вывести строку согласия, «Подпись заказчика» и «Подпись исполнителя». Сохранить произвольные непустые договоры и пользовательские модели.
- Перемещение в миллиметрах, оформление в пунктах. Один шаг стрелкой 0,5 мм, с Shift — 1 мм, мышью до 0,1 мм. ✓ подтверждает одну проверенную правку, Esc отменяет. До подтверждения разрешён только предпросмотр без записи.
- [Правила проекта](../../../AGENTS.md), [сервер](../../development/backend.md), [печать](../../development/documents.md), [интерфейс](../../development/frontend.md), [импорт](../../development/legacy-import.md). Код и идентификаторы на английском, интерфейс на русском. Никаких клиентских файлов, снимков и рабочих БД. Проверки с БД через `all_backends()`, включая одноразовый PostgreSQL с `MW_TEST_PG_URL`.
- Действия пользователя с записью проходят через Core и `Core::begin_write()`. Для шаблона использовать `Core::save_document_template`. Авторский Typst выполняется в `RenderPool`. Не менять миграции прошлых выпусков, расчёт денег, наклейки, калибровку и чек-листы.

## Что проверили особенно внимательно

1. **Два рабочих места.** Старое окно меняет договор после чужой правки, а в том же запросе есть телефон фирмы. Ни одна правка не теряется молча. Задачи 6 и 8.
2. **Задержавшийся ответ.** После Esc, смены заказа или масштабирования пришли старые картинка, области или ошибка. Они не могут изменить новый документ. Задачи 9 и 10.
3. **Скрытая строка и повтор надписей.** Изменение второй видимой строки в правом экземпляре попадает в правильную исходную строку даже после переноса. Задачи 1 и 12.
4. **Длинное поле рядом с графикой.** Другой адрес или отключённый QR меняет высоту шапки. Код не закрывает текст, штрихкод сохраняет цифры, подписи видны. Задачи 3, 4 и 11.
5. **Смена формата и повторный импорт.** Сохранённый HTML, удалённые после обновления условия и пустой договор в старой базе имеют разный смысл. Задачи 5 и 13.

---

## Карта изменений

| Граница | Ответственность и результат |
| --- | --- |
| [1–4. Вёрстка](#1-области-печатных-элементов) | `mw-domain` хранит формат, `mw-docs` измеряет области, размещает графику и проверяет пять форм до смены стандарта |
| [5–7. Данные и API](#5-переход-на-новые-стандарты-и-заполнение-пустых-договоров) | `mw-db` однократно заполняет текст, `mw-core` защищает запись и готовит предпросмотр, `mw-api` обновляет контракт |
| [8–12. Экран и редактор](#8-список-актов-и-правка-общего-договора) | Настройки, отдельный черновик, масштабируемый лист, перемещения, редактирование текста и общих условий |
| [13–15. Печать и приёмка](#13-совместимость-файлов-и-баз) | Обмен шаблонами, восстановление, предупреждения, PDF, растр, регрессии |

Один план нужен из-за общей модели и единого результата вёрстки. Вначале доказать точность областей и вместимость полного бланка. Подключить новые стандарты только после этих проверок. Во время разработки задачи 1–7 не публиковать как частичное обновление мастерской.

### Как читать шаги

Команды Cargo выполнять из корня. Пути интерфейса ниже приведены от корня проекта, команды `npm` и `npx` запускать из `apps/ui`. Короткие фрагменты в шагах фиксируют имя теста и существенные утверждения. Переменные в утверждениях — результаты описанной подготовки данных. На первом прогоне ожидается нарушение конкретного утверждения или отсутствие нового типа. Ошибки окружения и отсутствие отобранных тестов не засчитывать. После изменения повторить тот же отбор до успеха.

**Перед каждым коммитом** сверить набор затронутых компонентов по [таблице проверок](../../development/testing.md), переиспользовать только подходящие результаты. Команды в задачах — быстрый отбор на этапе разработки. Для каждого коммита просмотреть `git diff --cached --check` и `git diff --cached`, добавить только файлы задачи по явным путям, включая новые тесты и изменения контракта. У каждого шага фиксации ниже приведено сообщение коммита.

**При изменении контракта** проверить отсутствие посторонних правок в `crates/mw-api/bindings/` и `crates/mw-api/openapi.json`. Генератор пересоздаёт дерево привязок. Включить результат генерации в тот же коммит, обновить затронутые типизированные фикстуры и проверить `npm run check`. Приведённые ниже изменения общих типов проверять также на местах создания структур через `rg` и компилятор, включая тестовые конструкторы.

```sh
MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1
cargo test --locked -p mw-api --test contract -- --test-threads=1
```

## 1. Области печатных элементов

**Файлы.** Создать `crates/mw-domain/src/document_regions.rs`, `crates/mw-docs/src/regions.rs` и `crates/mw-docs/src/typst_gen/markers.rs`. Подключить в обоих `src/lib.rs` и в `crates/mw-docs/src/typst_gen/mod.rs`. Изменить там же `blocks.rs`, `page.rs` и `crates/mw-docs/src/render.rs`. Тесты в `crates/mw-docs/src/layout_tests.rs`.

**Вход и выход.** Из `Template`, `DocumentData`, `RenderOptions` и того же набора шрифтов получить `Rendered`. Новый метод `Rendered::editor_pages(&self) -> Option<&[EditorPage]>` возвращает области только для запроса редактора. `EditorPage { width_mm: f64, height_mm: f64, regions: Vec<EditorRegion>, issues: Vec<LayoutIssue> }`. Порядок совпадает с PNG. `LayoutIssue` содержит `path: Vec<usize>` и код `overlap`, `outside`, `region_limit` или `ambiguous`. Первые два блокируют подтверждение позиции, остальные отключают ненадёжные цели и оставляют доступ через панель блоков. `EditorRegion` содержит `role: PageRole`, `path: Vec<usize>`, `part: RegionPart`, `row: Option<usize>` и `rect_mm: RectMm`. Роли `service/client/single`. Части `block/text/label/value/signature_left/signature_right/graphic`. В `RectMm` четыре вещественных поля `x, y, width, height` от левого верхнего угла.

- [x] **Тест.** В `editor_regions_match_print` взять альбомный вариант с двумя одинаковыми подписями, скрыть строку 1 между строками 0 и 2. Сравнить отпечаток помеченного и обычного источника.

```rust
assert_eq!(marked.png_pages(110)?, plain.png_pages(110)?);
assert_eq!(marked.page_count(), plain.page_count());
assert_eq!(right_label.row, Some(2));
assert_eq!(right_label.path, left_label.path);
assert_eq!(right_label.role, PageRole::Client);
assert!(right_label.rect_mm.x > 148.5);
```

- [x] **Первый запуск.** `cargo test --locked -p mw-docs --lib editor_regions` выявляет отсутствие карты.
- [x] **Реализация.** Ввести `render_marked(template: &Template, data: &DocumentData, logo: Option<&[u8]>, opts: &RenderOptions, fonts: &FontSet) -> Result<(Rendered, bool), DocsError>` рядом с `render_with_logo` на общей внутренней функции. Экспортировать через `mw-docs` для тестов под `testing`, при подключении к заданию в шаге 7.1 вызывать внутри крейта. Обычная компиляция и `merge` возвращают `None` вместо карты. Сопоставлять пары служебных границ с исходным путём и ролью. Для ячеек передавать исходный индекс до `hide_if_empty`. В `regions.rs` реализовать `collect_regions(doc: &PagedDocument, marks: &MarkerIndex) -> Vec<EditorPage>`. Учитывать позицию элемента, матрицу группы, обрезку и продолжения на следующей странице. Для линии и пустой ячейки брать геометрию элемента целиком. Уточнить границы по фреймам, одной точки `metadata` недостаточно.
- [x] **Проверка.** Повторить отбор для вложенных колонок, перенесённого текста, пустого бланка, скрытого логотипа, штрихкода с цифрами и QR. Сравнить границы с независимо измеренными фреймами с погрешностью до 0,1 мм. Игнорировать метки из авторского кода. Если метки изменяют вывод, перейти на привязку к диапазонам собственного источника. До совпадения отложить публичный API. Обновить все места создания `Rendered`, включая обычный экспорт. Обычный рендер не строит карту.
- [x] **Зафиксировать** «Связать видимые части актов с исходными полями Typst».

## 2. Совместимая модель бланка

**Файлы.** Изменить `crates/mw-domain/src/document_template.rs`, создать `crates/mw-domain/src/act_terms.rs` и `crates/mw-domain/src/act_terms_v1.txt`, подключить в `crates/mw-domain/src/lib.rs`. Проверить `crates/mw-docs/src/model.rs`, `crates/mw-api/src/contract.rs`, `apps/ui/src/lib/templates/defaults.ts`. Тесты рядом с моделью, в `crates/mw-core/tests/document_templates.rs` и `apps/ui/src/lib/templates/file.test.ts`.

**Вход и выход.** `Block.print: Option<BlockPrint>` с отсутствующим по умолчанию ключом. У `BlockPrint` необязательные `before_mm, left_mm, right_mm, cell_y_mm, gap_mm, leading_em` типа `f32`, `band: bool`, `picture: Option<PicturePosition>`, `terms: Option<TermsPart>`, `keep_next: bool`. `PicturePosition { x_mm: f32, y_mm: f32, width_mm: f32 }`. `TermsPart { group: TermsGroup, part: TermsPartKind }`, группы `intake/issue`, части `heading/body/consent`. `TermsValue { text: String, formatted: bool }`. Модуль `act_terms` предоставляет неизменяемые `TERMS_V1: &str`, `TERMS_HEADING: &str` и `TERMS_CONSENT: &str` из согласованного приложения. Только строки 1–13 без пустых строк входят в `TERMS_V1`. Один файл для миграции, импорта и восстановления по кнопке.

- [x] **Тест.** `act_format_v7_round_trip` проверяет версии 1–6, новую модель, неизвестные поля, сохранение и повторный импорт. `act_terms_v1_verbatim` сверяет 13 порядковых номеров и дословную приписку.

```rust
assert_eq!(TEMPLATE_FILE_VERSION, 7);
assert_eq!(restored, template);
assert_eq!(old.blocks[0].print, None);
assert_eq!(TERMS_V1.lines().count(), 13);
assert!(TERMS_V1.lines().nth(9).unwrap().contains(" *Правила бытового обслуживания"));
assert!(invalid.validate().is_err());
```

- [x] **Первый запуск.** `cargo test --locked -p mw-domain act_` выявляет прежнюю версию 6 и отсутствие новых полей.
- [x] **Реализация.** Повысить версию один раз. Использовать `serde(default)`, пропуск отсутствующих значений при записи, необязательный ключ в TypeScript. Сохранить старые ограничения и `deny_unknown_fields`. Новые типы, видимые через API, получают `TS` и `ToSchema`. В `Template::validate` проверять новые поля только при наличии. Отступы неотрицательные, числа конечные, остаётся хотя бы 10 мм под основной текст. Ограничить `band` верхним блоком `Columns` из двух колонок акта. Вторая колонка содержит только графику с допустимыми координатами и шириной. Не менять обычные колонки. Сохранить прежние ограничения размера файла, кода и текста. На этапе сохранения отвергать статически невозможные размеры, наложения и позиции новой графики даже при прямом PUT или импорте.
- [x] **Совместимость.** Обновить существующие литералы `Block` по `rg -n '\bBlock\s*\{' crates -g '*.rs'`, включая `crates/mw-server/tests/render_worker.rs`. Для старых образцов `print: None`. Входные модели без поля не требуют преобразования в базе. В `crates/mw-api/tests/documents/document_templates.rs` обновить ожидание `file_export_and_import` до версии 7. Сохранить отдельные примеры чтения версии 6. Перегенерировать контракт.
- [x] **Проверка.** Повторить тесты модели и `cargo test --locked -p mw-core --test document_templates`. Проверить файл из будущей версии и импорт в другой вид. Прежние файлы проходят, версия 8 отклоняется. Все старые модели без новых полей печатаются как раньше.
- [x] **Зафиксировать** «Расширить формат шаблона до версии 7 с чтением прежних моделей».

## 3. Перенос текста и свободная графика

**Файлы.** Создать `crates/mw-docs/src/typst_gen/band.rs`. В той же папке изменить `blocks.rs`, `mod.rs`, `code.rs`, `qr.rs` и `text.rs`. Тесты в `crates/mw-docs/src/layout_tests.rs`, `crates/mw-docs/tests/codes/block_code.rs` и `crates/mw-docs/tests/codes/qr.rs`.

**Вход и выход.** Задачи 1–2. `Generator::band(&self, block: &Block, path: &[usize], copy: CopyRole, width_mm: f64, code: &mut CodeBlocks) -> String` выдаёт выражение Typst для одного участка. `BlockPrint.band` отличает его от обычных колонок. В первой колонке поток текста, во второй изображения. Пустая первая колонка даёт свободный участок между любыми двумя блоками.

- [x] **Тест.** `act_band_reserves_space` строит короткий и многострочный адрес, вариант без QR и вариант без изображений. Измерить нижнюю границу занятой шапки и верх таблицы отдельно для каждой роли.

```rust
assert!(table_top_mm >= header_bottom_mm - 0.1);
assert!(long_address_table_y > short_address_table_y);
assert!(without_images_height <= with_images_height);
assert_eq!(visible_qr_count, 0); // ссылка отключена
```

- [x] **Первый запуск.** `cargo test --locked -p mw-docs --lib act_band` выявляет равные колонки вместо свободной позиции.
- [x] **Реализация.** Отфильтровать невидимые элементы до расчёта. X отсчитывать от начала экземпляра, Y от начала участка. От высоты кода с цифрами или QR с подписью брать полный размер через `measure`. Зарезервировать прямоугольники с полями кодов. Для текста взять самый широкий свободный интервал по X, при равенстве левый. Если остаётся меньше 10 мм или первая строка не помещается, начать текст под изображениями. Высота равна максимуму нижних границ. Слишком длинный текст продолжать обычным потоком за участком.
- [x] **Ограничения.** Переносить в генератор штрихкода фактическую ширину места также при предварительном обходе `barcodes`. Проверять пересечения рисунков и выход за край. При изменении данных после настройки, например росте подписи QR, сдвинуть следующий рисунок вниз до первого свободного положения и расширить участок. В редакторе помечать такую коллизию и требовать исправить исходное положение до ✓. Не менять модель при печати. Выдерживать старые правила преобразования в код, непредставимое расположение исключать из этого действия.
- [x] **Проверка.** Повторить отбор и `cargo test --locked -p mw-docs --test codes`. Сверить читабельность QR через `decode_all` из `crates/mw-docs/tests/common/mod.rs`, цифры и края штрихкода, пустую ссылку, длинный Code 128 и фильтры экземпляров. Обычные `Columns` выводятся без изменений.
- [x] **Зафиксировать** «Резервировать место под свободную графику в потоке бланка».

## 4. Пять бланков и проверка вместимости

**Файлы.** Создать `crates/mw-docs/src/acts.rs` и `crates/mw-docs/tests/render/acts.rs`. В `crates/mw-docs/src` изменить `lib.rs`, `fields.rs`, `standard.rs`, `presets.rs`, `typst_gen/blocks.rs`, `typst_gen/page.rs` и `typst_gen/text.rs`. Подключить проверки в `crates/mw-docs/tests/render/main.rs`. Данные и тесты — `crates/mw-core/src/documents.rs` и `crates/mw-docs/src/layout_tests.rs`.

**Вход и выход.** Использовать `BlockPrint` из задачи 2. `landscape_act(kind: DocumentKind) -> Option<Template>` формирует только пять актов. `portrait_act(kind: DocumentKind) -> Option<Template>` сохраняет старый вид. До задачи 5 новое семейство доступно в тестах через `testing`, действующий выбор стандартов остаётся прежним.

- [x] **Тест.** Начать с `act_pair_fits_dense_warranty_issue`. Использовать все уместные суммы, мастерскую с телефоном, графиком, логотипом, QR, решение по гарантии и все 13 пунктов. Затем `act_pair_all_kinds` проверяет каждый вид. Выделить видимый текст каждой половины по фактическим координатам глифов. При сравнении нормализовать только переносы и пробелы.

```rust
assert_eq!(doc.page_count(), 1);
assert!((doc.page_size_mm().0 - 297.0).abs() < 0.01);
assert!((doc.page_size_mm().1 - 210.0).abs() < 0.01);
assert_eq!(numbers, (1..=13).collect::<Vec<_>>());
assert_eq!(paragraphs[9], TERMS_V1.lines().nth(9).unwrap());
assert_eq!(consent, TERMS_CONSENT);
assert_eq!(labels, ["Подпись заказчика", "Подпись исполнителя"]);
```

- [x] **Первый запуск.** `cargo test --locked -p mw-docs --test render act_pair` показывает отсутствие требуемой геометрии и полного текста.
- [x] **Реализация.** Общая шапка, рамка заголовка, таблица с переносом, строка неисправности на всю ширину, условия и подписи. Использовать `TwoAcross`, зазор 8 мм и границы по X от 6 до 144,5 мм и от 152,5 до 291 мм. Пунктир проходит по 148,5 мм. Ориентиры — 8 пт в таблице, 7 пт в договоре, 11 пт в заголовке. Подобрать локальные интервалы и отступы по результату сначала у выдачи по гарантии и пустого бланка. Не менять глобальный `PRELUDE` для старых форм. Оставить над подписями место для росчерка. Для стандартного образца целиться в 5 мм свободного пространства ниже подписей при поле 0 мм.
- [x] **Состав.** Взять все подстановки из старых `intake_rows` и `issue_rows` по [матрице пяти форм](../specs/2026-12-27-acts-print-editor-design.md#пять-печатных-форм). Сохранить акт-основание, цвет, адрес, мастера, гарантию, запчасть клиента, расчёты и скрытие необязательных строк. Длинные работы и неисправность переносятся без многоточия. Добавить `order.received_time` с меткой `{заказ.время_приёма}` в `fields.rs` и значением `order.received_at.format("%H:%M")` в `order_data`. В пустом бланке оставить место для записи. Текущий день и дату приёма брать из разных источников.
- [x] **Условия.** Для частей `heading/body/consent` читать группу и признак `formatted` из данных. Печатать типовой список через `numbered_expr`. При простом формате выводить только прежний текст. При пустом значении скрывать все три части. Для пустого договора в бланке оставить подписи. Сцепить приписку и подписи, по возможности присоединить последний пункт. Проверить перенос сверхдлинного последнего пункта целиком по словам.
- [x] **Проверка.** Повторить отбор, `cargo test --locked -p mw-docs --lib` и `cargo test --locked -p mw-core --lib documents::`. Сверить обе половины, наличие каждого ключа, телефоны точки и фирмы, версию без логотипа, пустой бланк и 1000 слов неисправности. В длинном случае допустимы дополнительные страницы, требуется сохранность конца текста и подписей каждой роли. Если штатный пример выходит за один лист, продолжать настройку формы до исправления.
- [x] **Зафиксировать** «Собрать и измерить пять альбомных актов с полным договором».

## 5. Переход на новые стандарты и заполнение пустых договоров

**Файлы.** Добавить `crates/mw-db/src/migration/m20261227_000001_act_terms.rs`, зарегистрировать последней в `crates/mw-db/src/migration/mod.rs`. В `crates/mw-core/src` изменить `settings.rs`, `import/write.rs`, `documents.rs` и `document_templates.rs`. В `crates/mw-docs/src` изменить `standard.rs` и `presets.rs`. Тесты в модуле миграции, `crates/mw-core/tests/import.rs`, `crates/mw-core/tests/documents/documents.rs`, `crates/mw-core/tests/document_templates.rs`, `crates/mw-docs/tests/standard.rs` и `crates/mw-docs/tests/render/presets.rs`.

**Вход и выход.** `act_terms::initial_terms(source: Option<&str>) -> TermsValue` опирается на неизменяемый текст версии 1 из задачи 2. Пары ключей `intake_terms / intake_terms_formatted` и `issue_terms / issue_terms_formatted` хранят строку и логический признак оформления. Для отсутствующего признака принять `false`. Функция выбора `standard_template(kind: DocumentKind) -> Template` теперь использует задачу 4.

- [x] **Тест.** `act_terms_seed_only_missing_or_blank` на каждой БД из `all_backends()` проверяет свежие значения. Там же подготовить состояние до миграции и вызвать `Migration::up` через `SchemaManager` над одноразовой базой. Исходные комбинации — отсутствующий ключ, пустая строка, пробелы, непустой текст, HTML и значение неожиданного типа. В `act_terms_import` повторить варианты с синтетическим импортом.

```rust
assert_eq!(settings.intake_terms, TERMS_V1);
assert!(settings.intake_terms_formatted);
assert_eq!(settings.issue_terms, "  Свой <br>договор  ");
assert!(!settings.issue_terms_formatted);
assert_eq!(template_row_before, template_row_after);
assert_eq!(after_clear_and_reopen.intake_terms, "");
```

- [x] **Первый запуск.** `cargo test --locked -p mw-db --lib act_terms` и `cargo test --locked -p mw-core --test import act_terms` показывают пустой договор или отсутствие новой миграции.
- [x] **Реализация.** Одна транзакция миграции, ключи проверять независимо. Непустую строку оставить в исходном виде, неизвестный формат не заменять. Пометить типовое оформление только для заполненных автоматически полей. Миграция закрепляет версию 1, будущие редакции добавлять отдельным ресурсом. В `write_settings` применить то же правило для исходной старой базы. На обычном чтении не подставлять текст заново. Не трогать `document_templates`, `legacy/` и непустые значения.
- [x] **Подключение.** В `firm_values` передать признаки через данные документа, а текст по прежним ключам после `plain_text`. В `sample_values` наложить оба реальных договора даже при значении `""`. Выбирать новые стандарты только там, где Core уже обращается к `standard_template`. Добавить готовый вариант `portrait` с названием «Прежний книжный бланк», оставить вариант `mywork2`. В проверках старого вида явно выбирать прежний вариант, тесты стандартов обновить с учётом новой геометрии. Обновить контракт.
- [x] **Прежние проверки ориентации.** В `crates/mw-api/tests/documents/documents.rs` и `crates/mw-api/tests/documents/document_templates.rs` заменить ожидания стандартного А4 на `two_across` и ширину 297 мм. При проверке изменения на книжный А5 явно поставить `landscape = false`. В `apps/ui/e2e/template-editor.spec.ts` проверять выбор и отмену старого книжного варианта, а у «Как в MyWork 2» проверять отличающие его поля 8 мм. В `apps/ui/e2e/print.spec.ts` для отбора страниц использовать воспроизводимый двухстраничный образец, отдельно проверять произвольное число страниц длинного документа.
- [x] **Проверка.** Повторить оба отбора и выполнить `cargo test --locked -p mw-docs --test standard --test render`, `cargo test --locked -p mw-core --test documents --test document_templates --test settings`. Проверить собственный шаблон с общим договором, со своим текстом, с повреждённой моделью, сброс в `NULL`, образец после очистки и повторный запуск. В обоих хранилищах одинаковый результат. Проверить `cargo test --locked -p mw-api --test documents` и `npx playwright test template-editor.spec.ts print.spec.ts`.
- [x] **Зафиксировать** «Обновить пять стандартных актов и однократно заполнить пустые договоры».

## 6. Защита договора от чужой записи

**Файлы.** Изменить `crates/mw-core/src/settings.rs`, `crates/mw-core/src/import/write.rs`, `crates/mw-core/src/lib.rs` и `crates/mw-api/src/routes/catalogs.rs`. В интерфейсе — `apps/ui/src/lib/settings/settings-editor.svelte.ts`, `partial-save.ts` и новый `terms-patch.ts` в этой папке. Тесты в `crates/mw-core/tests/settings/settings.rs`, `crates/mw-api/tests/catalogs.rs`, `apps/ui/src/lib/settings/settings-editor.test.ts` и `apps/ui/e2e/settings-documents.spec.ts`. Поправить формирование явно заданных договоров в тестах `crates/mw-core/src/documents.rs` и `crates/mw-core/tests/documents/documents.rs`.

**Вход и выход.** В `SettingsPatch` добавить необязательные `intake_terms_guard` и `issue_terms_guard` типа `TermsGuard { expected: TermsValue, formatted: bool }`. Новое значение текста по прежнему ключу. Для смены только оформления повторить текущий текст с новым флагом. В UI `termsPatch(group: TermsGroup, expected: TermsValue, next: TermsValue): SettingsPatch`. Исходное значение берётся на первом вводе, обновляется после успешной записи.

- [x] **Тест.** `act_terms_conflict` открывает одну запись на двух рабочих местах. После изменения на первом второе меняет прежний текст. Проверить также правку второй группы, устаревший запрос с тем же результатом, старую программу без исходного текста, отсутствие права и телефон в том же запросе.

```rust
assert_eq!(stale.status, 409);
assert_eq!(unguarded.status, 422);
assert_eq!(denied.status, 403);
assert_eq!(unchanged.status, 200);
assert_eq!(audit_count_after_noop, audit_count_before_noop);
```

- [x] **Первый запуск.** `cargo test --locked -p mw-api --test catalogs act_terms` воспроизводит молчаливую перезапись. `npm run test -- settings-editor.test.ts` должен выявить недостающую проверку в запросе.
- [x] **Реализация.** В `Core::update_settings` после проверки права и получения текущего состояния в транзакции сравнить сразу текст и оформление. Если результат совпадает, убрать пару до проверки исходных значений. Если отличается, без исходной пары вернуть 422 по соответствующему полю, при несовпадении ожидаемой пары — 409. В `crates/mw-core/src/error.rs` завести `CoreError::TermsConflict`, в `crates/mw-api/src/error.rs` сопоставить с `ErrorCode::Conflict` без выдуманного номера версии. Отказ атомарный. Не записывать содержимое условий в журнал. В импортируемом `SettingsPatch` явно игнорировать поля проверки.
- [x] **Интерфейс.** Отправлять договор отдельной группой через `createAutosave` и `updateSettings`. Не затирать базу сравнения при фоновом обновлении. При последовательных правках до ответа брать новое исходное значение из подтверждённого ответа. Сохранить возможность сравнить тексты, принять серверный или явно повторить свой поверх прочитанного. Для старого смешанного запроса с ошибкой 422 проверять повтор остальных полей через `saveWithoutRejected`. Восстановление настроек в конце сквозного теста также должно передавать актуальную исходную пару.
- [x] **Проверка.** Обновить контракт, повторить оба отбора, `cargo test --locked -p mw-core --test settings --test documents` и `npx playwright test settings-documents.spec.ts` на свежей сборке. Подтвердить независимую запись телефона и отказ без потери набранного договора.
- [x] **Зафиксировать** «Защитить общие договоры от перезаписи с другого рабочего места».

## 7. Предпросмотр без записи

### 7.1. Передача карты через процесс рендеринга

**Файлы.** В `crates/mw-docs/src` изменить `job.rs`, `wire.rs`, `worker.rs` и `pool.rs`. Также `crates/mw-core/src/documents.rs`, `crates/mw-docs/tests/pool.rs`, `crates/mw-docs/tests/worker/job.rs`, `crates/mw-docs/tests/worker/worker.rs`, `crates/mw-server/tests/render_worker.rs`.

**Вход и выход.** `Job.include_regions: bool` по умолчанию ложь. `JobResult.editor_pages: Option<Vec<EditorPage>>` и одноимённое необязательное поле `Reply::Done`. Задача 1 даёт страницы, задача 3 — сведения о вынужденном смещении графики.

- [x] **Тест.** `editor_regions_through_worker` для одного заказа с собственным кодом, обычного PDF и старого ответа.

```rust
assert_eq!(worker.editor_pages, local.editor_pages);
assert_eq!(worker.editor_pages.as_ref().unwrap().len(), worker.page_count);
assert_eq!(compilations, 1);
assert!(ordinary.editor_pages.is_none());
```

- [x] **Первый запуск.** `cargo test --locked -p mw-docs --test worker editor_regions` выявляет отсутствие полей в результате.
- [x] **Реализация.** В `run_job_with_fonts` выбирать сборку карты только для PNG одного черновика без отбора страниц. Собрать её до передачи `Rendered` на экспорт, сохранив лимиты страниц, растра, времени, длины кадра и порядок бинарных кадров. При неоднозначных метках пропускать область. Ограничить результат 4096 областями на страницу, при превышении вернуть страницу без целей с объяснением в редакторе. Не добавлять тексты в `Debug`. Сохранить обработку старого ответа без карты.
- [x] **Проверка.** `cargo test --locked -p mw-docs --test worker --test pool` и `cargo test --locked -p mw-server --test render_worker` проходят, включая отказ и повтор после остановки процесса. Для обычной печати поле отсутствует.
- [x] **Зафиксировать** «Передавать координаты предпросмотра через процесс Typst».

### 7.2. Запрос редактора и общие условия

**Файлы.** В `crates/mw-core/src` изменить `document_templates.rs` и `documents.rs`. В `crates/mw-api/src` — `dto.rs`, `contract.rs`, `routes/mod.rs`, `routes/document_templates.rs` и `routes/documents.rs`. Тесты в `crates/mw-api/tests/documents/document_templates.rs`, `crates/mw-core/tests/document_templates.rs`, `crates/mw-core/tests/documents/documents.rs` и `crates/mw-core/tests/settings/logo.rs`. В `apps/ui/src/lib/api` — `document-templates.ts` и `document-templates.test.ts`.

**Вход и выход.** Сохранить `DocumentRequest.draft: Option<Template>`. В `TemplatePreview` и `DocumentRequest` добавить `include_regions: bool` и `terms_draft: Option<TermsDraft>`, где `TermsDraft { group: TermsGroup, value: TermsValue }`. В `DocumentFile` и `DocumentPages` вывести `editor_pages` из задачи 7.1. Новый `GET /api/v1/document-terms` вызывает `Core::document_terms(&self, actor: &Actor) -> Result<DocumentTermsInfo, CoreError>`. Ответ содержит `file_version: u32`, `standard: TermsValue`, `intake_kinds: Vec<DocumentKind>`, `issue_kinds: Vec<DocumentKind>`, `has_custom_code: bool`. Клиент `getDocumentTerms(): Promise<DocumentTermsInfo>`.

- [x] **Тест.** `editor_preview_is_read_only` проверяет версию, реальный путь печати, права и чужой заказ. Подставить условия выдачи в произвольный акт приёма, добавить исходные условия приёма в другой блок.

```rust
assert_eq!(response.body["editor_pages"].as_array().unwrap().len(), response.body["pages"].as_array().unwrap().len());
assert_eq!(response.headers["cache-control"], "private, no-store");
assert_eq!(after.template, before.template);
assert_eq!(after.version, before.version);
assert_eq!(after_settings, before_settings);
assert_eq!(without_right.status, 403);
```

- [x] **Первый запуск.** `cargo test --locked -p mw-api --test documents editor_preview` отклоняет новые поля запроса.
- [x] **Реализация.** Проверять право настроек и существующие права заказа до получения его данных. Только в `Core::export_document` для разрешённого черновика PNG после `prepared` переопределять выбранную пару значений в локальном `DocumentData`. При передаче без шаблона, для PDF или для пачки отклонять новые параметры. Не принимать произвольную карту настроек. Ошибку кода черновика вернуть автору без подмены стандартом. Для обычного экспорта сохранить поведение.
- [x] **Сведения о договорах.** Защитить новый GET тем же правом на настройки. Для каждой действующей модели извлечь прямые ссылки в поддерживаемых строках через `field_by_placeholder`. Свой код учитывать отдельным флагом. Не читать заказы, не возвращать текст чужих шаблонов. Предусмотреть `no-store` и возврат старого режима при 404. При ошибке прав не повторять запрос обходным способом. Сгенерировать контракт.
- [x] **Проверка.** Повторить отбор, `cargo test --locked -p mw-api --test documents --test stack` и `npm run test -- document-templates.test.ts`. Из двух договоров меняется только выбранный, число изображений и карт совпадает. Запрос по старому контракту успешно возвращает обычную картинку.
- [x] **Зафиксировать** «Показывать несохранённый договор и области бланка в редакторе».

## 8. Список актов и правка общего договора

**Файлы.** Изменить `apps/ui/src/routes/(app)/settings/+layout.svelte` и `apps/ui/src/routes/(app)/settings/documents/+page.svelte`. В `apps/ui/src/lib/settings` создать `DocumentTerms.svelte` и `document-terms.svelte.ts`. Изменить `apps/ui/src/lib/i18n/ru.ts`, `apps/ui/src/lib/settings/documents-settings-page.test.ts` и `apps/ui/e2e/settings-documents.spec.ts`.

**Вход и выход.** На основе задач 6–7 создать `createDocumentTerms(group: TermsGroup, initial: TermsValue)` с методами `preview(value: TermsValue): void`, `save(): Promise<boolean>` и `cancel(): void`. Использовать эту же логику в задаче 12. Предпросмотр восстановления типового текста до подтверждения локален.

- [x] **Тест.** `acts_first_on_document_settings` проверяет порядок и доступность на широкой и узкой раскладках, право чтения, раскрытый договор, ошибку предыдущей записи и отмену восстановления.

```ts
expect(actRows).toHaveLength(5)
expect(firstActTop).toBeLessThan(termsTopOnNarrowScreen)
expect(lockedEditButtons).toHaveLength(0)
expect(restoreWrites).toHaveLength(0)
```

- [x] **Первый запуск.** `npm run test -- documents-settings-page.test.ts` показывает прежний порядок карточек.
- [x] **Реализация.** Расширить `.content` только для документов по примеру чек-листов. Сначала пять актов с «Образец» и «Изменить», затем наклейки и калибровка. Справа сворачиваемые реквизиты, оба договора, запчасть клиента, ссылки и логотип. Использовать `display`, `data-width` и существующие токены. Сохранить автозапись остальных настроек и `flush()` при переходах. В сквозных тестах открывать соответствующий раздел перед вводом, чтобы не обращаться к скрытым полям. В договоре показывать тип оформления и область применения. «Вернуть типовой текст» берёт `standard` из GET задачи 7.2. Предупредить о тарифах, дать просмотреть и отменить.
- [x] **Проверка.** Повторить отбор и `npx playwright test settings-documents.spec.ts`. На широком экране все пять строк доступны сразу при стандартном масштабе. Без права изменения остаётся образец. При раскрытии договоров сохраняется доступ к списку. Восстановление записывает только выбранную группу.
- [x] **Зафиксировать** «Показывать акты первыми и раскрывать общие настройки по запросу».

## 9. Черновик и одно подтверждение

**Файлы.** В `apps/ui/src/lib/templates` создать `sheet-draft.svelte.ts` и `sheet-draft.test.ts`, изменить `editor.svelte.ts`, `editor.test.ts` и `TemplateEditor.svelte`. Подключить в `apps/ui/src/routes/(app)/templates/[kind]/+page.svelte`. Использовать текущие `apps/ui/src/lib/app/entity-editor.svelte.ts` и `apps/ui/src/lib/navigation/leave-guard.svelte.ts`.

**Вход и выход.** `SheetDraft` хранит тип операции `template | terms`, исходную версию, выбранный `BlockPath`, копию модели или `TermsDraft`, `revision`, `validatedRevision` и состояние записи. `createSheetDraft(editor: TemplateEditor): SheetDraft` даёт методы `stage(next: Template): void`, `stageTerms(next: TermsDraft): void`, `validate(revision: number, valid: boolean): void`, `confirm(): Promise<boolean>` и `cancel(): void`. Для шаблона добавить `TemplateEditor.saveDraft(next: Template, expectedVersion: number): Promise<void>`.

- [x] **Тест.** `sheet_draft_is_one_write` перемещает объект 30 раз, ждёт дольше интервала автосохранения, подтверждает результат со старым и новым номером. `sheet_draft_conflict` меняет шаблон со второго рабочего места.

```ts
expect(api.saveTemplate).not.toHaveBeenCalled()
expect(await draft.confirm()).toBe(false) // проверена другая ревизия
draft.validate(draft.revision, true)
expect(await draft.confirm()).toBe(true)
expect(api.saveTemplate).toHaveBeenCalledTimes(1)
expect(api.saveTemplate).toHaveBeenCalledWith(kind, moved, initial.version)
```

- [x] **Первый запуск.** `npm run test -- sheet-draft.test.ts editor.test.ts` выявляет прежнюю немедленную запись либо отсутствие черновика.
- [x] **Реализация.** Перед началом дождаться успешного `editor.flush()`. Каждый новый ввод увеличивает ревизию. До ✓ не вызывать `edit` и не пополнять историю. По ✓ использовать `ed.run(action, { expectedVersion })` из существующего редактора записи. Без этого аргумента действие может повториться на новой чужой версии. При успехе через единый путь обработки ответа добавить ровно один шаг истории. Исключить двойное добавление через `catchUp`. Режимы Undo и Redo работают только с подтверждёнными изменениями шаблона. Один запрос в работе, повторное ✓ недоступно. Для общей группы вызвать сохранение из задачи 8 отдельно, без шага истории шаблона.
- [x] **Выход и ошибки.** Включить черновик в проверку ухода. При навигации, выборе другого заказа или элемента, импорте, сбросе, смене готового варианта и закрытии предложить «Сохранить», «Отменить правку», «Остаться». Для закрытия вкладки использовать штатное предупреждение браузера. Ошибка сети, 409 или 422 сохраняет ввод. Не отправлять неподтверждённое при уничтожении компонента, выходе или смене пользователя. Повтор после потерянного ответа не порождает вторую версию одинаковой модели.
- [x] **Проверка.** Повторить отбор, проверить отмену, конфликт, двойной щелчок по ✓, Undo и Redo, отсутствие записи при Esc и отказе проверки. Для старого режима редактора и наклеек сохранить прежнее поведение.
- [x] **Зафиксировать** «Сохранять проверенную правку листа одним действием».

## 10. Изображение и доступные области

**Файлы.** В `apps/ui/src/lib/templates` создать `SheetPage.svelte`, `sheet-geometry.ts`, `sheet-geometry.test.ts` и `SheetPage.test.ts`. Изменить `TemplatePreview.svelte`, `TemplatePreview.test.ts`, `TemplateEditor.svelte` и `preview-queue.test.ts`. Использовать `preview-queue.ts` и `apps/ui/src/lib/print/pages.ts`.

**Вход и выход.** `SheetPage` получает `src: string`, `page: EditorPage`, `revision: number`, `enabled: boolean` и обработчик `onselect(region: EditorRegion): void`. `toSheetPoint(clientX: number, clientY: number, bounds: DOMRectReadOnly, page: EditorPage): { x: number, y: number }` возвращает миллиметры. `sameTarget(a: EditorRegion, b: EditorRegion): boolean` связывает части с общими путём, частью и исходным номером строки. Роли учитываются при показе и фильтрации.

- [x] **Тест.** `map_scales_with_the_visible_image` проверяет картинку 594 × 420 CSS-пикселей со смещением (10, 20). `late_preview_cannot_replace_current` доставляет ответы в обратном порядке, затем меняет заказ и отменяет ввод до окончания декодирования PNG.

```ts
expect(toSheetPoint(307, 230, bounds, page)).toEqual({ x: 148.5, y: 105 })
expect(sameTarget(service, client)).toBe(true)
expect(sameTarget(service, nextRow)).toBe(false)
expect(selectedRevision).toBe(currentRevision)
expect(staleButtons).toHaveLength(0)
```

- [x] **Первый запуск.** `npm run test -- sheet-geometry.test.ts SheetPage.test.ts TemplatePreview.test.ts` выявляет отсутствие целей поверх картинки.
- [x] **Реализация.** Включить `include_regions` только для поддерживаемых актов. Использовать очередь с одним активным запросом и существующей задержкой 400 мс. Связать запрос с номером черновика, заказом, видом и параметрами печати. После загрузки PNG повторно проверить актуальность и поменять картинки и карты вместе. Освобождать старые `blob:`. При ошибке оставить видимым предыдущий лист с признаком устаревания, заблокировать его цели и ✓. При отсутствии поддержки использовать прежний просмотр и список блоков.
- [x] **Интерфейс.** Разместить доступные кнопки поверх видимой картинки в долях ширины и высоты, рамку SVG исключить из попаданий. Считать позицию через `img.getBoundingClientRect()`, исключить подпись страницы и поля контейнера. Выбирать самую конкретную часть, родителя — через список. Включить масштаб и «Вписать», клавиатурный фокус и выделение обеих видимых копий. Список и свойства раскрывать рядом с листом или отдельной панелью на узком экране.
- [x] **Проверка.** Повторить отбор и `npm run test -- preview-queue.test.ts`. Проверить 75, 100 и 150 %, прокрутку, разные размеры страниц, пропущенный ответ, отмену, ошибку и повтор. Масштаб не меняет модель и не требует нового расчёта Typst.
- [x] **Зафиксировать** «Выделять части обоих экземпляров по разметке печатного листа».

## 11. Мышь, стрелки и размещение блоков

**Файлы.** В `apps/ui/src/lib/templates` создать `sheet-move.ts`, `sheet-move.test.ts` и `SheetActions.svelte`. Изменить `SheetPage.svelte`, `ops.ts`, `ops.test.ts`, `keys.ts`, `BlockList.svelte`, `Properties.svelte`, `props/ColumnsProps.svelte`, `props/FieldsProps.svelte`. Тесты интерфейса в `apps/ui/e2e/template-editor.spec.ts`.

**Вход и выход.** `moveOnSheet(model: Template, target: EditorRegion, destination: SheetDestination): MoveResult`. `SheetDestination` различает свободную позицию в участке, место вставки в потоке и индекс строки. `MoveResult` — либо `{ ok: true, model: Template, path: BlockPath }`, либо `{ ok: false, reason: 'outside' | 'overlap' | 'unsupported' }`. `arrowStep(key: string, shift: boolean): { dx: number, dy: number } | null`.

- [x] **Тест.** `move_only_changes_the_draft` двигает QR из правой копии влево, переставляет строку через скрытую строку и сдвигает заголовок. Проверить графику в другом участке и выход за линию разреза.

```ts
expect(arrowStep('ArrowLeft', false)).toEqual({ dx: -0.5, dy: 0 })
expect(arrowStep('ArrowDown', true)).toEqual({ dx: 0, dy: 1 })
expect(outside).toEqual({ ok: false, reason: 'outside' })
expect(overlap).toEqual({ ok: false, reason: 'overlap' })
expect(original).toEqual(beforeGesture)
```

- [x] **Первый запуск.** `npm run test -- sheet-move.test.ts ops.test.ts` выявляет отсутствие перемещения в физических единицах.
- [x] **Реализация.** Использовать Pointer Events, `setPointerCapture` и локальный контур на каждом кадре. Вычислять дельту от начала жеста, округлять итог до 0,1 мм. Сохранять X относительно начала выбранной половины, Y относительно текущего участка. Для новой позиции переместить блок через `moveBlock`, при необходимости создать участок с пустой текстовой колонкой. Не копировать объект в соседнюю половину. Перенос между участками сохраняет размеры, `CopyFilter` и источник ссылки. При `pointercancel` восстановить снимок начала жеста.
- [x] **Поток.** Для текста и таблицы корректировать `before_mm` и боковые отступы, на пересечении соседней границы показать линию вставки и поменять порядок. Для строки — переместить её по исходным индексам в своей таблице. Проверить `canMove`, `keys` и запрет вложенных колонок. Не разрешать обычной сортировке в списке сломать типы двух колонок участка. Пересечение картинок, выход на разрез и конфликт, обнаруженный после пересчёта, блокируют ✓ с понятной причиной.
- [x] **Проверка.** Повторить отбор и `npx playwright test template-editor.spec.ts --grep 'перемещение на листе'`. Для мыши, стрелок, Shift и Esc подтвердить ноль PUT до ✓, один PUT после, одинаковый сдвиг обеих половин, сохранность после повторного открытия и отмену за один шаг. Внутри поля ввода стрелки сдвигают каретку.
- [x] **Зафиксировать** «Перемещать изображения и текстовые блоки мышью и стрелками».

## 12. Правка надписей, договора и оформления

**Файлы.** В `apps/ui/src/lib/templates` создать `sheet-text.ts`, `sheet-text.test.ts` и `InlineField.svelte`. Изменить `TemplateEditor.svelte`, `SheetPage.svelte`, `Properties.svelte`, `props/block-props.svelte.ts`, `props/TextProps.svelte`, `props/FieldRowProps.svelte`, `props/SignaturesProps.svelte`, `TemplateFileMenu.svelte` и `insert.ts`. Тесты в `apps/ui/e2e/template-editor.spec.ts` и `apps/ui/src/lib/templates/TemplatePreview.test.ts`.

**Вход и выход.** `resolveText(model: Template, target: EditorRegion, fields: readonly DocumentField[]): TextTarget | null` возвращает исходное выражение, целевую часть, доступные группы и вид правки `template | terms`. `replaceText(model: Template, target: TextTarget, value: string): Template` изменяет ровно одну часть. Подстановки распознавать по полям сервера с учётом регистра и е/ё. Источник значения всегда модель или `getSettings()`, без извлечения текста из изображения.

- [x] **Тест.** `inline_edit_uses_source` проверяет две одинаковые подписи, скрытую строку перед выбранной, два вида договора в одном блоке и одиночную подстановку выдачи в акте приёма.

```ts
expect(valueTarget.source).toBe('{клиент.фио}')
expect(single.group).toBe('issue')
expect(mixed.mode).toBe('template')
expect(mixed.groups).toEqual(['intake', 'issue'])
expect(editedRows[2]?.label).toBe('Комплект')
expect(editedRows[2]?.value).toBe(originalRows[2]?.value)
```

- [x] **Первый запуск.** `npm run test -- sheet-text.test.ts TemplatePreview.test.ts` выявляет отсутствие адресной правки.
- [x] **Реализация.** Двойной щелчок или Enter открывает `input` либо `textarea` на месте. Строки таблицы, заголовок, приписка и обе подписи идут в `draft.stage`. Выводить пример значения отдельно от подстановки. Панель свойств для активной правки использует тот же черновик, включая кегль, начертание, рамку, интервалы и выравнивание. Скрытый элемент доступен через список. Для `TypstCode` открыть существующий редактор с диагностикой блока. Не конвертировать вручную написанный код в поля.
- [x] **Договор.** Одна подстановка без постороннего текста открывает соответствующую группу через `stageTerms`. Для смешанных выражений оставить локальную правку и отдельный выбор общего договора. Показать по данным задачи 7.2 затронутые виды и возможные обращения из кода. Передавать в предпросмотр `terms_draft` только для выбранной группы. При ✓ обновить группу через задачу 8, повторно получить актуальный вид. Не включать текст заказа в сохранённую модель, журнал, URL, экспорт или локальное хранилище.
- [x] **Проверка.** Повторить отбор и `npx playwright test template-editor.spec.ts`. Доработать сценарий `leaving_right_after_typing_saves_the_template_first` с учётом двух режимов. У черновика листа проверять сохранение только при явном выборе, Esc, уход и ошибку сети. У прежней правки вне черновика сохранить тест автозаписи. Для общего договора только PATCH, для шаблона только PUT, для отмены ни одного из них.
- [x] **Зафиксировать** «Редактировать текст и оформление на листе с сохранением подстановок».

## 13. Совместимость файлов и баз

**Файлы.** `apps/ui/src/lib/templates/TemplateFileMenu.svelte`, `apps/ui/src/lib/templates/file.ts`, `apps/ui/src/lib/templates/TemplateFileMenu.test.ts`, `apps/ui/e2e/template-editor.spec.ts`, `crates/mw-core/tests/backups_restore.rs`, `crates/mw-core/tests/document_templates.rs` и `crates/mw-core/tests/transfer.rs`.

**Вход и выход.** `TemplateFile::new(template: Template) -> TemplateFile`, `readTemplateFile(kind: DocumentKind, text: string): Promise<FileRead>` и существующие экспорт, импорт и сброс. В файле хранится подтверждённая модель с параметрами из задачи 2. Ссылки на настройки получателя остаются ссылками. Сама база инициализируется по задаче 5.

- [x] **Тест.** `act_file_preserves_layout` перемещает логотип, подтверждает, открывает другой черновик, проверяет экспорт, импорт, отмену и повторное открытие. `act_terms_survive_restore` сохраняет пустые условия после миграции, меняет их и восстанавливает копию. Сравнить новую и старую копии отдельно.

```ts
expect(exported.format_version).toBe(7)
expect(exported.template).toEqual(confirmed)
expect(JSON.stringify(exported)).not.toContain(sampleClientName)
expect(reopened.template).toEqual(confirmed)
```

- [x] **Первый запуск.** `npm run test -- TemplateFileMenu.test.ts` проверяет, что незавершённое перемещение не уходит через прежний путь сохранения перед экспортом. `cargo test --locked -p mw-core --test backups_restore act_terms` фиксирует исходное состояние восстановления.
- [x] **Реализация.** Перед обменом файлом предложить завершить активную правку. Загружать модель в предпросмотр, записывать после подтверждения. Сохранить отказ для другого вида документа, неподдерживаемой версии, неверного JSON и слишком большого файла. Не менять существующую модель при отказе. После сброса к стандарту использовать действующие настройки мастерской, без сброса текста договора.
- [x] **Проверка.** Повторить отбор, `cargo test --locked -p mw-core --test document_templates --test transfer` и сценарии обмена файлами в обоих браузерах. В тесте резервного копирования использовать существующий `envs()` на базе `all_backends()`, для файлового восстановления штатный путь SQLite. Для PostgreSQL отдельно проверить перенос и открытие базы, явно указать, если восстановление архива PostgreSQL не проверено. Проверить непустой HTML, отсутствующий ключ в базе до миграции и намеренную пустоту после неё.
- [x] **Зафиксировать** «Сохранять положение элементов при обмене файлами и восстановлении».

## 14. Дополнительные листы и прямая печать

**Файлы.** `crates/mw-docs/src/{job,wire,worker,pool}.rs`, `crates/mw-core/src/documents.rs`, `crates/mw-api/src/dto.rs`, `crates/mw-api/src/routes/documents.rs`, `apps/desktop/src-tauri/src/network/relay.rs`, `apps/ui/src/lib/api/{client,documents}.ts`, `apps/ui/src/lib/print/print.svelte.ts`, `apps/ui/src/lib/print/DocumentPreview.svelte`, `apps/ui/src/lib/templates/TemplatePreview.svelte`, `apps/ui/src/lib/i18n/ru.ts`. Тесты в `crates/mw-docs/tests/worker/job.rs`, `crates/mw-api/tests/documents/documents.rs`, `apps/ui/src/lib/api/{client,documents}.test.ts` и `apps/ui/src/lib/print/{DocumentPreview,print}.test.ts`.

**Вход и выход.** `split_acts: u32` — количество исходных документов с фактической раскладкой `TwoAcross` и числом страниц больше одной до отбора страниц. Передать через `JobResult`, `Reply::Done`, `DocumentFile`, `DocumentPages` и HTTP-заголовок `X-MW-Split-Acts` в PDF. Интерфейс читает `splitActs?: number` у `DocumentPdf`. Отсутствие заголовка разрешено.

- [x] **Тест.** `split_acts_count_original_documents` берёт один короткий акт и один с 1000 словами, затем только первую страницу длинного. `direct_print_warns_once` проверяет, сколько раз было отправлено задание.

```rust
assert_eq!(batch.split_acts, 1);
assert_eq!(first_page.page_count, 1);
assert_eq!(first_page.split_acts, 1);
assert_eq!(one_client.split_acts, 0);
assert_eq!(sheet_per_copy.split_acts, 0);
```

- [x] **Первый запуск.** `cargo test --locked -p mw-docs --test worker split_acts` выявляет отсутствие счётчика. `npm run test -- print.test.ts DocumentPreview.test.ts` выявляет отсутствие предупреждения.
- [x] **Реализация.** В `run_job_with_fonts` использовать `job.options.layout(&job.template)` до `merge` и `export_rendered`. Считать по одному на исходный акт, независимо от числа продолжений. Одиночная выдача PDF и `batch_document` должны передать заголовок без изменения содержимого и имени файла. Для PNG взять счётчик из той же компиляции. Сохранить старые ответы без поля, предупреждения об ошибке шаблона, особые правила наклеек и выбора страниц.
- [x] **Сетевое рабочее место.** В `apps/desktop/src-tauri/src/network/relay.rs` тест `split_acts_pdf_response_header` проверяет `assert_eq!(filtered["x-mw-split-acts"], "1")` для PDF и отсутствие заголовка в WebSocket. Из `apps/desktop/src-tauri` после сборки интерфейса выполнить `cargo test --locked split_acts_pdf_response_header`. До исправления заголовок отфильтрован. В `response_headers` разрешить для PDF одно корректное целочисленное значение, остальные правила оставить прежними. Повторить тест до успеха.
- [x] **Печать.** В `requestFile` прочитать необязательный счётчик. Для окна просмотра дать сообщение «Два экземпляра не поместились на одном листе» рядом с фактическим числом листов. Возвращать из `send` число разнесённых актов после успешной передачи. У одиночной печати дополнить уведомление. В `printBatch` накапливать результат по отправленным заказам, в `showBatchResult` показать один итог. Прямую печать и получение единого PDF для пачки проверить отдельно. Не повторять приём, выдачу или отправку задания. Сохранить разницу между числом физических копий и числом экземпляров внутри макета.
- [x] **Проверка.** Перегенерировать контракт, повторить отбор и `cargo test --locked -p mw-api --test documents`. Проверить старый ответ, сохранение PDF, режим только для клиента, диапазон страниц, несколько копий и отказ при передаче через заглушку. Для режима Windows в тестах проверять повтор рендера в 300 dpi только при превышении лимита до отправки задания.
- [x] **Зафиксировать** «Предупреждать о переносе экземпляров на отдельные листы».

## 15. Сквозная проверка от редактора до PDF

**Файлы.** Сценарии `apps/ui/e2e/settings-documents.spec.ts`, `template-editor.spec.ts`, `print.spec.ts` и `bulk-print.spec.ts` в той же папке. Опереться на `apps/ui/e2e/support/api.ts`, `apps/ui/e2e/support/server.mjs`, `apps/desktop/src-tauri/src/print/cups.rs` и `apps/desktop/src-tauri/src/print/windows.rs`. В `docs/superpowers/plans/2026-12-27-acts-print-editor.md` отмечать только подтверждённые результаты. Сведения об обновлении договоров для следующего выпуска передать автору заметок, без выпуска в рамках этой работы.

**Вход и выход.** Результаты задач 1–14. Для каждого акта отдельно зафиксированы предпросмотр, PDF, повторное открытие и замер растра. Пользователь исключил бумажные пробы.

- [x] **Сначала сценарий.** `пять актов с полным договором` проходит от списка к каждому бланку, проверяет PNG, сохраняет сдвиг, повторно открывает редактор, выбирает заказ, когда это применимо, и скачивает PDF. `отмена перемещения не меняет печать` сравнивает подтверждённую модель и файл после Esc. Использовать `uniq()` и синтетические данные. При подготовке и завершении не оставлять изменённые общие настройки другой проверке.

```ts
expect(pages.width_mm).toBeCloseTo(297, 1)
expect(pages.height_mm).toBeCloseTo(210, 1)
expect(pages.pages).toHaveLength(1)
expect(pdfPageCount(pdf)).toBe(1)
expect(Math.abs(reopenedXmm - savedXmm)).toBeLessThanOrEqual(0.1)
```

- [x] **Проверить чувствительность.** На тестовых данных увеличить неисправность до 1000 слов. Одностраничное ожидание должно выявить перенос. Отдельно проверить положительное ожидание для этого сценария — предупреждение, сохранность всего текста и отсутствие наложений. В обычных примерах не ослаблять проверку одного листа.
- [x] **Автоматическая сверка на Mac.** Использовать актуальные сборки. Сверить новые и ранее полученные результаты по `AGENTS.md`. После изменений в общем клиенте API и соединении Tauri выполнить недостающие части [полного набора](../../development/testing.md#полный-набор). Команды ниже выполнять с учётом уже подтверждённых результатов. Тесты с данными обязаны пройти и на SQLite, и на PostgreSQL. Для macOS все работы локальные. Для Windows и Linux учитывать только подходящие результаты соответствующей ОС.

```sh
# Из корня, затем отдельно из apps/desktop/src-tauri после сборки интерфейса
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo check --locked --workspace
# В корне
cargo test --locked --workspace
# В apps/desktop/src-tauri исключить запрос к реальному оборудованию
cargo test --locked --workspace -- --skip the_real_lpstat_of_this_computer_lists_printers_without_error
```

```sh
# Из apps/ui. При полном прогоне второй вызов Playwright с отбором не нужен
npm run verify
npx playwright test
# Для повторной локальной проверки только затронутых сценариев
npx playwright test settings-documents.spec.ts template-editor.spec.ts print.spec.ts bulk-print.spec.ts
```

- [x] **Оценить PDF и экран.** Сравнить каждую половину на изображении предварительного просмотра в 110 dpi, в независимо открытом PDF и на растре для печати с учётом разрешения устройства. Проверить переносы, видимое окончание пункта 13, приписку, обе подписи, логотип, чтение штрихкода и QR. У пустого бланка штрихкод заказа отсутствует. Убедиться, что сопоставлены одни и те же настройки, модель и данные. Отдельно проверить однократный выбор клиента, копии, выбор страниц, пачку и возврат к стандарту при ошибке собственного кода.
- [ ] **Сверить на оборудовании.** Этот шаг исключён по просьбе пользователя. При отдельном согласовании провести пробы А4 в масштабе 100 % через штатные команды Tauri. На macOS и Linux — `lp`, на Windows — GDI. Записать ОС, модель принтера, разрешение, масштаб и замер каждого поля. Проверить центр разреза 148,5 мм, поля 6 мм, фактическое расстояние от подписей до нижнего края при настройке 0 мм и удобство ручного заполнения. Если конкретная ОС или принтер недоступны, так и записать. PDF не подтверждает результат на бумаге.
- [x] **Закрыть проверку файлов.** Дефект воспроизвести отдельным тестом в ответственном компоненте, исправить, повторить затронутые проверки. Сверить дисковое место и временные файлы по [порядку очистки](../../development/cleanup.md). Зафиксировать сценарии и фактические результаты сообщением «Проверить пять актов от редактора до печати».

### Лист результатов

Предпросмотр, PDF и растр проверены. На бумагу по просьбе пользователя не отправляли. Все замеры ниже относятся к файлам с вымышленными данными. Физические поля, масштаб и удобство заполнения от руки не проверены.

Для каждого вида [сценарий из списка актов](../../../apps/ui/e2e/settings-documents.spec.ts) открывает «Изменить», сдвигает код в правом экземпляре, сохраняет через ✓ и заново загружает страницу. Для четырёх видов затем выбирает заказ, для пустого бланка открывает образец. В Chromium и WebKit положение после открытия совпало с сохранённым в пределах 0,1 мм. Изображения редактора и обычного предпросмотра совпали побайтово.

| Акт | Предпросмотр 110 dpi | PDF | Повторное открытие | До низа листа на растре 600 dpi | Бумага |
| --- | --- | --- | --- | --- | --- |
| Приём | Две копии по 13 пунктов | 1 лист А4 | Штрихкод на 1 мм левее | 17,77 мм | Исключена по просьбе пользователя |
| Выдача | Две копии по 13 пунктов | 1 лист А4 | Штрихкод на 1 мм левее | 25,60 мм | Исключена по просьбе пользователя |
| Гарантийный приём | Две копии по 13 пунктов | 1 лист А4 | Штрихкод на 1 мм левее | 8,84 мм | Исключена по просьбе пользователя |
| Выдача после гарантийного ремонта | Две копии по 13 пунктов | 1 лист А4 | Штрихкод на 1 мм левее | 18,87 мм | Исключена по просьбе пользователя |
| Пустой бланк приёма | Две копии по 13 пунктов | 1 лист А4 | QR-код на 4 мм левее | 6,38 мм | Исключена по просьбе пользователя |

**Геометрия образцов.** До перемещения кодов независимо открыли каждый PDF и сверили с предпросмотром и растрами 300 и 600 dpi. Все пять страниц альбомные, 297 × 210 мм. Заданные поля сверху, слева и справа по 6 мм, снизу 0 мм. Между экземплярами 8 мм, разрез на 148,5 мм. Наибольшее отклонение при измерении растров 600 dpi составило 0,06 мм. В таблице приведено расстояние от последнего видимого штриха подписи до нижней кромки. Оно зависит от содержимого бланка.

В десяти экземплярах проверены логотип, весь текст до конца пункта 13, приписка и две подписи. Все 8 штрихкодов EAN-13 и 10 QR-кодов читаются. В стандартном пустом бланке нет номера и штрихкода заказа, поэтому QR-код можно передвинуть на его место. Сверка 4 502 слов и 416 областей не выявила пересечений или выхода за границы. Дополнительно проверены все четыре сочетания наличия логотипа и QR-кода для каждого акта.

**Длинное описание.** В четырёх формах добавили 1 000 слов в неисправность, в пустом бланке такой же текст дописали к договору. Для проверки временно потребовали один лист. [Сквозной сценарий](../../../apps/ui/e2e/print.spec.ts) в обоих браузерах обнаружил перенос. Каждый пример занял шесть страниц. На первых трёх размещён экземпляр сервиса слева, на следующих трёх — клиента справа. На 30 страницах сверены 14 330 слов и 392 области, порядок слов, приписка и подписи сохранены. Наложений не обнаружено. При переносе появляется предупреждение, в [общем PDF](../../../apps/ui/e2e/bulk-print.spec.ts) оно учитывает число исходных актов с переносом.

**Управление печатью.** Проверены один клиентский экземпляр, выбор страниц, количество копий, объединение заказов, возврат к стандарту при ошибке своего Typst-кода и отказ до печати. Отправку задания [из настольного приложения](../../../apps/desktop/src-tauri/src/print/) проверили с помощью заглушек. После [отмены движения клавишей Esc](../../../apps/ui/e2e/template-editor.spec.ts) подтверждённая модель, PNG, PDF и содержимое выгруженного шаблона сохраняются.

### Проверки по этапам

| Этапы | Что проверено |
| --- | --- |
| 1–3 | [Разметка листа](../../../crates/mw-docs/src/layout_tests/editor_regions.rs), [совместимость версий шаблона](../../../crates/mw-domain/src/document_template/tests/print.rs), [место для графики](../../../crates/mw-docs/src/layout_tests/act_band.rs) |
| 4–5 | [Пять бланков, суммы и продолжения](../../../crates/mw-docs/tests/render/acts.rs), [однократное заполнение](../../../crates/mw-db/src/migration/m20261227_000001_act_terms.rs) и [импорт условий](../../../crates/mw-core/tests/import.rs) |
| 6–7 | [Запись с двух рабочих мест](../../../crates/mw-api/tests/catalogs/catalogs.rs), [процесс рендеринга](../../../crates/mw-server/tests/render_worker.rs), [предпросмотр без записи](../../../crates/mw-api/tests/documents/document_templates.rs) |
| 8–10 | [Список и договоры](../../../apps/ui/e2e/settings-documents.spec.ts), [отзыв права](../../../apps/ui/e2e/settings-readonly.spec.ts), [одно подтверждение](../../../apps/ui/src/lib/templates/sheet-draft.test.ts), [координаты](../../../apps/ui/src/lib/templates/sheet-geometry.test.ts) и [запоздавшие ответы](../../../apps/ui/src/lib/templates/TemplatePreview.test.ts) |
| 11–13 | [Перемещения](../../../apps/ui/src/lib/templates/sheet-move.test.ts), [источник текста](../../../apps/ui/src/lib/templates/sheet-text.test.ts), [отмена и повтор обмена файлами](../../../apps/ui/src/lib/templates/TemplateFileMenu.test.ts) и [восстановление условий](../../../crates/mw-core/tests/backups/backups_restore.rs) |
| 14–15 | [Счётчик переносов](../../../crates/mw-docs/tests/worker/job.rs), [передача задания](../../../apps/ui/src/lib/print/print.test.ts), [акты в редакторе](../../../apps/ui/e2e/template-editor.spec.ts) и [лист результатов](#лист-результатов) |

Проверки выполнялись на Mac, с одноразовыми SQLite и PostgreSQL 17 и в двух движках Playwright. [Полный набор](../../development/testing.md#полный-набор) сверили по составу изменений. На этапе 14 прошли 2 067 проверок Rust, 406 Tauri, 4 575 Vitest и 1 726 сценариев Playwright. Для изменений после этого запускали затронутые проверки и сценарии на новых сборках. Отдельно учтён тест поиска на 20 000 вымышленных клиентов из этапа 5.

На этапе 15 прошли 380 проверок Rust, 25 Tauri, 286 Vitest и 194 разных сценария Playwright, по 97 в Chromium и WebKit. В это число входят 192 сценария на итоговой сборке и две проверки положения QR-кода до последней правки повтора выгрузки файла. Числа по этапам не суммируются, часть проверок повторялась.

Четыре пропуска по возможностям камер браузеров, вспомогательная выгрузка изображений, импорт рабочей папки, сетевой тест GitHub и запрос реального списка принтеров в число успешных проверок не вошли. Проверки Windows и Linux относятся к выпуску и в эти результаты не входят.

### Обновление договоров

При обновлении действующей базы, создании новой и импорте из старой MyWork 2 программа заполняет пустые условия приёма и выдачи [типовым текстом из 13 пунктов](../../../crates/mw-domain/src/act_terms_v1.txt). Каждую группу проверяет независимо. Отсутствие текста, пустая строка и строка из пробелов означают пустой договор. При обновлении непустые условия, включая HTML, и собственные шаблоны сохраняются. Если после обновления удалить условия, при следующем запуске они не появятся снова.

**Проверьте тарифы перед печатью актов.** В пункте 10 указано 10 рублей за день просрочки, в пункте 12 — 500 рублей за доставку телевизора, в пункте 13 — от 300 до 1 000 рублей за диагностику без ремонта. Суммы и формулировки можно изменить в разделе «Настройки → Документы и реквизиты», открыв «Условия приёма» или «Условия выдачи». В пункте 10 печатается `*Правила` со звёздочкой перед словом.

Общий договор открывается по отдельной подстановке. Если в шаблоне есть собственный текст или несколько подстановок, выражение правится в этом бланке, а общий договор выбирается отдельно.

В обоих новых актах выдачи строка «Списано» показывает сумму, которую мастерская решила не взыскивать с заказчика. При повторном формировании акта выдачи по исходному заказу в эту строку также входит сумма возврата по гарантии. При отмене возврата списание уменьшается на сумму отменённой операции. Обычный долг в строку «Списано» не входит. При нулевом списании строка скрыта. «Скидка» остаётся отдельной строкой. Расчёт сумм и надпись «Уступка» в прежних шаблонах сохранены.
