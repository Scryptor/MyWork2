# Этап 6. Импорт MyWork 2

> Перенос из MyWork 2 можно будет довести до конца после сбоя диска, питания или связи. Телефоны, числа с запятой и фотографии склада перестанут искажаться и пропадать, а отчёт назовёт всё, что не перенесено. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- Порядок из `docs/development/legacy-import.md`: сначала вымышленный пример, затем падающий тест, затем разбор. Пример кладите в `crates/mw-legacy/src/fixture.rs`. Если он сдвинул бы счётчики посторонних тестов, задайте его поверх фикстуры через `conversion_with_sql` или `conversion_with_files` из `crates/mw-legacy/src/test_support.rs`.
- Каталог `legacy/` только для чтения: по нему можно сверять поведение старой программы.
- Уже импортированные базы этап не исправляет. Исходные строки в них лежат в `legacy_rows`.
- Тесты `mw-legacy` с БД проверяют PostgreSQL только при заданной `MW_TEST_PG_URL`.

### 6.1. Установка файлов импорта переживает сбой

**Важность:** средняя · **Зависит от:** — · **Находки:** legacy-io-a-01, legacy-io-a-02, legacy-io-a-03, f-backup-import-09

**Где:** `crates/mw-legacy/src/files.rs:128-171` (`copy_hashing`), `:294-334` (`move_dir`, `copy_dir`), `:376-400` (`mark_pending`), `:432-442` (`write_mark`), `:472-558` (`place`); `crates/mw-legacy/src/lib.rs:333-341` (`import_folder_with`); `crates/mw-legacy/src/error.rs`; `crates/mw-core/src/import/reports.rs`; `crates/mw-core/src/backups/copy.rs:78-95` (`write_synced`).

**Что не так.**
- `move_dir` при любой ошибке `rename` копирует папку и удаляет исходную. Если в Windows открыт документ из `attachments/orders`, исходная папка удаляется частично, а `place` считает её унесённой. Каждый следующий запуск отказывает в установке, и фотографии импортированных заказов недоступны, хотя интерфейс обещает закончить перенос после перезапуска.
- PostgreSQL может зафиксировать транзакцию, а ответ на COMMIT потеряться. Импорт считает это отказом и удаляет подготовленные файлы. В базе остаются записи о вложениях без файлов.
- Файлы и отметка `.import-mark.json` не сбрасываются на диск. После отключения питания база уже новая, а фотографии или отметка могут оказаться пустыми.
- При замене убираются только `orders`, `stock` и `legacy`. Файлы прежних клиентов и логотип остаются в `attachments` и попадают в каждую копию, удалить их через программу нельзя.

**Решение.**

1. `move_dir`: копировать только при `ErrorKind::CrossesDevices` и `ErrorKind::ResourceBusy`. При других ошибках вернуть `LegacyError::Io`, ничего не копируя и не удаляя. Тогда прежняя папка цела, `matches_backup` при следующем запуске сходится, и `finish_staging` доводит установку.
2. Копирование в `move_dir`: если `to` нет, собирать копию в соседней папке `<имя>.partial` (остаток прошлой попытки сначала удалить) и затем переименовать. Если `to` уже есть, это пустая точка монтирования: копировать прямо в неё, а при ошибке убрать скопированное. Переименование поверх точки монтирования невозможно.
3. `place`: дописывать папку в `mark.moved`, только если `missing_or_empty(&old)`. Иначе вернуть `AttachmentsNotEmpty(old)`.
4. Клиенты и логотип: константа `REPLACED_DIRS: [&str; 2] = ["clients", "logo"]` рядом с `IMPORT_DIRS`. `mark_pending` при замене записывает в `previous` и их. `place` обрабатывает их после установки новых папок и до удаления отметки: папку, совпавшую с копией, уносит в `.previous`. Несовпадение с копией или ошибка переноса дают только `cleanup_warning`, папка остаётся на месте. Иначе файл клиента, добавленный после неудачной установки, навсегда заблокировал бы фотографии заказов. `occupied_import_dir` не меняется.
5. Запись на диск: в `copy_hashing` вместо `flush` вызвать `sync_all` с той же фатальной ошибкой. `write_synced` сделать `pub` и реэкспортировать из `mw_core::backups`, `write_mark` перевести на неё. На Unix сбросить созданные папки после копирования, папку импорта после отметки и `attachments` перед удалением отметки. Ошибка сброса папки — `tracing::warn!`, импорт продолжается.
6. Неизвестный исход COMMIT: в ядре `pub async fn legacy_import_recorded(&self, actor: &Actor, staging: &str) -> Result<bool, CoreError>`. Метод проверяет права импорта, открывает `begin_write()` (он дождётся конца прежней транзакции) и сравнивает `report["staging"]` последней записи `legacy_imports` с именем папки.
7. Решение о папке — в `lib.rs`: `async fn settle_failed_write(core: &Core, actor: &Actor, staging: Staging, error: CoreError) -> LegacyError`. Проверять исход только при `CoreError::Db`.
   - `Ok(false)` и ошибки других видов: папка удаляется, как сейчас.
   - `Ok(true)` или сбой самой проверки: папка с отметкой остаётся (новый `Staging::keep()`), возвращается `LegacyError::OutcomeUnknown { staging: PathBuf, source: CoreError }` с текстом «Связь с базой прервалась во время записи, итог переноса неизвестен. Перезапустите сервер: он закончит установку файлов или уберёт их. Затем проверьте список прошлых импортов». Перезапуск нужен и при `Ok(true)`: настройки в памяти сервера остались прежними.
   - `run_import` в `crates/mw-api/src/routes/legacy_import.rs` берёт подробность для журнала из `source` через `error_detail`.

**Не менять:** формат `StagingMark`, папки `attachments/workfiles` и `attachments/drafts`, правило «файлы, появившиеся после импорта, не трогать» (`resume_never_moves_folders_written_after_the_import`), запись резервных копий.

- [x] Тест `#[cfg(unix)] a_locked_old_folder_is_retried_at_the_next_start` в `files.rs`: `orders/1/old.jpg` совпадает с полной копией, у `orders` права 0555. `place` возвращает ошибку, `old.jpg` на месте, `.previous/orders` нет, `moved` пуст. После возврата прав `finish_staging` относит папку к `placed`, на месте `orders/1/new.jpg`. При запуске от root пропустить по образцу пробы записи в `crates/mw-legacy/tests/from_interface.rs`.
- [x] Тест в `files.rs`: `clients` отличается от копии — новые `orders` установлены, `clients` на месте, есть предупреждение.
- [x] Тест `unknown_commit_outcome_keeps_the_staging_folder` в `lib.rs`, `all_backends()`: имя папки есть в последнем импорте — папка остаётся и `finish_interrupted_imports` ставит файлы; имени нет — папка удалена; `CoreError::Validation` — папка удалена.
- [x] Расширить `replace_publishes_a_complete_verified_backup_before_wiping_the_database` (`crates/mw-legacy/tests/import.rs`): добавить `clients/1`, `copy.files` равно 6, после замены `clients/1/old.bin` и `logo/old.bin` отсутствуют, после восстановления дерево равно исходному.
- [x] Исправить `move_dir` и `place` (пункты 1–4).
- [x] Добавить сброс на диск (пункт 5). Временный файл отметки теперь `.import-mark.tmp`: поправить два теста, которые кладут на его место папку (`failed_final_mark_still_places_the_files`, `a_failed_mark_update_after_moving_an_old_folder_still_places_the_files`).
- [x] Добавить проверку исхода COMMIT (пункты 6 и 7).
- [x] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-core --test import`, `cargo test -p mw-api --test legacy_import`. Замерить перенос папки с 2 000 файлов по 1 МБ до и после сброса на диск и записать время в журнал. Ускорение сброса в задачу не входит.
- [x] Коммит: `Доводить установку файлов импорта после сбоя диска, питания и связи`

**Готово, когда** после занятого файла, обрыва COMMIT или перезапуска файлы импорта встают на место сами, а прежние файлы клиентов и логотип остаются только в копии.

### 6.2. Папки клиентов по ссылке и недоступные папки

**Важность:** средняя · **Зависит от:** — · **Находки:** legacy-io-a-04, legacy-io-a-05, legacy-io-a-06

**Где:** `crates/mw-legacy/src/folder.rs:45-67` (`SkippedEntry`, `LegacyFolder`), `:122-124` (`find_dir`), `:189-214` (`collect_tree`), `:217-327` (`scan_folder`); `crates/mw-legacy/src/convert/mod.rs:194-205` (`warn_skipped_entries`), `:369-421` (`stock_photo_plan`); `crates/mw-legacy/src/report.rs` (`warning_codes!`); `apps/ui/src/lib/i18n/ru.ts:148` (`importExplain`).

**Что не так.**
- Мастерская вынесла `ClientFiles` на другой диск и оставила точку соединения. `collect_tree` составляет список файлов, а `find_file` отклоняет каждый как лежащий вне папки. Проверка говорит «можно переносить», импорт завершается без единой фотографии, в отчёте тысячи строк «Файл не найден». То же с фотографиями склада, если ссылкой подключены `settings`, `settings/Stock` или `settings/Stock/Photos`.
- Фотографии в `settings/Stock/Photos`, на которые не ссылается таблица `Stock`, не переносятся и не называются. Они остаются после замены фото или удаления позиции в MyWork 2.
- Одна нечитаемая папка `ClientFiles/15/230` отменяет весь импорт, хотя нечитаемый файл даёт только предупреждение.

**Решение.**

1. `fn own_dir(root: &Path, segments: &[&str]) -> Result<Option<PathBuf>, LegacyError>` в `folder.rs`: идёт по сегментам через `find_child`. Папки нет — `None`. Сегмент — ссылка на недоступную папку или итоговая папка после `canonicalize()` лежит вне корня — новый `LegacyError::LinkedFolder(PathBuf)`: «Папка {путь} подключена ссылкой, файлы из неё перенести нельзя. Скопируйте её внутрь папки MyWork 2». Ссылка внутрь самой папки MyWork 2 допустима. В `scan_folder` так искать `ClientFiles` и `settings/Stock/Photos`. Ошибка сама попадёт в `FolderCheck.problem`, контракт для неё не меняется.
2. `SkippedEntry` получает `reason: SkipReason` (`Link` или `Unreadable(String)`). Если вложенную папку прочитать не удалось (целиком или при переборе), `collect_tree` добавляет её в пропущенные и идёт дальше. Ошибка чтения самой `ClientFiles` остаётся ошибкой. Нечитаемая `settings/Stock/Photos` — только пропуск: сейчас она импорт не останавливает. `warn_skipped_entries` для `Unreadable` пишет «Папка не прочитана, её файлы не перенесены: {причина}.», код прежний — `file_unreadable`.
3. `LegacyFolder.stock_photos: Vec<String>` — пути внутри `settings/Stock/Photos` через `/`, по алфавиту, тем же `collect_tree` (источник пропусков — `file`). В `convert_with` после `stock_photo_plan` добавить файлы, которых нет среди источников плана (сравнение без учёта регистра): `dest` — `legacy/Stock/Photos/<путь>`, `legacy_source` — `Stock.PhotoFile`, `legacy_key` — путь, `target: None`. Источник `Stock.Photo` не использовать: его читают `mw_db::backfill::legacy_stock_photos` и перенос склада.
4. Код `StockPhotosOrphan => ("stock_photos_orphan", Info, "Фото склада без позиции")` рядом с `ClientFilesOrphan`, одно предупреждение на файл. В `importExplain` — объяснение по образцу `client_files_orphan`. Число кодов в `codes_are_unique_and_levels_follow_the_table` увеличить на один (задача 2.2 тоже добавляет код).

**Не менять:** проверку границ в `find_file` и чтение текстов настроек через ссылку.

- [ ] Фикстура: `settings/Stock/Photos/unused.jpg` рядом с `abc123.jpg`. Счётчики файлов в тестах `mw-legacy` и `mw-api` вырастут на один (9 → 10, `c.files.len()` 10 → 11).
- [ ] Тесты в `folder.rs`, `#[cfg(unix)]`: `a_linked_client_files_folder_is_refused` (внешняя папка, недоступная ссылка и `settings/Stock/Photos` дают `LinkedFolder` с нужным путём) и `an_unreadable_subfolder_is_skipped_and_reported` (`ClientFiles/1/2` с правами 000: `1/1/ok.jpg` найден, пропуск с причиной есть; права вернуть, от root пропустить). `links_are_not_followed_but_reported` меняется только на новое поле `reason`.
- [ ] Тест в `crates/mw-legacy/tests/from_interface.rs`, `check_folder_explains_what_is_wrong`: для ссылки `ok == false`, `problem` содержит `ClientFiles`.
- [ ] Тест `stock_photos_without_an_item_are_kept_and_reported` в `crates/mw-legacy/tests/import.rs`, `all_backends()`: файл лежит в `attachments/legacy/Stock/Photos/unused.jpg`, строка `legacy_rows` без цели, одно предупреждение `stock_photos_orphan`, фото позиций по-прежнему в `attachments/stock/`.
- [ ] Исправление в `folder.rs` и `convert/mod.rs`, новый код и текст в `ru.ts`. В `docs/server-import.md`, раздел «До переноса», добавить, что папки, подключённые ссылкой, нужно скопировать внутрь.
- [ ] Обновить контракт: `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`.
- [ ] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-api --test legacy_import --test contract`, из `apps/ui` — `npm run check` и `npx vitest run src/lib/import`.
- [ ] Коммит: `Называть папки по ссылке и сохранять фото склада без позиции при импорте`

**Готово, когда** проверка папки отказывает с названием подключённой ссылкой папки, нечитаемая подпапка не мешает импорту, а лишние фотографии склада лежат в `attachments/legacy` и названы в отчёте.

### 6.3. Слитные номера телефонов

**Важность:** средняя · **Зависит от:** — · **Находки:** legacy-io-b-01

**Где:** `crates/mw-legacy/src/parse/phones.rs:8-18` (`PhoneSplit`), `:26-65` (`split_phones`), `:75-85` (`add_phone`), `:128-146` (`classify`); `crates/mw-legacy/src/convert/clients.rs:43-86` (`build_client`), `:124-132` (`merge_key`).

**Что не так.** MyWork 2 удаляла пробелы из телефона, поэтому два номера через пробел лежат в базе слитно. `classify` делит только 22 и 17 цифр. Поле «92112345679117654321» становится одним телефоном из 20 цифр, по первому номеру с 8 или +7 клиент не находится, и его заводят второй раз. Если последние 10 цифр склейки совпали с уже найденным номером, `add_phone` отбрасывает всю группу: второго номера нет ни в телефонах, ни в заметке, только в отчёте.

**Решение.**

1. В `classify` до остальных правил разбирать группу целиком слева направо: кусок с первой цифрой 7 или 8 — 11 цифр, с первой 9 — 10 цифр. Принимать разбиение, только если цифры исчерпаны без остатка, кусков не меньше двух и у каждого куска из 11 цифр вторая — 3, 4, 7, 8 или 9 (других кодов после 7 и 8 нет). Иначе действуют прежние правила по длине, включая 22 и 17 цифр. Проверка второй цифры нужна для городских номеров без восьмёрки: «8121234567» и «89211234567» слитно иначе дали бы выдуманный номер «81212345678». Такая группа остаётся целой в `unusual`, как сейчас.
2. Новое поле `PhoneSplit.clashing: Vec<String>` — нераспознанные группы, чей `phone_key` занят номером с другими цифрами. Добавить их в `phones` нельзя: `validate_client` отклонит повтор ключа и остановит импорт. Если нераспознанная группа встретилась раньше нормального номера с тем же ключом, номер занимает её место вместе с пометкой, а группа уходит в `clashing`. Исправить комментарий к `unusual`.
3. `build_client` дописывает `clashing` в ту же строку заметки «Ещё телефоны: …», что и номера сверх `MAX_CLIENT_PHONES`. В `unusual` эти группы уже есть, второй раз не добавлять.
4. `merge_key` учитывает `clashing`. Иначе второй заказ того же клиента присоединится к первому, и лишние цифры снова пропадут.

- [ ] Фикстура: телефон клиента 2 заменить на `892112345679117654321` (11 + 10 цифр). Вариант 22 цифр остаётся в `several_numbers_in_one_field`. В `v32_bundle_matches_the_fixture` добавить: у клиента 2 телефоны `89211234567` и `9117654321`.
- [ ] Тест `full_numbers_glued_without_separator` в `phones.rs`: «92112345679117654321» → `9211234567`, `9117654321`; «921123456789117654321» → `9211234567`, `89117654321`; «891176543219211234567» → `89117654321`, `9211234567`; три слитных номера по 11 цифр → три номера; `unusual` пуст, `reshaped` истинно. «89211234567,891176543219211234567» → `89211234567`, `89117654321`. «37529123456789» и «812123456789211234567» остаются одним номером в `unusual`.
- [ ] Тест `a_glued_group_with_a_taken_key_goes_to_the_note` в `convert/mod.rs` через `conversion_with_sql`: «89211234567,10009211234567» и те же группы в обратном порядке дают телефон `89211234567`, группу `10009211234567` в заметке и `phone_unusual`.
- [ ] Исправление. Дополнить таблицу длин и правило дублей в `docs/superpowers/plans/2026-11-12-03-legacy-import.md` и текст `phone_unusual` в `apps/ui/src/lib/i18n/ru.ts` (в заметку попадает и группа цифр, которую не удалось разделить).
- [ ] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-api --test legacy_import`, из `apps/ui` — `npx vitest run src/lib/import`.
- [ ] Коммит: `Разделять слитные номера телефонов при импорте MyWork 2`

**Готово, когда** клиент со слитным полем находится по каждому из своих номеров, а неразобранная группа цифр видна в его заметке.

### 6.4. Запятые в списках и справочниках

**Важность:** средняя · **Зависит от:** — · **Находки:** legacy-io-b-02, legacy-convert-a-01

**Где:** `crates/mw-legacy/src/parse/lists.rs:44-79` (`dictionary_item`, `is_separator`, `split_list`); `crates/mw-legacy/src/convert/dictionaries.rs:140-199` (`merge`); для справки `crates/mw-core/src/dictionaries.rs:188-202` (`check_value`).

**Что не так.**
- Запятая внутри числа считается разделителем. «Замена АКБ 3,7 В — 1500,50 руб.» превращается в карточке и акте в «Замена АКБ 3, 7 В — 1500, 50 руб.», а в справочник работ попадают «Замена АКБ 3» и «50 руб».
- Строка файла списка берётся в справочник целиком, хотя значения с запятой в нём запрещены. «Не бит, не крашен» из `sostoyaniePriema.txt` стоит рядом с «Не бит» и «не крашен» из заказов, её счётчик всегда нулевой, а переименовать её с запятой нельзя.

**Решение.** Правило одно для заказов и файлов: запятая, у которой с обеих сторон ASCII-цифры, не разделитель.

1. `split_list` делит по этому правилу. Текст заказа сохраняет запятую: «АКБ 3,7 В».
2. Новая `pub(crate) fn dictionary_items(text: &str) -> Vec<String>` в `lists.rs`: делит по запятым тем же правилом, к каждому пункту применяет `dictionary_item`, оставшуюся десятичную запятую заменяет точкой («АКБ 3.7 В»), пустые отбрасывает. С точкой значение проходит `check_value` и не теряется. Знак «/» внутри строки не делит.
3. `merge` у полей-списков использует `dictionary_items` вместо `list_items` и для текстов заказов, и для строк файла. Если строка файла дала больше одного пункта, части без букв отбросить через `is_value`. Порядок, выбор написания и отсев повторов прежние.
4. `ListedValues::offered` не менять: целые строки нужны для разбора склеенной комплектности.
5. Дополнить правило в `docs/superpowers/specs/2026-11-11-mywork3-crossplatform-design.md` (пункт «Поля-списки»), описания модулей `lists.rs` и `dictionaries.rs` и комментарий `list_items` в `crates/mw-domain/src/dictionary.rs`: импорт им больше не пользуется.

**Не менять:** поведение `mw_domain::dictionary::list_items`. Ему следуют счётчик использования, переименование и интерфейс.

**Решение владельца:** карточка MyWork 3 делит комплектность и состояние по каждой запятой, поэтому «АКБ 3,7 В» там показывается двумя пунктами, а после правки этого поля получит пробел. Оставить запятую, как в старой базе, или записывать в этих двух полях точку («3.7»)? По умолчанию: запятая остаётся, текст заказа и акта совпадает со старым.

- [ ] Фикстура: у заказа 6 `vipolnenie_raboti` — «Замена АКБ 3,7 В». Счётчики справочника после исправления не меняются. В `list_fields_take_the_form_of_mywork3` проверить, что у заказа 6 этот текст сохранился.
- [ ] Тест `a_decimal_comma_is_not_a_separator` в `lists.rs`: `list_text(WorkDone, "Замена АКБ 3,7 В\r\nЧистка")` равно «Замена АКБ 3,7 В, Чистка»; «Трещина 1,5 см,скол» → «Трещина 1,5 см», «скол»; «Чехол,2 шт» делится на два пункта; `dictionary_items("Плёнка 5,5, чехол.")` → «Плёнка 5.5», «чехол».
- [ ] Тест `decimal_commas_do_not_tear_dictionary_values` в `convert/mod.rs` через `conversion_with_sql`: два заказа с работами «Замена АКБ 3,7 В, Чистка» дают в справочнике «Замена АКБ 3.7 В» и «Чистка», без «Замена АКБ 3» и «7 В».
- [ ] Тест `list_file_lines_with_commas_become_separate_items` в `convert/mod.rs` через `conversion_with_files`: `sostoyaniePriema.txt` из строк «Не бит, не крашен» и «Сколы» даёт `["Царапины", "Не бит", "не крашен", "Сколы"]`. Ни одно значение комплектности, состояния, неисправностей и работ не содержит запятой.
- [ ] Исправление кода и описаний.
- [ ] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-domain dictionary`.
- [ ] Коммит: `Не разрывать числа с запятой и делить строки списков при импорте`

**Готово, когда** числа с запятой в заказах совпадают со старой базой, а в справочниках-списках после импорта нет значений с запятой.

### 6.5. Отчёт импорта называет всё, что не перенесено

**Важность:** мелкая · **Зависит от:** — · **Находки:** legacy-convert-a-03, legacy-convert-b-02, core-import-02

**Где:** `crates/mw-legacy/src/convert/clients.rs:300-325` (`convert_clients`, ветка «Клиент не указан»); `crates/mw-legacy/src/convert/mod.rs:170-192` (`warn_table_unknown_columns`), `:231-254` (`warn_table_text_cells`); `crates/mw-core/src/import/write.rs:192-208` (`validate_bundle`), `:681-745` (`write_settings`); `apps/ui/src/lib/i18n/ru.ts:148` (`importExplain`).

**Что не так.**
- У заказа без имени и телефона теряются `Adress` и `AboutUs`, отчёт об этом молчит.
- Отчёт отправляет за исходными значениями `StatesMap` и `HistoryBD` в `legacy_rows`, а они лежат в `details.legacy` записей журнала. Для `Users.user_pwd` он обещает сохранённое значение, хотя вместо него намеренно записано «***».
- `write_settings` копирует часть полей `SettingsPatch` вручную. Поля `ready_stale_days`, `show_partner_order_number`, `firm_links`, `status_url`, `client_part_warranty` и `issue_required` проходят проверку пакета и пропадают. Сейчас импорт их не заполняет, но следующее переносимое поле потеряется незаметно.

**Решение.**

1. В ветке «Клиент не указан» заполнить `address` и `source` из `Adress` и `AboutUs` с обрезкой пробелов, как у восстановленного клиента. Отдельный клиент на каждый такой заказ остаётся.
2. `fn kept_in(table: &str) -> &'static str` в `convert/mod.rs`: для `StatesMap` и `HistoryBD` — «в подробностях записи журнала (details.legacy)», для остальных — «в исходной строке (legacy_rows)». Подставить в три сообщения: неизвестная колонка, не UTF-8, символ NUL. Для `Users.user_pwd` (имя колонки без учёта регистра) отдельный текст: «Значение повреждено и в исходном виде не сохраняется». О новом пароле здесь не писать: о нём сообщает `user_password_invalid`.
3. В `importExplain` исправить `text_invalid_utf8` и `unknown_column` (место хранения названо в пояснении строки) и `order_without_client` (адрес и «Откуда узнали» перенесены).
4. В `write_settings` разобрать `SettingsPatch` полным деструктурированием без `..`. Для шести непереносимых полей `validate_bundle` возвращает ошибку через `bad(...)` с именем поля. Новое поле `SettingsPatch` тогда не скомпилируется, пока его не обработают в импорте.

**Не менять:** замену пароля на «***».

- [ ] Фикстура: у заказа 9 `Adress` — «Мира, 1», `AboutUs` — «Интернет». В `v32_bundle_matches_the_fixture` проверить адрес и источник клиента 13.
- [ ] Тест `damaged_cell_messages_name_the_real_storage` в `convert/mod.rs` через `conversion_with_sql`: испорченные `HistoryBD.FULLWHAT`, `Users.user_pwd`, `Catalog.model` и новая колонка `StatesMap.extra`. Сообщения журнала содержат `details.legacy` и не содержат `legacy_rows`, сообщение `user_pwd` не содержит ни `legacy_rows`, ни «сохранены», сообщение `Catalog` содержит `legacy_rows`.
- [ ] Тест `import_rejects_unsupported_settings` в `crates/mw-core/tests/import.rs`, `all_backends()`: `sample_bundle()` с `ready_stale_days = Some(30)` даёт `Err(CoreError::Internal(_))`, база остаётся пустой.
- [ ] Исправление по пунктам 1–4.
- [ ] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-core --test import`, из `apps/ui` — `npx vitest run src/lib/import`.
- [ ] Коммит: `Называть в отчёте импорта настоящее место исходных значений`

**Готово, когда** адрес и источник такого заказа видны у клиента, отчёт указывает верное место каждого исходного значения, а лишняя настройка в пакете останавливает импорт до записи.

### 6.6. Мастер импорта и ход переноса

**Важность:** средняя · **Зависит от:** — · **Находки:** ui-network-setup-01, ui-network-setup-02, ui-network-setup-x01, ui-settings-c-06, ui-settings-c-07

**Где:** `apps/ui/src/lib/setup/ImportWizard.svelte:68-165` (`cutShort`, `edited`, `pathChanged`, `check`, `runCheck`, `start`); `apps/ui/src/lib/setup/progress.ts:45-90` (`followImport`); `apps/ui/src/routes/(app)/settings/import/+page.svelte:54-113` (`onMount`, `migrateStock`); `crates/mw-core/src/auth/sessions.rs:277-316` (`authenticate`).

**Что не так.**
- Путь можно изменить во время проверки. Приходит ответ о прежней папке, рядом с новым путём появляются чужие числа, и «Перенести» переносит старую папку.
- Во время записи с заменой опрос хода раз в минуту обновляет отметку сеанса. SQLite занята импортом, через 5 секунд приходит 500, и мастер пишет «Перенос не удался», хотя перенос идёт. Так же он понимает ответ 503 `timeout`.
- Если перенос сорвался, пока администратор был в другом разделе, страница импорта об этом не говорит.
- Перенос склада по окончании уводит на отчёт с любого экрана, а его ошибка после ухода со страницы пропадает.

**Решение.**

1. `ImportWizard.svelte`: обычная переменная `ticket`. `edited()` увеличивает её и снимает `checking`. `runCheck` запоминает номер и меняет `found`, `checkedPath`, `failure` и `checking`, только если номер не изменился. Отдельно хранить `replace` вместе с `found` не нужно: любая смена пути сбрасывает и то и другое. Запрос на сервере не отменять, он только читает.
2. `cutShort` вынести в `progress.ts` как `export function cutShort(e: unknown): boolean` (коды `network` и `timeout`) и использовать в мастере и в `followImport`. При `timeout` опрос продолжается с `offline: true`, остальные отказы завершают его, как сейчас.
3. `authenticate`: запись `last_seen_at` вынести в `async fn touch_session(&self, id: i64, now: NaiveDateTime) -> Result<(), CoreError>` через `begin_write`. Её ошибка — `tracing::warn!`, проверенный `Actor` возвращается.
4. Страница импорта: если `jobState(job.value)` — `failed`, показать над кнопкой переноса `Callout tone="danger"` с причиной. Без номера импорта — с заголовком `t.failed`, с номером — со ссылкой `t.openReport` на `reportRoute(importId)`. Пока открыт мастер, сообщение скрыто. При возврате кнопкой «Назад» перечитать `currentLegacyImport()`, чтобы показать и новую неудачу. Сообщение держится до нового импорта или перезапуска сервера.
5. `migrateStock`: признак закрытой страницы выставлять в `onDestroy`. Сообщение об успехе и `stockCount.refresh()` нужны всегда, `goto` — только на открытой странице. На закрытой добавить в уведомление действие «Открыть отчёт», ошибку показать уведомлением `tone: 'danger'` и состояние склада не перечитывать.

**Не менять:** отказы `authenticate` по отсутствующему и просроченному сеансу. Часы сеанса меняет задача 11.9.

- [ ] Тесты в `apps/ui/src/lib/setup/ImportWizard.test.ts`: «ответ о прежней папке не показывается после смены пути» (кнопки «Перенести» нет, «Проверить» доступна и отправляет новый путь) и тот же случай после «Перенести с заменой».
- [ ] Тест в `apps/ui/src/lib/setup/progress.test.ts`: ход 10 %, `ApiError(503, 'timeout', …)`, ход 70 % дают `running`, `running` с `offline: true` и прежним ходом, `running`; за 3000 мс три запроса.
- [ ] Тесты в `apps/ui/src/lib/import/import-page.test.ts`: причина без `import_id` видна вместе с кнопкой переноса; с `import_id: 7` есть ссылка на `/settings/import/7`; склад перенесён после размонтирования — `goto` не вызван, `stockCount.refresh` вызван, в уведомлении есть «Открыть отчёт»; отказ после размонтирования показан уведомлением.
- [ ] Тест `authenticate_survives_a_busy_writer` в `crates/mw-core/tests/sessions.rs`: файл SQLite во временной папке (у базы в памяти одно соединение), вход, часы на 2 минуты вперёд, вторым подключением открыта транзакция `Immediate`. `authenticate` возвращает того же пользователя. После отката следующий вызов обновляет `last_seen_at`. Тест ждёт `busy_timeout` около 5 секунд.
- [ ] Исправить мастер, опрос и страницу (пункты 1, 2, 4, 5).
- [ ] Исправить `authenticate` (пункт 3).
- [ ] Проверки: `cargo test -p mw-core --test sessions`, `cargo test -p mw-api --test legacy_import`, из `apps/ui` — `npx vitest run src/lib/setup src/lib/import` и `npm run check`.
- [ ] Коммит: `Показывать в мастере импорта настоящую папку и настоящий ход переноса`

**Готово, когда** мастер переносит только ту папку, числа которой показаны, не объявляет идущий перенос неудачным, а сорванный перенос виден на странице импорта с причиной.

### 6.7. Память и время на больших базах

**Важность:** мелкая · **Зависит от:** — · **Находки:** legacy-io-a-07, legacy-io-b-03

**Где:** `crates/mw-legacy/src/migrate_stock.rs:22-26` (`migrate_stock`); `crates/mw-legacy/src/source.rs:325-390` (`read_table`); `crates/mw-legacy/Cargo.toml`.

**Что не так.** Перенос склада из прошлого импорта разбирает все строки прямо в потоке сервера: на одном ядре другие запросы ждут. `read_table` получает таблицу целиком через `fetch_all` и держит по три значения на ячейку. Для 30 000 заказов это, по расчёту, 300–400 МБ временной памяти, и на сервере с 1 ГБ импорт может быть остановлен системой.

**Решение.**

1. `stock_import(source)` выполнять в `tokio::task::spawn_blocking`, ошибку задачи переводить через `crate::interrupted("Разбор склада прерван")`, как в `import_folder_with`.
2. В `read_table` строки данных читать потоком: `fetch` и `try_next` вместо `fetch_all`. Разбор ячеек прежний. Для `TryStreamExt` добавить в `mw-legacy` зависимость `futures-util = { version = "0.3", default-features = false }`: версия 0.3.34 уже есть в `Cargo.lock`, новых пакетов не появится. Связь `mw-legacy` с ним записать в оба файла блокировки: корневой `Cargo.lock` и `apps/desktop/src-tauri/Cargo.lock` (`cargo check` в каждом рабочем пространстве).

- [ ] До правки собрать папку вне репозитория: `cargo run --release -p mw-legacy --features fixtures --example make_fixture -- <временная папка> v32 --extra-orders 30000`. Измерить пик памяти команды `mw-server import-legacy` в пустую временную папку данных (`/usr/bin/time -l` на macOS).
- [ ] Исправление по пунктам 1 и 2. Нового теста нет: результат чтения и переноса закрепляют `cells_keep_their_storage_class`, `schema_is_detected_by_column_names_for_every_fixture_version` и `crates/mw-legacy/tests/migrate_stock.rs`.
- [ ] Повторить замер, записать оба числа в журнал и удалить временные папки. Если пик не снизился, чтение потоком не коммитить, а причину записать.
- [ ] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-api --test legacy_import`, `cargo deny check licenses`, `cargo check --locked` из корня и из `apps/desktop/src-tauri`.
- [ ] Коммит: `Читать старую базу построчно и разбирать склад вне потока запросов`

**Готово, когда** пик памяти импорта 30 000 заказов ниже прежнего, а данные после импорта совпадают с прежними.

## Завершение этапа

- [ ] Проверки этапа целиком: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test -p mw-legacy -p mw-domain -p mw-core -p mw-api -p mw-server` на SQLite и с `MW_TEST_PG_URL`, из `apps/ui` — `npm run verify` и сквозной сценарий `apps/ui/e2e/import.spec.ts` в Chromium и WebKit.
- [ ] Поведение занятого файла (задача 6.1) и точки соединения `mklink /J` (задача 6.2) проверено на Windows или отмечено как непроверенное.
- [ ] Итог этапа записан в журнал: что проверено, что осталось непроверенным, какой вариант выбран в задаче 6.4
