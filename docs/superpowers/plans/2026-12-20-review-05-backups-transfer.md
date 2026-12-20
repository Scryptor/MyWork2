# Этап 5. Резервные копии и перенос базы

> После этапа копия содержит все фото принятых заказов, честно сообщает о недостающих файлах и не вытесняет более полные копии. Команды сервера не создают пустую базу и не обновляют рабочую без спроса, а перенос на сервер и обратно не теряет данные и не замедляется на больших базах. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- Задачи 5.1–5.3 меняют одну функцию, `build_snapshot` в `crates/mw-core/src/backups/mod.rs`. Выполняйте их подряд. Порядок шагов задаёт 5.1, следующие две дополняют его. На них опираются 5.4, 5.6 и 5.8.
- Копии прежних версий должны восстанавливаться. `MANIFEST_FORMAT` остаётся 1, новые поля описаний получают `#[serde(default)]`, а `files` и `files_bytes` сохраняют прежний смысл. Отсутствие нового поля означает «неизвестно», а не ошибку.
- Копии через интерфейс и `mw-server backup` есть только у SQLite. В тестах с `all_backends()` ветка PostgreSQL проверяет отказ, как `check_refusal` в `crates/mw-core/tests/backups.rs`.
- На Windows папку с открытой базой нельзя переименовать. Любое соединение с `mywork.db` внутри копии закрывайте до публикации.

### 5.1. Копии содержат фото принятых заказов

**Важность:** средняя · **Зависит от:** — · **Находки:** core-backups-01, f-backup-import-01, x-data-integrity-02

**Где:** `crates/mw-core/src/backups/mod.rs:704-789` (`build_snapshot`); `crates/mw-core/src/backups/copy.rs:201-274` (`stage_copy`); `crates/mw-core/src/attachments/transfer.rs:13-66` (`retained_files`, `copy_retained`); `crates/mw-core/src/attachments/tree.rs:22-53` (`Scope`); `crates/mw-core/src/backups/restore.rs:699-748` (`prepare`, `copy_into_staging`); `crates/mw-db/src/backup.rs`.

**Что не так.** Если при приёме файл не удалось переименовать (в Windows его держит антивирус), фото заказа остаётся в `attachments/drafts/<ключ>/`, и база указывает туда. Копии перед обновлением и импортом такие файлы забирают. Автокопия и ручная копия пропускают `drafts` целиком и считаются успешными. После восстановления фото в заказе нет. Страховочная копия «Перед восстановлением» физически содержит `drafts`, но при возврате к ней эта папка тоже пропускается.

**Решение.** Список таких файлов брать из снимка базы в самой копии и докопировать их для всех видов копий.

1. Новая `mw_db::backup::open_copy(path: &Path) -> Result<DatabaseConnection, DbErr>`: одно соединение, только чтение, без создания файла и без смены `journal_mode`. Обычный `connect` не годится, он включает WAL.
2. `retained_files(db)` возвращает `Vec<Retained { path: String, moved: String }>`. `moved` — путь, куда файл переносит `move_files`: `attachments/orders/<order_id>/<имя файла>`. Запрашивать только нужные столбцы (`select_only`): в 5.4 функция читает базу прежней схемы.
3. `copy_retained`: нет файла по `path` — взять `moved`, но положить в копию по `path`, на который ссылается снимок. Отсутствие `drafts` или папки ключа означает отсутствие файла, а не ошибку копии. Отказ при ссылке вместо папки или файла сохранить.
4. Порядок `build_snapshot`: метка и снимок базы → прежняя `check_base` для копии перед импортом → `open_copy` и `retained_files` → копирование дерева и `copy_retained` → сверка ссылок → закрыть соединение → описание с контрольными суммами → `check_copy` для обновления → публикация. Для этого разделить `stage_copy` на `stage_files(...) -> TreeStats` и `describe(...) -> BackupCopy`. Уборку `.partial-…` при ошибке сделать в одном месте вокруг внутреннего блока. Сверку ссылок пока оставить прежней.
5. Для копий с `sha256` докопированные файлы входят в `files` и `files_bytes`, как сейчас. Для обычных не входят: `check_snapshot` считает их через `Scope::live`, поэтому новую копию поймёт и прежняя версия программы.
6. Новый `Scope::stored(workfiles)`: как `live`, но с `drafts`; верхние `.import-*` пропускаются. В `prepare` использовать его вместо `Scope::live`. В прежних обычных копиях `drafts` нет, для них ничего не меняется. Прежние страховочные копии начнут возвращать `drafts`.

**Не менять:** `write_safety_manifest` и `check_snapshot` — счёт по `Scope::live` остаётся. Повторный перенос файлов из `drafts` в этой задаче не нужен.

- [ ] Тест: `crates/mw-core/tests/backups_restore.rs`, `regular_copies_keep_accepted_order_files_left_in_drafts`. Данные создать, как в `copies_only_saved_order_files_left_behind_in_drafts` из `crates/mw-core/tests/transfer.rs`: строка с `attachments/drafts/k/a.jpg`, рядом `unsaved.jpg` без строки. Для `Auto` и `Manual` в копии есть `a.jpg`, нет `unsaved.jpg`, `files` равно 0. После восстановления `a.jpg` на месте с прежним содержимым. Затем восстановить страховочную копию: `a.jpg` снова на месте. До исправления падает на первой проверке.
- [ ] Тест: модуль `tests` в `crates/mw-core/src/attachments/transfer.rs`, `a_file_moved_out_of_drafts_is_taken_from_the_order_folder`: папки черновика уже нет, файл лежит в `orders/7`, в копии он появляется по пути из `drafts`.
- [ ] Исправление: `open_copy`, `Retained` и новый порядок `build_snapshot`.
- [ ] Исправление: `Scope::stored` и восстановление.
- [ ] Проверки: `cargo test -p mw-db`, `cargo test -p mw-core --lib attachments`, `cargo test -p mw-core --test backups --test backups_restore --test transfer`, `cargo test -p mw-legacy --test import`.
- [ ] Коммит: `Сохранять в обычных копиях фото заказов, оставшиеся в папке черновиков`

**Готово, когда** фото принятого заказа из `attachments/drafts` есть в автокопии и ручной копии и возвращается на место после восстановления, в том числе из страховочной копии.

### 5.2. Опись копии устойчива к ссылкам, служебным и меняющимся файлам

**Важность:** средняя · **Зависит от:** 5.1 · **Находки:** core-attachments-01, f-backup-import-02, f-backup-import-07, x-db-schema-02

**Где:** `crates/mw-core/src/attachments/tree.rs` (`Scope::skips`, `walk`, `digest`, `count`); `crates/mw-core/src/attachments/mod.rs:36-38` (`matches_backup`), `:392-440` (`write_upload`); `crates/mw-core/src/attachments/folders.rs:71-72`; `crates/mw-core/src/backups/restore.rs:191-227` (`check_snapshot`); `crates/mw-core/src/backups/copy.rs:41-56` (`Checksums`); `crates/mw-core/src/backups/postgres.rs:105-128,183-200`; `crates/mw-core/src/transfer.rs:51-139`; `crates/mw-core/src/backups/mod.rs:758-779`.

**Что не так.**
- Копирование молча пропускает ссылки, специальные файлы и имена не в UTF-8, а сверка сумм на них падает. Одна ссылка в папке заказа срывает перенос мастерской и `pg-backup --include-workfiles`.
- Размер файла читается до копирования. Если загрузка ещё дописывается, в описание попадёт старый размер, и исправная копия будет считаться повреждённой.
- Проводник создаёт в папке копии `Thumbs.db` или `desktop.ini`. Файлов на один больше, копия отвергается.
- Копия перед обновлением сверяет ссылки с рабочей базой, а не со снимком. Фото, удалённое во время копирования, оставляет в копии строку без файла, а проверка проходит.

**Решение.**

1. Одна функция отбора записи для `walk`, `digest` и `count`. Ссылки, специальные файлы, имена не в UTF-8 и `.DS_Store` пропускаются во всех трёх.
2. `tree::explorer_file(name)` узнаёт `Thumbs.db` и `desktop.ini` без учёта регистра, её же использует `folders::valid_part`. Такие файлы копировать, но не включать в число, размер и сумму. Жёсткую ссылку на них не делать, ошибку чтения пропускать. Не копировать их совсем нельзя: импорт MyWork 2 сохраняет исходные имена, и на такой файл может ссылаться база.
3. Прежнее правило оставить как `Scope::exact()`: файлы Проводника считаются, ссылка даёт ошибку. Признак должен сохраняться при входе в подпапки. `matches_backup` использует только его, иначе импорт удалит папку с чужой ссылкой.
4. **Совместимость.** Копия цела, если число, размер и сумма сошлись по новому правилу или целиком по прежнему: в копии версий до 0.2.6 включительно `Thumbs.db` мог попасть в счёт. Это относится к `check_snapshot`, `verify_copy` для PostgreSQL и `verify_transfer_package`. `VerifiedTransfer` и `verify_copy` запоминают подошедший `Scope` и по нему же сверяют подготовленные файлы.
5. В `walk` после копирования прибавлять `std::fs::metadata(&to)?.len()`. Результат `std::fs::copy` не брать: на macOS при клонировании это прежний размер источника.
6. `write_upload` пишет оригинал и миниатюру через новую `store::replace_file(to, bytes)`: временный файл рядом и переименование, как в `write_thumbnail`.
7. Строгую сверку перед обновлением и перед импортом в PostgreSQL вести по соединению `open_copy`. Текст отказа прежний: «Не найдено или повреждено вложение №…».

**Не менять:** вызывающих `write_upload` — их обернёт этап 11.7. Для копии перед импортом на SQLite строгого отказа не добавлять.

- [ ] Тесты в `crates/mw-core/src/attachments/tree.rs`: `live_digest_skips_links_like_copy_tree` (unix, `tree_digest` источника и копии равны); `stats_match_the_copied_bytes_when_a_file_grows` (перехват `#[cfg(test)]` между чтением размера и копированием, итог равен `count`); `explorer_files_are_copied_but_not_counted`.
- [ ] Тест: `crates/mw-core/tests/backups_restore.rs`, `explorer_files_do_not_damage_a_copy`. Первый случай: в готовую копию добавлены `attachments/orders/1/Thumbs.db` и `desktop.ini`. Второй: `Thumbs.db` уже учтён в `files` и `files_bytes`, как в прежней версии. Обе копии восстанавливаются.
- [ ] Тесты прежних сумм: в модулях `copy.rs` и `postgres/tests.rs` описание посчитано через `Scope::ALL.exact()` при наличии `Thumbs.db` — копия принимается, изменённый файл той же длины отвергается.
- [ ] Тест: `crates/mw-core/tests/transfer.rs`, `export_skips_links_in_order_folders` (unix, `all_backends()`): выгрузка со ссылкой в `workfiles` успешна, пакет проходит `verify_transfer_package`.
- [ ] Тест: модуль `tests` в `crates/mw-core/src/backups/mod.rs`, `update_copy_is_checked_against_its_own_snapshot`. В паузе после снимка (образец — `pause_before_paths` в `attachments/drafts.rs`) вложение удаляется. Ожидается ошибка с его номером, папки копии нет.
- [ ] Исправление: отбор записей и совместимая сверка.
- [ ] Исправление: размер, `replace_file` и сверка по снимку. В `workfiles_are_excluded_from_all_ordinary_copies_and_checksums` ссылка больше не доказывает пропуск `workfiles`; убрать её вместе с комментарием, остальные проверки оставить.
- [ ] Проверки: `cargo test -p mw-core --lib`, `cargo test -p mw-core --test backups --test backups_restore --test transfer --test order_folders`, `cargo test -p mw-legacy`, `cargo test -p mw-server --test transfer --test import`.
- [ ] Коммит: `Сверять копии по одному правилу с копированием и принимать описания прежних версий`

**Готово, когда** ссылка в папке заказа, файл Проводника в копии и загрузка во время копирования не мешают сделать и восстановить копию, а описания прежних версий по-прежнему принимаются.

### 5.3. Неполная копия не вытесняет полные

**Важность:** средняя · **Зависит от:** 5.1, 5.2 · **Находки:** f-backup-import-03

**Где:** `crates/mw-core/src/attachments/transfer.rs:104-145` (`verify_references`); `crates/mw-core/src/backups/copy.rs:19-71,276-291` (`Manifest`, `to_copy`, `prune_auto`); `crates/mw-core/src/backups/mod.rs:101-124,189-207,247-278,418-484,614-624` (`BackupCopy`, `BackupJob`, `BackupOverview`, `backup_overview`, `job_end`); `apps/ui/src/routes/(app)/settings/backups/+page.svelte`; `apps/ui/src/lib/i18n/ru.ts` (`backups`).

**Что не так.** Папку `attachments` удалили при уборке диска или антивирус забрал часть файлов. Автокопии продолжают «успешно» завершаться без фото. При `keep = 10` на одиннадцатый день исчезает последняя автокопия, где фото ещё были. Предупреждения нет.

**Решение.**

1. `missing_files(db, target) -> Result<Vec<i64>, CoreError>` с отбором строк из `verify_references`: номера вложений, у которых нет файла нужного размера. Читать только нужные столбцы, как в `retained_files`. `verify_references` строится на ней.
2. В `build_snapshot` вызвать её по снимку. Для строгих копий (перед обновлением, перед импортом в PostgreSQL) остаётся отказ. Для остальных убрать номера, которых уже нет в рабочей базе: удаление во время копирования допускает решение 1 плана `docs/superpowers/plans/2026-11-25-08-5-backups.md`. Копию не прерывать.
3. Число оставшихся записать в новое поле `missing_files: Option<u64>` в `Manifest` (`#[serde(default, skip_serializing_if = "Option::is_none")]`) и в `BackupCopy` (`#[serde(default)]`, `#[schema(required = true)]`, тип в TS `number | null`). У страховочной копии и у копий прежних версий там `None`.
4. При числе больше нуля: `tracing::warn!` с первыми 20 номерами, текст в `BackupJob.note` (к прежней пометке через пробел) и новое поле `BackupOverview.auto_missing_files: Option<u64>` — значение последней своей автокопии из списка. Текст: «В копии не хватает файлов вложений: N. В папке данных их нет или они изменились».
5. `prune_auto`: сверх `keep` оставлять одну автокопию — самую новую из лишних, в которой не хватает меньше файлов, чем в каждой из оставленных. `None` считать нулём. Сравнение именно по числу: при одном давно потерянном фото правило «оставить последнюю полную» не защитит от пропажи всей папки.
6. На экране: предупреждение в карточке «Автокопия» и метка «Не хватает файлов: N» у строки списка.

**Решение владельца:** при пропаже вложений может храниться на одну автокопию больше, чем задано. По умолчанию: да, иначе пропадут последние фото.

- [ ] Тесты в `crates/mw-core/tests/backups.rs`, `keep = 1`, по копии в день:
  - `pruning_keeps_the_last_copy_with_all_attachments`: первая копия полная, затем удалена `attachments`. После третьей копии на диске первая и третья, `auto_missing_files` равно 1. До исправления первая удалена.
  - `one_lost_file_does_not_hide_a_bigger_loss`: в первой копии нет одного файла из трёх, дальше нет всех. Первая остаётся.
  - `missing_originals_are_reported_but_deleted_rows_are_not`: у ручной копии `missing_files == Some(1)` и заполнен `note`; после удаления вложения в программе — `Some(0)`.
- [ ] Тест: `crates/mw-core/tests/backups_restore.rs`, `a_copy_without_the_missing_count_is_restored`: поле удалено из `mywork-backup.json`, в списке `None`, восстановление успешно.
- [ ] Тест: `apps/ui/src/lib/settings/backups-page.test.ts`, «показывает, что в копии не хватает файлов».
- [ ] Исправление: сервер, контракт `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`.
- [ ] Исправление: экран.
- [ ] Проверки: `cargo test -p mw-core --test backups --test backups_restore`, `cargo test -p mw-api`; из `apps/ui` — `npm run check && npx vitest run src/lib/settings/backups-page.test.ts`.
- [ ] Коммит: `Предупреждать о недостающих вложениях и не удалять последнюю более полную автокопию`

**Готово, когда** после пропажи вложений экран показывает их число, а автокопия, где файлы ещё были, остаётся на диске.

### 5.4. mw-server backup рядом с работающей программой

**Важность:** средняя · **Зависит от:** 5.3 · **Находки:** core-backups-02, f-backup-import-05, f-backup-import-06

**Где:** `crates/mw-core/src/backups/mod.rs:590-595` (`backup_guard`), `:639-669` (`build_backup`), `:792-870`; `crates/mw-core/src/import/write.rs:861-889` (`import_bundle_for_placement`); `crates/mw-server/src/import.rs:62-78` (`run_import_with_db`); `crates/mw-server/src/cli.rs:333-365` (`open_core`, `run_backup`), `:459-474` (`request_time`); `apps/desktop/src-tauri/src/network/mod.rs:363`; образец замка — `crates/mw-server/src/lock.rs`.

**Что не так.**
- Запрет на вторую копию действует только внутри процесса. `mw-server backup` принимает идущую копию программы за остаток, удаляет её `.partial-…` и срывает. Обратное тоже возможно.
- По той же причине команда не видит запрета на время импорта и может сохранить новую базу с вложениями прежних заказов.
- Команда сначала применяет миграции к рабочей базе, потом копирует. Копия «на всякий случай» новым `mw-server` лишает возможности вернуться к прежней версии. `request_time` при восстановлении делает то же.

**Решение.**

1. Новый `crates/mw-core/src/backups/lock.rs`: `BackupGuard` держит `OwnedMutexGuard<()>` и захваченный файл `backup.lock` в папке данных. Захват — `File::try_lock`, папка создаётся при необходимости, содержимое файла не читать. Занят — прежняя ошибка `CoreError::InUse(BUSY)`, другой сбой — `CoreError::Internal`. Если файл уже есть, но открыть его на запись нельзя, открыть для чтения: замку этого достаточно. Иначе одна копия, сделанная через `sudo`, остановит все автокопии службы. Новых зависимостей нет.
2. `backup_guard` возвращает `BackupGuard`; файл берётся, когда у `Core` есть папка данных. Заменить тип в `run_backup`, `backup_before_update`, `import_bundle_for_placement` и `UpdateGuard::_database`. В `run_import_with_db` задать `Core` папку данных через `with_attachments_dir`, иначе импорт из командной строки останется без замка. `mywork.lock` не использовать: команда должна работать рядом с программой.
3. `build_snapshot` сделать функцией от `&DatabaseConnection`, без `Core`. Добавить `pub async fn backup_outdated(db: &DatabaseConnection, data_dir: &Path, at: NaiveDateTime, include_workfiles: bool) -> Result<PathBuf, CoreError>`: тот же замок, папка копий из настроек и сборка, без записи в журнал действий.
4. `run_backup` подключается через `connect` без `migrate` и смотрит `mw_db::health::probe`. `Ready` — прежний путь через `Core`. `Upgrade` — `backup_outdated` со временем в поясе `system_timezone(config)` и строкой в выводе: «База создана прежней версией и не обновлялась. Запись в журнал действий не добавлена». Остальное — отказ с нынешним текстом про более новую версию.
5. `request_time`: при `Upgrade` базу не открывать через `Core`, взять время в том же поясе.

- [ ] Тест: `crates/mw-core/tests/backups.rs`, `a_second_process_cannot_start_or_clean_up_a_running_copy`. Два `Core::open` на одной файловой SQLite и папке данных. Первый держит `hold_backup_lock_for_tests`, в `backups` лежит `.partial-x` с меткой этой папки. Второй получает `InUse`, `.partial-x` цела. После освобождения копия создаётся. Второй случай (unix): `backup.lock` с правами 0444 не мешает сделать копию.
- [ ] Тест: `crates/mw-server/tests/cli_process.rs`, `backup_does_not_upgrade_the_database`. Файловая SQLite без последней миграции: код 0, в `seaql_migrations` рабочей базы и копии последней миграции нет, копия проходит `inspect_copy` и восстанавливается командой `restore`.
- [ ] Исправление: межпроцессный замок и `docs/development.md` (абзац о `mywork.lock` — добавить `backup.lock`).
- [ ] Исправление: копия и время запроса без миграции.
- [ ] Проверки: `cargo test -p mw-core --test backups --test backups_restore`, `cargo test -p mw-legacy --test import`, `cargo test -p mw-server`; из `apps/desktop/src-tauri` — `cargo clippy --all-targets -- -D warnings && cargo test network`.
- [ ] Коммит: `Не допускать двух копий из разных процессов и не обновлять базу перед копированием`

**Готово, когда** вторая копия из другого процесса получает отказ, не трогая первую, а `mw-server backup` на базе прежней версии оставляет её схему без изменений.

### 5.5. Команды сервера не создают пустую базу

**Важность:** средняя · **Зависит от:** 5.4 · **Находки:** server-deploy-01, f-modes-network-07

**Где:** `crates/mw-server/src/server.rs:27-66` (`connect_and_migrate`, `connect`); `crates/mw-server/src/health.rs:31-84` (`Run::begin`); `crates/mw-server/src/cli.rs:204-365`; `apps/desktop/src-tauri/src/vps/profile.rs`, `apps/desktop/src-tauri/src/vps/return_local.rs:109-140` — формат отметок.

**Что не так.**
- Сервер отказывается стартовать без `mywork.db`, если база раньше была. Команды `backup`, `create-admin` и `import-legacy` эту отметку не читают и создают пустую базу. Следующий запуск считает её рабочей. `backup` от другого пользователя сообщает об успехе, сохранив пустоту.
- После возврата с VPS рабочая база лежит в `MyWork3/vps-return-<id>`, после переноса на VPS прежняя закрыта для записи. Это знает только настольная программа. `mw-server` без `--data-dir` копирует или меняет устаревшую базу.

**Решение.**

1. `health::require_existing_base(config, first_run: bool) -> Result<(), ServerError>` только читает. База по адресу или существующий `mywork.db` — `Ok`. При `first_run` нет отметки либо в ней `expected: false` — `Ok`. Иначе прежний текст «Рабочая база MyWork не найдена. Проверьте папку данных и доступность диска». Нечитаемая отметка — та же ошибка, что в `Run::begin`.
2. Вызывать после `check_restore_before_open` и до создания папки данных: сообщение о прерванном восстановлении важнее. `create-admin` и `import-legacy` — с `first_run = true`, `open_core` и `run_backup` — с `false`.
3. Новый `crates/mw-server/src/moved.rs`, функция `refuse_moved_base(data_dir: &Path, explicit: bool, command: Option<&Command>) -> Result<(), ServerError>`. Вызывается в `run` сразу после `config()`, если `database_url` не задан; `explicit` — задан `--data-dir` или `MW_DATA_DIR`.
   - Есть `vps-local.json` (строка с номером из 32 шестнадцатеричных знаков): пройти по цепочке указателей и отказать с полным путём рабочей папки и советом указать её в `--data-dir`.
   - В `vps.json` `transfer` равно `true`, `phase` — `"Active"`: отказ для `serve`, `create-admin`, `import-legacy`, `restore`; для `backup` и `export-sqlite` — предупреждение, что база архивная.
   - Нечитаемый файл или неверный номер — отказ. При явной папке во всех случаях только предупреждение.

**Не менять:** настольная программа строит `Config` сама. Модуль `vps` в сервер не переносить.

- [ ] Тест: `crates/mw-server/tests/cli_process.rs`, `commands_do_not_recreate_a_missing_database`. Запустить и штатно остановить `Server`, переименовать `mywork.db`; `backup` и `create-admin` дают код 1 и текст «Рабочая база MyWork не найдена», файла нет, следующий `Server::start` возвращает ошибку.
- [ ] Тест: там же, `backup_refuses_a_data_folder_without_a_database`: несуществующая папка, код 1, папка не создана.
- [ ] Тест: модуль `tests` в `moved.rs`: указатель, цепочка из двух указателей, архив для `serve` и `backup`, повреждённый файл, явная папка.
- [ ] Исправление: проверка существующей базы.
- [ ] Исправление: отметки настольной программы.
- [ ] Проверки: `cargo test -p mw-server`, `cargo clippy -p mw-server --all-targets -- -D warnings`.
- [ ] Коммит: `Не создавать пустую базу служебными командами и не работать с перенесённой`

**Готово, когда** при пропавшей базе служебные команды завершаются ошибкой и ничего не создают, а первая настройка через `create-admin` по-прежнему работает.

### 5.6. Ежедневные копии PostgreSQL

**Важность:** средняя · **Зависит от:** 5.3 · **Находки:** f-backup-import-04, f-backup-import-11

**Где:** `crates/mw-core/src/backups/postgres.rs:105-220` (`checksums`, `verify_copy`, `backup`, `restore`); `crates/mw-core/src/attachments/transfer.rs:68-102` (`copy_verified`); `crates/mw-server/src/cli.rs:283-315`; `deploy/windows/backup.ps1`; `docs/server-deploy.md`, раздел «Проверка и восстановление».

**Что не так.**
- Пропал один файл вложения — вся ночная копия отменяется вместе с уже снятым дампом. Мастерская остаётся без копий заказов и денег, ошибка видна только в журнале службы.
- Если копирование прервано по сроку, скрытая `.partial-…` с дампом и вложениями остаётся навсегда. Через несколько ночей заканчивается место.

**Решение.**

1. Разделить `copy_verified` на `copy_attachments` (дерево, контрольные суммы, `copy_retained`) и проверку ссылок. Перенос мастерской по-прежнему использует `copy_verified` со строгим отказом. `postgres::backup` вызывает `copy_attachments`, затем `missing_files`.
2. Ошибка копирования отменяет копию. При недостающих файлах копия публикуется: номера вложений, по одному в строке, — в `missing-attachments.txt` рядом с дампом, число — в новое поле `missing_attachments` описания `mywork-postgres.json` (`#[serde(default)]`). Суммы в описании остаются на прежнем месте. Список в сам JSON не писать: `verify_copy` отвергает описание длиннее 4096 байт.
3. `backup` возвращает путь и номера. При непустом списке команда печатает путь, а в stderr — первые 20 номеров и имя файла со списком, и завершается с ненулевым кодом. `deploy/backup.sh`, служба и `deploy/vps/vps.py` видят сбой, как сейчас.
4. `pg-restore` восстанавливает такую копию и предупреждает о числе недостающих файлов. Описания прежних версий без поля принимаются.
5. Новая `partial_dir(root, source) -> io::Result<TempDir>`: `copy::remove_partials`, `private_tempdir`, метка `copy::PARTIAL_SOURCE`. `source` — канонический путь данных и адрес базы без пароля. Метку удалить перед `rename`.
6. Текст ошибки в `backup.ps1`: «Копия MyWork не создана или в ней не хватает файлов. Причина указана выше». В `docs/server-deploy.md` описать неполную копию и указать, что каждой установке нужно своё хранилище: в Docker пути данных совпадают.

**Не менять:** `deploy/vps/vps.py`. Он не добавит неполную копию в свою историю и остановит обновление, это верно. Непомеченные `.partial-…` прежних версий не удалять, упомянуть в документации.

- [ ] Тест: `crates/mw-core/src/backups/postgres/tests.rs`, `interrupted_copies_of_this_workshop_are_removed`. Есть `.partial-old` с меткой, `.partial-other` с чужой меткой, `.partial-plain` без метки. После `partial_dir` нет только первой, в новой папке есть метка.
- [ ] Тест: там же, `a_description_without_the_missing_count_is_accepted`.
- [ ] Тест: `deploy/tests/postgres.sh`. Добавить строку `attachments` без файла: код `pg-backup` ненулевой, папка `pg-…` с дампом есть, в stderr номер вложения, метки в папке нет, `pg-restore` этой копии проходит.
- [ ] Исправление.
- [ ] Проверки: `cargo test -p mw-core --lib backups`, `cargo test -p mw-core --test transfer`, `cargo test -p mw-server --test pg_backup`, `cargo build -p mw-server && sh deploy/tests/postgres.sh`, `python3 deploy/tests/windows.py`.
- [ ] Коммит: `Сохранять копию PostgreSQL при недостающем вложении и убирать прерванные копии`

**Готово, когда** при одном потерянном файле ночная копия с дампом сохраняется, команда сообщает номер вложения и ошибку, а остатки прерванных копий этой установки исчезают при следующем запуске.

### 5.7. Файл настроек копий

**Важность:** мелкая · **Зависит от:** 5.3 · **Находки:** core-backups-03, f-backup-import-10, x-error-handling-04

**Где:** `crates/mw-core/src/backups/settings.rs:11-28` (`read`, `write`); `crates/mw-core/src/backups/mod.rs:324-336` (`backups_root`), `:487-531` (`update_backup_settings`), `:627-636` (`manual_target`), `:940-997` (`run_auto_backup_if_due`); `crates/mw-core/src/backups/legacy.rs:74-102`.

**Что не так.** `backup-settings.json` переименовывается без сброса на диск, после отключения питания он может оказаться пустым. Пустой, повреждённый или занятый антивирусом файл молча заменяется умолчаниями: папка на том же диске, хранить 10. Первая же автокопия удаляет 40 из 50 прежних, а сохранение любой настройки закрепляет потерю.

**Решение.**

1. `write`: оставить `NamedTempFile`, перед `persist` вызвать `as_file().sync_all()`. `copy::write_synced` не брать: её временное имя постоянное и может совпасть с чужим файлом.
2. `read_checked(data_dir) -> Result<BackupSettings, SettingsProblem>`, варианты `Unreadable(io::Error)` и `Damaged(serde_json::Error)`. Отсутствие файла — умолчания без ошибки. Проблему писать в `tracing::warn!` с путём и причиной. `read` остаётся обёрткой с умолчаниями для показа.
3. `backups_root` при проблеме возвращает папку по умолчанию и причину вторым элементом: «Настройки копий не прочитаны — автокопии идут в папку по умолчанию, старые не удаляются». Она уже показывается как `folder_problem` и попадает в `note` автокопии. Контракт не меняется.
4. `run_auto_backup_if_due` при проблеме делает копию, но не вызывает `prune_auto`.
5. Ручная копия и копия перед обновлением при проблеме идут в папку по умолчанию с той же пометкой в `note`.
6. `update_backup_settings` и `choose_legacy_backup`: `Unreadable` — `CoreError::Internal`, файл не перезаписывать. `Damaged` — сохранение разрешено и записывает файл, даже если новые значения равны умолчаниям.

- [ ] Тест: `crates/mw-core/tests/backups.rs`, `unreadable_settings_do_not_prune_auto_copies`. `keep = 50`, 12 автокопий в разные дни, в файл записано `{`, следующий день. Автокопий 13, `folder_problem` заполнен, настройки показаны по умолчанию. До исправления остаётся 10.
- [ ] Тест: там же, `damaged_settings_can_be_saved_again`: правка `keep` на 10 восстанавливает читаемый файл, `folder_problem` исчезает.
- [ ] Исправление.
- [ ] Проверки: `cargo test -p mw-core --test backups`, `cargo test -p mw-core --lib backups`.
- [ ] Коммит: `Не удалять автокопии при нечитаемых настройках и сбрасывать файл настроек на диск`

**Готово, когда** с повреждённым `backup-settings.json` автокопия делается, прежние копии остаются, а экран называет причину.

### 5.8. Экран резервных копий

**Важность:** средняя · **Зависит от:** 4.11, 5.3, 5.7 · **Находки:** ui-settings-c-03, ui-settings-c-04, core-backups-04, core-backups-05, x-error-handling-05

**Где:** `apps/ui/src/routes/(app)/settings/backups/+page.svelte:49-53,80`; `apps/ui/src/lib/settings/backups.svelte.ts:277-322` (`makeCopy`, `dispose`); `crates/mw-core/src/backups/mod.rs:338-370` (`listed_copies`, `find_copy`), `:418-484` (`backup_overview`), `:704-789` (`build_snapshot`), `:792-836` (`run_backup`), `:940-997`.

**Что не так.**
- Отметка «Включить папки заказов» снимается до ответа сервера. После отказа 409 повторное нажатие делает копию без этих папок, предупреждения нет.
- При уходе с экрана правка, которая ждала окончания предыдущего запроса, не отправляется.
- После выбора своей папки прежние автокопии и ручные копии из папки данных пропадают из списка. Они занимают диск, но их нельзя ни восстановить, ни удалить.
- Экран раз в секунду читает папку копий прямо в потоке сервера. Недоступный сетевой диск задерживает остальные запросы.
- Готовая копия считается неудачной, если не записался журнал действий. Обновление программы при этом отклоняется.

**Решение.**

1. `makeCopy(...)` возвращает `Promise<boolean>`: `true`, когда `startBackup` принят. Страница снимает отметку только при `true`.
2. `dispose()`: остановить опрос и чтение, отправить очередь через `inner.flush()`, при отказе показать тост с причиной, в `finally` — `untrackQueue()` и `inner.dispose()`. Если это уже сделано в 4.11, добавить только тест.
3. `listed_copies` добавляет из папки по умолчанию страховочные копии, как сейчас, и все копии с `source` этой папки данных. При совпадении имён приоритет у выбранной папки. Признак места в `BackupCopy` не добавлять: копия сравнивается с отметкой восстановления целиком. В подсказку `ru.help.backups.folder` дописать, что после смены папки прежние копии остаются в папке данных и видны в общем списке.
4. Чтение файлов в `backup_overview` собрать в одну синхронную функцию и вызывать через `tokio::task::spawn_blocking`. Так же поступить с `find_copy`, `manual_target`, подготовкой `run_auto_backup_if_due` и файловыми шагами `build_snapshot`.
5. В `run_backup` ошибка записи журнала после готовой копии даёт `tracing::warn!` с именем копии и `Ok(copy)`, как `record_in_audit` в `crates/mw-server/src/cli.rs`.

**Решение владельца:** удалять ли лишние автокопии в папке данных после выбора своей папки, считая N по обеим папкам вместе. По умолчанию: нет, только показывать и давать удалить вручную, потому что удаление необратимо.

- [ ] Тесты в `apps/ui/src/lib/settings/backups-page.test.ts`: «после отказа выбор папок заказов сохраняется» (409, затем успех, второй вызов `startBackup(true)`, после него отметка снята); «правка, ждавшая прошлого сохранения, уходит после закрытия экрана» (второй `updateBackupSettings` с `{ keep: 20 }`, новых `getBackups` нет).
- [ ] Тесты в `crates/mw-core/tests/backups.rs`: `old_default_copies_stay_listed_after_folder_change` (прежняя ручная копия видна и удаляется, копия чужой мастерской не показана); `a_copy_is_ready_even_if_the_audit_entry_fails` (триггер с `RAISE(ABORT)` на `audit_log`: результат `Ok`, папка одна, `job.error` пуст).
- [ ] Исправление: экран.
- [ ] Исправление: список копий и журнал действий.
- [ ] Исправление: вынос работы с диском. Проверить по diff, что в `async`-функциях `crates/mw-core/src/backups/mod.rs` не осталось прямых вызовов `std::fs`.
- [ ] Проверки: `cargo test -p mw-core --test backups --test backups_restore`, `cargo test -p mw-api`; из `apps/ui` — `npm run check && npx vitest run src/lib/settings/backups-page.test.ts`.
- [ ] Коммит: `Сохранять выбор и правки на экране копий и показывать копии из прежней папки`

**Готово, когда** повтор после отказа сохраняет выбранный состав, прежние копии видны после смены папки, а сбой журнала не превращает готовую копию в ошибку.

### 5.9. Обрыв SSH при ручном backup.sh

**Важность:** средняя · **Зависит от:** — · **Находки:** f-backup-import-08

**Где:** `deploy/backup.sh:33-40` (`restart`, `trap`); `deploy/tests/backup.sh`.

**Что не так.** Скрипт перехватывает `INT` и `TERM`, но не `HUP`. При обрыве SSH `dash`, который служит `/bin/sh` в Ubuntu и Debian, завершается без обработчика `EXIT`. Сервер остаётся остановленным, и следующие ночные копии тоже не создаются: скрипт отказывает, если служба не работает.

**Решение.** Добавить `HUP` в оба списка сигналов: `trap 'exit 1' HUP INT TERM` и `trap - EXIT HUP INT TERM` в `restart`.

- [ ] Тест: `deploy/tests/backup.sh`, случай `FAIL=hup` для `systemd` и `compose`. Подставной `pg-backup` выполняет `kill -HUP "$PPID"`. В журнале команд после копирования ровно один `start`, код ненулевой. Этот случай запускать через `dash`: `bash` выполняет `EXIT` и без исправления. Нет `dash` — сообщить о пропуске.
- [ ] Исправление.
- [ ] Проверки: `sh deploy/tests/backup.sh`, `sh -n deploy/backup.sh`.
- [ ] Коммит: `Запускать сервер после обрыва SSH во время копирования`

**Готово, когда** после сигнала `HUP` во время копирования скрипт один раз запускает сервер и завершается с ошибкой.

### 5.10. Перенос не теряет столбцы

**Важность:** средняя · **Зависит от:** — · **Находки:** db-entities-01, f-backup-import-12

**Где:** `crates/mw-db/src/transfer.rs:14-33` (`Table`, `table`), `:98-130` (`check_schema`).

**Что не так.** Список переносимых столбцов берётся из моделей. Если миграция добавит столбец, а в модель его не внесут, перенос на сервер, выгрузка и копия перед импортом молча оставят его пустым. Сверка записей тоже читает только поля модели. Сейчас расхождений нет, но проверки, которая это удержит, тоже нет.

**Решение.** Добавить тест, а не проверку во время работы. Набор миграций `check_schema` уже сверяет, поэтому расхождение возможно только из-за ошибки в самой программе и должно останавливаться в CI. `check_schema` вызывает и проверка состояния при запуске (`health::probe`): лишний отказ там остановил бы мастерскую.

В модуле `tests` файла `transfer.rs` — помощник `column_differences(db) -> Result<Vec<String>, DbErr>`. Для каждой таблицы из `tables()` он сравнивает множества имён: `pragma_table_info` в SQLite, `information_schema.columns` с `table_schema = current_schema()` в PostgreSQL. Расхождения возвращает как `таблица.столбец`.

- [ ] Тест: `every_column_of_the_schema_is_in_the_models` через `crate::testing::all_backends()`. После миграций список пуст. После `ALTER TABLE orders ADD COLUMN extra_data TEXT` он равен `["orders.extra_data"]`. Вторая часть доказывает, что проверка ловит ошибку.
- [ ] Проверки: `cargo test -p mw-db --lib transfer` с `MW_TEST_PG_URL`.
- [ ] Коммит: `Проверять, что перенос базы знает все столбцы схемы`

**Готово, когда** столбец, добавленный миграцией без правки модели, останавливает тесты с именем таблицы и столбца.

### 5.11. Перенос больших таблиц и последовательностей

**Важность:** средняя · **Зависит от:** 2.4, 5.10 · **Находки:** db-entities-02, db-entities-04

**Где:** `crates/mw-db/src/transfer.rs:188-310` (`Table::batch`, `Table::copy`, `last_id`, `set_last_id`); `crates/mw-db/src/ids.rs:39-124` (`set_next_id`, `next_id`).

**Что не так.**
- Таблицы без автоинкремента (`order_handoffs`, `devices`, `order_devices`, `device_serials` и другие) читаются через `LIMIT 128 OFFSET n`, причём дважды на страницу. Время растёт квадратично, всё это время источник закрыт для записи.
- Счётчики номеров обслуживают две реализации. Перенос ищет последовательность PostgreSQL по имени `<таблица>_id_seq` и упадёт, если таблицу когда-нибудь переименуют.

**Решение.**

1. `batch(db, after: Option<&[Value]>)`: для всех таблиц условие «ключ больше последнего» и тот же порядок. Один ключ — обычное сравнение, несколько — `Expr::tuple([...]).gt(Expr::tuple([...]))`. `OFFSET` убрать. Выражение ключа, включая `COLLATE "C"` для PostgreSQL, строит одна функция для условия и для сортировки. Значения брать из последней строки страницы по позиции ключей в `columns`. Сверку приёмника вести тем же курсором, очистку NUL из 2.4 сохранить. Условие для `attachments` сохранить.
2. В `ids.rs` — `pub(crate) async fn next_id_of(db, table: &'static str)` и `set_next_id_of(db, table, next: i64)` с `pg_get_serial_sequence` и параметрами. Публичные `next_id` и `set_next_id` вызывают их. В `transfer.rs` вместо `last_id` и `set_last_id`: последний номер — `next_id_of(...) - 1`, запись — `set_next_id_of(..., last + 1)`.

Новый индекс под `COLLATE "C"` не заводить: ключей вне базовой сортировки всего несколько, отбор первых 128 строк без пропуска прежних уже снимает основную стоимость.

- [ ] Тест: `crates/mw-db/tests/transfer.rs`, `composite_and_text_keys_survive_page_borders`. Источники — `all_backends()`, приёмники — `all_backends_up_to(0)`. В источник напрямую вставить 400 заказов с устройствами, серийными номерами и записями приёма и выдачи; в серийных номерах смешать регистр, цифры и кириллицу. После `copy_records` содержимое `order_handoffs`, `devices`, `order_devices` и `device_serials` совпадает. Тест фиксирует границы страниц и проходит и до правки.
- [ ] Тест: `crates/mw-core/tests/transfer.rs`, в `export_preserves_records_files_and_gaps_but_does_not_copy_sessions` добавить удаление последней записи: `next_id` приёмника равен `next_id` источника для `Orders`, `Clients`, `StockItems`.
- [ ] Исправление: курсор по ключу.
- [ ] Исправление: общие счётчики.
- [ ] Замер, без коммита: временная SQLite с 60 000 заказов и 120 000 `order_handoffs` (вставка рекурсивным запросом), `mw-server export-sqlite` до и после. Результат — в журнал.
- [ ] Проверки: `cargo test -p mw-db`, `cargo test -p mw-core --test transfer`, `cargo test -p mw-server --test transfer` — с `MW_TEST_PG_URL`.
- [ ] Коммит: `Переносить таблицы по ключу без пропуска страниц и считать номера в одном месте`

**Готово, когда** в `crates/mw-db/src/transfer.rs` нет `offset` и `_id_seq`, а перенос между SQLite и PostgreSQL проходит в обе стороны.

### 5.12. Проверка целостности SQLite

**Важность:** мелкая · **Зависит от:** — · **Находки:** db-entities-03

**Где:** `crates/mw-db/src/health.rs:102-114` (`check_sqlite`); вызов со сроком 30 минут — `crates/mw-server/src/health.rs:71-81`.

**Что не так.** Когда `quick_check` уже нашёл повреждение, функция запускает полный `integrity_check` и выбрасывает его ответ. На большой базе это долгое ожидание. Если оно превысит срок, вместо «Не удалось подтвердить целостность SQLite» владелец увидит «Проверка SQLite не завершилась в срок» и будет повторять запуск вместо восстановления копии.

**Решение.** При ответе `quick_check`, отличном от `ok`, сразу возвращать `failed()`. Запрос `integrity_check` и комментарий к нему удалить. Отдельную диагностику не добавлять.

- [ ] Исправление. Новый тест не нужен: правка удаляет код, повреждённый файл проверяет `damaged_sqlite_copy_is_never_rewritten`.
- [ ] Проверки: `cargo test -p mw-db --test health`.
- [ ] Коммит: `Не повторять проверку уже повреждённой базы SQLite`

**Готово, когда** `rg integrity_check crates` ничего не находит, а `crates/mw-db/tests/health.rs` проходит.

### 5.13. Длинные наименования склада на PostgreSQL

**Важность:** средняя · **Зависит от:** — · **Находки:** db-migrations-01

**Где:** `crates/mw-core/src/search_index.rs:19-29` (`SEARCH_INDEX_VERSION`), `:91-111` (`set_stock_keys`); индекс `idx_stock_items_name_key` — `crates/mw-db/src/migration/m20261124_000001_stock.rs:87`; образец — `device_serial_key` в `crates/mw-db/src/backfill.rs:214-221`.

**Что не так.** У позиции из MyWork 2 с пустым наименованием ключ `name_key` склеивается из типа, бренда и модели. Если модель — длинный текст, ключ превышает предел индекса PostgreSQL (около 2,7 КБ), и весь импорт или перенос на сервер откатывается. Для `brand_key` и `model_key` это уже решено индексом по хешу, для `name_key` — нет. В SQLite предела нет.

**Решение.** В `set_stock_keys` ограничить только `name_key` первыми 256 знаками после `normalize_search`. `name`, `search_text`, `brand_key` и `model_key` остаются полными. Увеличить `SEARCH_INDEX_VERSION` на единицу (сейчас 9) и дополнить комментарий: при первом запуске `Core::open` пересчитает ключи, в том числе у копии перед переносом на сервер. Если версию уже поднял другой этап, увеличить её ещё раз.

Индекс по хешу не выбран: потребовал бы миграции только для PostgreSQL, а поиск при загрузке прайсов от обрезки не страдает — имена предложений не длиннее 200 знаков.

**Не менять:** ключи клиентов и заказов.

- [ ] Тест: `crates/mw-core/tests/search_index.rs`, `long_legacy_stock_name_key_fits_the_index` через `cores()`. Сырым SQL вставить позицию с `name = ''` и моделью из 1500 фрагментов, как в `crates/mw-db/tests/stock_compatibility_migration.rs`; поставить `search_index_version` 4 и открыть `Core`. Открытие проходит в обеих СУБД, в `name_key` не больше 256 знаков, `search_text` содержит модель целиком. До исправления PostgreSQL отвечает ошибкой размера индекса.
- [ ] Исправление.
- [ ] Проверки: `cargo test -p mw-core --test search_index --test transfer`, `cargo test -p mw-core stock` — с `MW_TEST_PG_URL`.
- [ ] Коммит: `Ограничить ключ наименования склада, чтобы длинные записи MyWork 2 переносились в PostgreSQL`

**Готово, когда** позиция с моделью в 12 000 знаков импортируется и переносится в PostgreSQL и находится поиском по модели.

### 5.14. Остановка сервера укладывается в срок

**Важность:** мелкая · **Зависит от:** — · **Находки:** server-deploy-02

**Где:** `crates/mw-server/src/server.rs:286-318` (`serve`), `:414` (`BACKGROUND_WAIT`); `deploy/mywork.service:14`; `deploy/compose.yaml:27`; `deploy/vps/compose.yaml:46`; `deploy/windows/MyWork.xml:18`.

**Что не так.** При остановке сервер до 30 секунд ждёт запросы, ещё до 30 — фоновые задачи, затем закрывает базу. Systemd, Docker и служба Windows дают на всё 60 секунд и убивают процесс раньше, чем он отметит чистую остановку. Следующий запуск, например после ночной копии, начинает полную проверку базы и задерживается. Данные при этом не портятся.

**Решение.** Увеличить срок до 90 секунд в четырёх файлах: `TimeoutStopSec=90`, `stop_grace_period: 90s` дважды, `<stoptimeout>90 sec</stoptimeout>`. В комментарии у `BACKGROUND_WAIT` указать, что сроки в `deploy/` должны быть больше суммы `REQUEST_TIMEOUT` и `BACKGROUND_WAIT`. Поведение сервера не менять.

- [ ] Тест: `deploy/tests/config.sh` извлекает секунды `REQUEST_TIMEOUT` из `crates/mw-api/src/lib.rs` и `BACKGROUND_WAIT` из `server.rs` и требует, чтобы `TimeoutStopSec` и оба `stop_grace_period` были больше суммы. Значения compose-файлов читать из текста: для `deploy/vps/compose.yaml` нужны переменные установки.
- [ ] Тест: `deploy/tests/windows.py` — то же для `stoptimeout`. При 60 секундах обе проверки падают.
- [ ] Исправление.
- [ ] Проверки: `sh deploy/tests/config.sh`, `python3 deploy/tests/windows.py`, `cargo check -p mw-server`.
- [ ] Коммит: `Дать серверу время на штатную остановку в systemd, Docker и Windows`

**Готово, когда** срок остановки во всех четырёх файлах больше суммы ожиданий сервера и это проверяют тесты.

## Завершение этапа

- [ ] Совместимость с настоящими копиями прежней версии. Собрать `mw-server` из `6f271e71` в отдельном `git worktree` с временной папкой сборки. На синтетической базе сделать им копии `backup`, `backup --include-workfiles` (с `Thumbs.db` в папке заказа) и копию `import-legacy --replace`. Восстановить каждую новой командой `restore`. Если доступен PostgreSQL — то же для пары `pg-backup` и `pg-restore`.
- [ ] Проверки этапа целиком:
  - из корня, с `MW_TEST_PG_URL`: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo check --workspace && cargo test --workspace`;
  - из `apps/desktop/src-tauri`: те же четыре команды;
  - из `apps/ui`: `npm run verify`, затем `npm run test:e2e -- e2e/backups.spec.ts e2e/settings.spec.ts e2e/import.spec.ts` на свежей сборке сервера;
  - `sh deploy/tests/config.sh && sh deploy/tests/backup.sh && python3 deploy/tests/windows.py`, при наличии Docker и утилит PostgreSQL — `sh deploy/tests/postgres.sh`.
- [ ] Временный `git worktree` и папки сборки удалены.
- [ ] Итог этапа записан в журнал: что проверено, что осталось непроверенным. Отдельно отметить `Thumbs.db` от настоящего Проводника, недоступный сетевой диск, остановку службы Windows и обрыв SSH на Ubuntu.
