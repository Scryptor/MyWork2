# Этап 12. Дубли, повторное использование и лишний код

> Программа для мастерской почти не меняется: одинаковые действия начинают работать через один код, поэтому следующие исправления не придётся повторять в нескольких местах. Заметны только мелочи: отметка многострочной работы в заказе, полная сводка прошлого заказа при приёме, поиск по справочникам. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- Этап идёт после исправлений из этапов 2–11. Номера строк указаны по коммиту 6f271e71: найдите место по имени функции. Если общая функция из задачи уже появилась раньше, используйте её и отметьте это в журнале.
- Главное доказательство — действующие тесты проходят без изменения ожиданий. Новый тест нужен только там, где он назван.
- В каждой задаче указано, что остаётся общим и какие отличия сохраняются намеренно. Другие похожие места не объединяйте.
- Команды `npx …` запускаются из `apps/ui`. Сквозным сценариям нужны свежие сборки интерфейса (`npm run build`) и `mw-server`.
- Если общей функции понадобился отдельный признак для каждого места вызова, оставьте копии и запишите причину в журнал.

### 12.1. Проверяемая арифметика Money

**Важность:** мелкая · **Зависит от:** 2.1, 2.2, 11.5, 11.12 · **Находки:** x-arch-rules-01

**Где:** `crates/mw-domain/src/money.rs:86-104`, `crates/mw-domain/src/stock.rs:89-94` (`part_sum`), `crates/mw-domain/src/settlement.rs:45-81`, `crates/mw-core/src/cash/mod.rs:22-37`, `crates/mw-core/src/reports/orders.rs:270-286, 626-657`, `crates/mw-core/src/reports/stock.rs:86-91, 143-146`, `crates/mw-core/src/orders/list/details.rs:234-239, 318-339`, `crates/mw-core/src/orders/payments.rs:181-191`, `crates/mw-core/src/stock/parts.rs:165-170`.

**Что не так.** У `Money` нет сложения, вычитания и умножения с проверкой переполнения. Модули достают копейки и считают `i64` сами. Сумму строки запчасти уже даёт `part_sum`, но отчёт и список заказов умножают заново. Если правило строки изменится, себестоимость в карточке, списке и отчёте разойдётся. Сейчас суммы верны.

**Решение.** Общими остаются методы `Money` и функция `part_sum`.

- Добавить `checked_add(self, Money) -> Option<Money>`, `checked_sub(self, Money) -> Option<Money>`, `checked_mul(self, i64) -> Option<Money>` и `is_json_safe(self) -> bool` (модуль суммы в копейках не больше 2^53 − 1).
- Перевести на них перечисленные места. `cash::neg` — это `Money::ZERO.checked_sub(amount)`.
- `report_parts_cost` и `parts_by_order` вызывают `part_sum`. `report_parts_cost` возвращает `HashMap<i64, Money>`.

Сохранить отличия:

- у каждого модуля своя ошибка с прежним текстом;
- предел 2^53 проверяют только `cash::add` и итоги отчёта по складу;
- `reports::stock::accumulate` при переполнении даёт `None` и проверяет предел после полного прохода: отмена в конце периода может вернуть итог в диапазон.

**Не менять:** выражения SQL, `Money::from_rubles`, вычитание `cost - amount` в `crates/mw-core/src/stock/operations/mod.rs` (оба значения ограничены).

- [x] Тест `money_checked_arithmetic_refuses_overflow` в `crates/mw-domain/src/money.rs`: `i64::MAX + 1`, `i64::MIN - 1`, `i64::MAX * 2` дают `None`; `is_json_safe` истинно для 9 007 199 254 740 991 и ложно для 9 007 199 254 740 992.
- [x] Защитный тест `order_parts_cost_matches_across_views` в `crates/mw-core/tests/order_parts.rs` через `all_backends()`: у выданного заказа две запчасти с разными ценами и количеством; сумма одинакова в `order_parts`, `parts_cost` списка и затратах `order_report`. Он проходит до и после правки.
- [x] Исправление.
- [x] Проверки: `cargo test -p mw-domain`, `cargo test -p mw-core --test order_parts --test orders_list --test reports --test cash --test stock_operations`.
- [x] Коммит: `Считать суммы через проверяемую арифметику Money`

**Готово, когда** `rg -U "kopecks\(\)\s*\.checked_" crates` ничего не находит, а тесты отчётов, кассы и запчастей проходят с прежними числами.

### 12.2. Типовые работы в карточке заказа

**Важность:** средняя · **Зависит от:** 9.4 · **Находки:** x-dup-ui-04

**Где:** `apps/ui/src/lib/orders/OrderFields.svelte:290-305` (`workMatches`, `addedWorks`, `addWork`), `apps/ui/src/lib/orders/IssueWorkPicker.svelte:27-52` (`legacy`, `works`).

**Что не так.** В старых справочниках есть названия из нескольких строк, например «Замена дисплея» и «Проклейка» одной записью. Карточка сравнивает с названием каждую строку поля отдельно, поэтому выбранная работа остаётся без галочки. Второе нажатие добавляет текст ещё раз, и он печатается в акте. В окне выдачи та же работа отмечена правильно.

**Решение.** Общей становится группировка строк из `IssueWorkPicker`. Вынести её в `apps/ui/src/lib/orders/works.ts` (новый): `splitWorks(value: string, items: readonly string[]): string[]`. Функция делит текст по `\r\n`, `\r` и `\n`, а идущие подряд строки, совпавшие с многострочным названием из `items`, возвращает одним элементом. Длинные названия проверяются первыми, сравнение — через `normalizeSearch`.

- `IssueWorkPicker` получает `works` из этой функции.
- В `OrderFields` `addedWorks` — множество нормализованных элементов `splitWorks(shown('work_done'), dictionaries.work_done)`.

Сами списки не объединять. В выдаче можно снять отметку, выбрать первую работу по Enter и открыть список внизу экрана телефона. В карточке добавленная работа недоступна для нажатия, а запись идёт через `autosave.commit`. Общий компонент потребовал бы признака для каждого отличия.

- [x] Тест `apps/ui/src/lib/orders/works.test.ts` (новый): `splitWorks('Замена дисплея\nПроклейка\nЧистка', ['Замена дисплея\nПроклейка'])` возвращает два элемента; отдельная строка «Проклейка» остаётся отдельной; перевод строки `\r\n` в названии даёт тот же результат.
- [x] Тест в `apps/ui/src/lib/orders/OrderFields.test.ts`: поле уже содержит «Замена дисплея\nПроклейка», такая же работа есть в `works`. Её кнопка недоступна и имеет `aria-pressed="true"`. До исправления падает.
- [x] Исправление.
- [x] Проверки: `npx vitest run src/lib/orders/works.test.ts src/lib/orders/OrderFields.test.ts src/lib/orders/IssueDialog.test.ts`, `npx playwright test typical-work`.
- [x] Коммит: `Отмечать многострочные типовые работы в карточке заказа`

**Готово, когда** выбранная многострочная работа отмечена в карточке и повторно не добавляется.

### 12.3. Открытый заказ в панели и полной карточке

**Важность:** средняя · **Зависит от:** 2.7, 4.2, 9.4, 9.6 · **Находки:** x-dup-ui-05, ui-orders-b-05

**Где:** `apps/ui/src/lib/orders/OrderPanel.svelte:63-70, 151-210, 244-273`, `apps/ui/src/routes/(app)/orders/[id]/+page.svelte:87-95, 174-254, 370-374`.

**Что не так.** Панель и карточка держат почти одинаковый код: загрузка заказа и клиента, отсечение поздних ответов, создание и закрытие редактора, фото, запчастей и платежей, подписки. Новый ресурс нужно добавить в обе копии, иначе один экран покажет данные прошлого заказа. Отличие уже есть: на несуществующий заказ карточка пишет «не найден», а панель предлагает бесполезное «Повторить».

**Решение.** Общим становится `createOpenOrder` в `apps/ui/src/lib/orders/open-order.svelte.ts` (новый). Функцию вызывают при создании компонента, эффекты и очистка принадлежат ей.

```ts
createOpenOrder(opts: {
  keepPrevious?: boolean;
  busy: () => boolean;
  onswap?: () => void;
  onopen?: (order: Order) => void | Promise<void>;
})
```

- Возвращает `editor`, `client` (только клиент показанного заказа, прежний `shownClient`), `media`, `parts`, `payments`, `loadError`, `notFound` и `open(id: number | null): Promise<void>`.
- Владеет счётчиком запросов, заменой ресурсов, `loadClient`, `onOrderChanged` и `watchOpenOrder`. `busy` передаётся в `watchOpenOrder`.
- Порядок прежний: `onswap`, новый редактор и ресурсы, `detach` старых, в конце `closeEditor` старого редактора. Повторный `open` того же номера ничего не делает.
- `onopen` вызывается после замены и только для актуального ответа. Ответ 404 ставит `notFound` и `loadError`.

Сохранить отличия:

- Панель передаёт `keepPrevious: true`: прежний заказ виден до ответа. Карточка очищает экран сразу.
- У панели остаются возврат фокуса, `orderPanel.guard`, сброс `deleteOpen` до запроса. При `notFound` она показывает `ru.card.notFound` без «Повторить».
- У карточки остаются `pushRecent`, вкладка, даты в шапке, сброс `deleteOpen` в `onswap` и признак «не найден» для неверного адреса.
- Загрузка справочников и разметка остаются раздельными: наборы и порядок значений разные.

Проверку обычного щелчка вынести в `apps/ui/src/lib/app/plain-click.ts` (новый): `plainClick(e: MouseEvent): boolean`. Использовать её в `openCard`, `openClient`, `goBack` панели и в `openWarranty` карточки.

- [x] Тест `apps/ui/src/lib/orders/open-order.svelte.test.ts` (новый): ответ на заказ 1 приходит после ответа на заказ 2, показан только 2; при смене вызван `detach` у прежних `media`, `parts`, `payments`, а старый редактор закрыт с сохранением; с `keepPrevious` прежний заказ виден до ответа, без него `editor` сразу `null`; 404 даёт `notFound = true`.
- [x] Вынести `createOpenOrder` и перевести панель.
- [x] Перевести карточку и `plainClick`.
- [x] Проверки: `npx vitest run src/lib/orders`, `npx playwright test order-panel order-card order-photos order-parts order-payments navigation`.
- [x] Коммит: `Вести открытый заказ в панели и карточке одним кодом`

**Готово, когда** ресурсы заказа создаются и закрываются только в `open-order.svelte.ts`, а тесты панели проходят без изменений.

### 12.4. Сводка прошлого заказа

**Важность:** средняя · **Зависит от:** 10.2 · **Находки:** ui-clients-02

**Где:** `apps/ui/src/lib/clients/ClientOrders.svelte:181-198, 239-325` (сводка, `facts`, `totalLine`), `apps/ui/src/lib/clients/brief.ts:13-52` (`orderBrief`), `apps/ui/src/lib/intake/IntakeAside.svelte:133-145`.

**Что не так.** Подсказку к прошлому заказу собирают два разных кода. В карточке клиента видны мастер, «Уступка» и «Оплачено», а при приёме их нет, неисправность обрезана до первой строки, статус повторён текстом рядом со значком. TODO обещает одинаковые сведения.

**Решение.** Остаётся разметка из `ClientOrders`. Вынести её в два компонента:

- `apps/ui/src/lib/clients/OrderFacts.svelte` (новый): `o: OrderListItem`, `issued: boolean`, `extended = false`, `repair = null`, `children?: Snippet`. Внутри список сведений и нижняя строка с итогом. `children` — место для кнопки «Открыть заказ» справа от итога.
- `apps/ui/src/lib/clients/OrderPreview.svelte` (новый): `o`, `status`. Это нынешний блок `.preview` с подписью `ru.client.orderPreview(o.id)` и `OrderFacts` внутри.

`ClientOrders` использует `OrderPreview` в подсказке и `OrderFacts` с `extended` в раскрытой строке. `IntakeAside` показывает в `HoverCard` только `OrderPreview`. Стили переносятся вместе с разметкой, раскрытая строка сохраняет итог в столбик.

Сохранить отличия: точка, серийный номер, гарантия и работы видны только в раскрытой строке карточки клиента. `phoneLine` остаётся для экранов без наведения.

Удалить `orderBrief`, `firstLine`, их тесты и строки `ru.client.brief`: `title`, `total`, `prepayment`, `discount`, `issued`, `issuedBefore`. Оставить `noTotal`, `issuedShort`, `issuedBeforeShort`.

- [x] Тест `apps/ui/src/lib/intake/IntakeAside.test.ts` (новый): у прошлого заказа мастер «Иван», списание 500 ₽, предоплата 1 000 ₽, оплачено 3 000 ₽. После фокуса на строке в группе «Сводка заказа № 7» видны мастер, «Уступка» с 500 ₽ и «Оплачено» с 3 000 ₽. До исправления группы нет.
- [x] Исправление и удаление старого кода.
- [ ] Проверки: `npx vitest run src/lib/clients src/lib/intake/IntakeAside.test.ts`, `npx playwright test clients intake`.
- [x] Коммит: `Показывать при приёме ту же сводку прошлого заказа, что и у клиента`

**Готово, когда** подсказка к одному заказу одинакова в карточке клиента и при приёме, а `orderBrief` удалён.

### 12.5. Сверка версии, порядок и имя в ядре

**Важность:** мелкая · **Зависит от:** 2.4, 2.5, 2.9, 4.6, 6.4, 11.6, 11.10, 11.12 · **Находки:** x-dup-rust-08, x-dup-rust-04, x-dup-rust-05

**Где:** `crates/mw-core/src/error.rs`, `crates/mw-core/src/statuses.rs:95-116, 294-380`, `crates/mw-core/src/service_points.rs:83-104, 245-286`, `crates/mw-core/src/auth/roles.rs:88-109`, `crates/mw-core/src/dictionaries.rs:649-692`, `crates/mw-core/src/stock/racks.rs:671-713`, `crates/mw-core/src/stock/categories.rs:130-155`.

**Что не так.**

- Сверка версии с ответом 409 написана в 18 местах вручную и ещё четыре раза как `check_version`. В каждой копии легко перепутать сущность или номер.
- Проверка нового порядка повторена для статусов, точек, справочников и шкафов.
- `check_name` скопирована для статусов, точек и ролей. Для категорий склада есть предел 100 знаков и запрет управляющих символов, здесь их нет.

**Решение.**

1. В `error.rs` добавить `pub(crate) fn check_version(entity: &'static str, id: i64, current: i64, expected: i64) -> Result<(), CoreError>`. Удалить четыре локальные функции (`stock/categories.rs`, `stock/catalog/write.rs`, `stock/balances.rs`, `orders/devices.rs`). Заменить прямые блоки в `checklists.rs`, `clients.rs` (`update`, строка 669), `clients_merge.rs` (2), `document_templates.rs`, `master_rates.rs`, `assignments/progress.rs`, `auth/roles.rs` (2), `auth/users.rs`, `auth/users/merge.rs` (2), `orders/update.rs` (строки 556 и 1279), `stock/items.rs` (632, 735, 792), `stock/catalog/write.rs` (252).
2. В `statuses.rs` добавить `pub(crate) fn order_changed(ordered: &[i64], seen: Option<&[i64]>, current: &[(i64, i32)]) -> Result<bool, CoreError>`. Порядок проверок прежний: полный набор, совпадение порядка (`false`), устаревший `seen`. `current` — пары id и `sort_order` в порядке экрана, для справочника после `sorted_items`. `check_permutation` и `check_seen_order` становятся закрытыми.
3. В `statuses.rs` оставить одну `pub(crate) fn check_name<'a>(name: &str, others: impl IntoIterator<Item = (i64, &'a str)>, own_id: Option<i64>) -> Result<String, CoreError>`.
4. Отдельным коммитом вызвать в `check_name` правила `categories::validate_name` (сейчас `pub(super)`: сделать `pub(crate)` и открыть через `stock/mod.rs`). Коды: `name`/`too_long` после 100 знаков, `name`/`invalid` для управляющих символов. Имя проверяется только при его изменении, поэтому старое длинное имя не мешает менять цвет. В `mistake` файла `apps/ui/src/lib/settings/named-catalog.svelte.ts` показать для этих кодов сообщение поля с сервера. Окна ролей уже показывают его.

Сохранить отличия: у устройства заказа сущность «устройство заказа», а `id` — номер заказа; у ставки мастера без записи `id = 0`; запись строк, журнал и сигнал `stock_changes` остаются в методах.

**Не менять:** составные и необязательные проверки — замыкания `conflict` в `orders/settlement.rs`, `orders/update.rs:1163` и `orders/handoff_write.rs`, `orders/devices/warranty.rs`, `orders/devices/change.rs:175`, `orders/payments.rs:532`, `documents/checklist.rs:32`, обе `check_affected`, `clients.rs:522`, `import/stock.rs:317`.

**Решение владельца:** ограничить ли имена статусов, точек и ролей 100 знаками, как категории склада? По умолчанию: да, только для новых и изменённых имён. Сохранённые имена не меняются.

- [x] Тесты: `check_version_reports_the_current_version` в `error.rs`; `order_changed_checks_set_then_order_then_seen` и `check_name_trims_and_finds_duplicates` в `statuses.rs`. Прежний порядок даёт `false` даже при устаревшем `seen`.
- [x] Шаги 1–3 и проверки: `cargo test -p mw-core --lib`, `cargo test -p mw-core --test catalogs --test users --test clients_merge --test stock --test stock_racks --test stock_categories --test stock_catalog --test devices --test checklists`.
- [x] Коммит: `Свести сверку версии, порядок и проверку имени к общим функциям`
- [x] Тест для шага 4 через `cores()` в `crates/mw-core/tests/catalogs.rs` и `crates/mw-core/tests/users.rs`: 101 знак — `too_long`, перевод строки внутри — `invalid`, смена цвета статуса со старым длинным именем проходит.
- [x] Шаг 4, `npx vitest run src/lib/settings/named-catalog.test.ts`.
- [x] Коммит: `Ограничить длину имён статусов, точек и ролей`

**Готово, когда** в `crates/mw-core/src` одна `check_version`, одна `check_name` и одна проверка перестановки.

### 12.6. Накопитель правок и загрузка живого заказа

**Важность:** мелкая · **Зависит от:** 2.1, 2.3, 2.4, 2.5, 2.7, 2.9, 3.4, 9.6, 9.8, 11.3, 11.6, 11.7, 11.10, 11.12, 11.13, 12.1, 12.5 · **Находки:** x-dup-rust-06, x-dup-rust-07, core-stock-b-03

**Где:** `crates/mw-core/src/orders/update.rs:49-95, 154-156`, `crates/mw-core/src/stock/items.rs:222-252`, `crates/mw-core/src/stock/parts.rs:33, 115-132`, `crates/mw-core/src/orders/payments.rs:431-437`, `crates/mw-core/src/stock/places.rs:77-82, 229-239`, `crates/mw-core/src/stock/photos.rs:40-53`, `apps/ui/src/lib/stock/PlaceDialog.svelte:203-212`, `apps/ui/src/lib/stock/StockPlaces.svelte:157`, `apps/ui/src/lib/stock/editor.svelte.ts:60-65`.

**Что не так.**

- `Diff`, макрос `apply!` и `trimmed` совпадают у заказов и склада. Они задают вид изменений в истории.
- Загрузка живого заказа написана отдельно для запчастей и платежей.
- На удалённую позицию склада фото и правка отвечают 422 `id`/`deleted`, а раскладка, остатки и операции — 404 «не найдена». Сетка шкафа `grid` повторена в `places.rs`.

**Решение.**

- Новый модуль `crates/mw-core/src/diff.rs` (новый): `Diff`, `note`, `trimmed(Option<String>)` и `apply!` через `pub(crate) use apply;`. В макросе писать `::serde_json::json!`, чтобы он не зависел от импорта.
- `live_order` уже вынесена в `orders/update.rs` и открыта через `orders/mod.rs` в 2.7. Так же открыть `load` под именем `load_order`. Удалить копии из `orders/payments.rs` и `stock/parts.rs` вместе с `ORDER_ENTITY`.
- В `stock/mod.rs` оставить один `live_item(conn, id) -> Result<stock_item::Model, CoreError>` с правилом из `photos::require_live`: нет строки — `NotFound`, позиция удалена — `deleted_error()`. Его вызывают `places.rs`, `balances.rs`, `operations/mod.rs` и `photos.rs`. `stock_returns` в `operations/returns.rs` только читает: там искать позицию с условием `deleted_at IS NULL`, как в `get_stock_item`, и по-прежнему отвечать `NotFound`. `grid` брать из `racks.rs`.
- После этого раскладка получает 422 с общим текстом «Проверьте введённые данные». В `PlaceDialog` и `unplace` из `StockPlaces` заменить `errorMessage` на `errorReason`, чтобы сотрудник видел причину. В `lostText` позиции считать потерянной и ошибку `validation` с полем `id` и кодом `deleted`, как в `apps/ui/src/lib/orders/editor.svelte.ts:103`.

Сохранить отличия: в `stock/parts.rs` удалённая позиция остаётся ошибкой поля `stock_item_id`; чтение удалённой позиции по-прежнему даёт 404; `trimmed(&str)` в `orders/create.rs` — другая функция.

**Не менять:** проверки `deleted_at` после `load` в остальных файлах `orders`. Клиентов на `Diff` не переводить.

- [x] Тест `deleted_item_refuses_places` в `crates/mw-core/tests/stock_places.rs` через `cores()`: после удаления позиции `put_stock`, `move_stock` и `unplace_stock` возвращают `("id", "deleted")`. Такая же проверка `save_stock_balance` и `transfer_stock` в `crates/mw-core/tests/stock_balances.rs`. До исправления приходит `NotFound`. `stock_returns` для той же позиции отвечает `NotFound` до и после правки.
- [x] Тест в `apps/ui/src/lib/stock/PlaceDialog.test.ts`: на 422 с `id`/`deleted` окно показывает сообщение поля, а не общую строку.
- [x] Тест в `diff.rs`: повторная подпись не дублируется, неизменённое поле не попадает в `changes`.
- [x] Исправление: сначала `diff.rs` и `live_order`, затем `live_item` вместе с интерфейсом.
- [x] Проверки: `cargo test -p mw-core --lib diff`, `cargo test -p mw-core --test orders_update --test order_parts --test order_payments --test stock --test stock_places --test stock_balances --test stock_photos --test stock_operations`, `npx vitest run src/lib/stock`.
- [x] Коммит: `Одинаково проверять удалённые заказы и позиции склада`

**Готово, когда** все команды записи склада отвечают на удалённую позицию одинаково, а история заказов и склада строится одним `Diff`.

### 12.7. Подписи выгрузок и способов оплаты

**Важность:** мелкая · **Зависит от:** 2.5, 4.16, 9.1, 9.7, 9.8, 9.11, 11.2 · **Находки:** core-reports-02, x-dup-rust-09, x-dup-ui-13, ui-cash-reports-a-02, ui-cash-reports-a-02s

**Где:** `crates/mw-core/src/export/mod.rs`, `crates/mw-core/src/export/report.rs:26-33, 163-169, 270-277`, `crates/mw-core/src/export/cash.rs:12-29`, `crates/mw-core/src/cash/read.rs:263-271`, `crates/mw-domain/src/payment.rs:14-22`, `apps/ui/src/lib/cash/view.ts:21-26`, `apps/ui/src/lib/cash/OperationDialog.svelte:69-78`, `apps/ui/src/lib/cash/PaymentPoint.svelte:19-34`, `apps/ui/src/routes/(app)/cash/+page.svelte:61-68`, `apps/ui/src/lib/cash/Overview.svelte:12-19`, `apps/ui/src/lib/cash/Breakdown.svelte:13-18`, `apps/ui/src/lib/stock/StockOperationDialog.svelte:50-60`.

**Что не так.**

- За один день файл отчёта называется «01.12.2026–01.12.2026», а файл кассы «01.12.2026». Архивная точка без заказов подписана без «(в архиве)».
- Способы оплаты на сервере названы дважды. Новый способ попадёт в итоги кассы как «Не указан».
- Касса в интерфейсе держит свои копии способов оплаты, «Без точки» и «(в архиве)». После переименования в `ru.ts` она покажет старое название.

**Решение на сервере.**

- В `export/mod.rs` рядом с `dmy` добавить `pub(crate) fn period_label(from: Option<NaiveDate>, to: Option<NaiveDate>) -> Option<String>`. При равных датах — одна дата, между разными — тире U+2013. Запасную подпись «за всё время» каждый файл подставляет сам, регистр букв прежний.
- Точку в `orders_sheet` и `report_filter_labels` подписывать через `crate::reports::point_title`.
- Добавить `PaymentMethod::label_ru(self) -> &'static str`. `export/cash.rs` и `cash/read.rs` берут подпись из него, без способа — «Не указан». Ключ `unknown` не менять.

**Решение в интерфейсе.** Остаются строки `ru.order.payments.methods`, `ru.order.noPoint`, `ru.order.pointArchived` и `app.activePoints`.

- `methods` в `cash/view.ts` становится ссылкой на `ru.order.payments.methods`, файлы кассы продолжают её использовать.
- Варианты «Наличные, Карта, Перевод» вынести в `apps/ui/src/lib/ui/payment-methods.ts` (новый) как `paymentMethods`. Использовать в `PaymentFields`, `OperationDialog`, `StockOperationDialog`; `IssuePayment` добавляет к ним значки.
- Колонки «Приход, Расход, Перемещения, Корректировки» объявить один раз как `operationColumns` в `cash/view.ts`. `Overview` добавляет к ним остатки на начало и конец.
- `app.points.filter((p) => !p.archived)` заменить на `app.activePoints` в `StockOperationDialog`, `StockAddDialog`, `StockPlaces`, `StockBalanceDialog`, `StockPickDialog`. В тестах с подменой `app` добавить `activePoints`.

Сохранить отличия: виды операций (`kinds`) и заголовки окон кассы остаются в единственном числе. `FiltersMenu` показывает выбранную архивную точку, `StockPointAssignmentDialog` получает точки параметром — их не менять. Остальные тексты кассы в `ru.ts` не переносить.

- [x] Тесты: `period_label` в `crates/mw-core/src/export/mod.rs` на пять сочетаний границ; `filter_label_marks_archived_point_without_orders` в `crates/mw-core/tests/report_xlsx.rs` через `all_backends()` — на листе «Итоги» рядом с «Точка» стоит «<имя> (в архиве)»; `payment_methods_have_russian_labels` в `crates/mw-domain/src/payment.rs`.
- [x] Правка сервера.
- [x] Правка интерфейса.
- [ ] Проверки: `cargo test -p mw-domain payment`, `cargo test -p mw-core --lib export`, `cargo test -p mw-core --test report_xlsx --test cash --test exports`, `npx vitest run src/lib/cash src/lib/stock src/lib/orders`, `npx playwright test cash stock-operations reports`.
- [x] Коммит: `Брать подписи точек, периодов и способов оплаты из одного места`

**Готово, когда** подпись способа оплаты задана один раз на сервере и один раз в `ru.ts`, а отчёт за день называется одной датой.

### 12.8. Расчёт остатка в интерфейсе

**Важность:** мелкая · **Зависит от:** 2.1, 2.2, 4.13, 12.1 · **Находки:** x-money-time-02, domain-money-03

**Где:** `crates/mw-domain/src/settlement.rs:34-41, 62-69, 97-104`, `apps/ui/src/lib/orders/view.ts:745-769` (`settlementBalance`, `needsReview`).

**Что не так.** Карточка повторяет расчёт сервера, чтобы показывать итог по ещё не сохранённой цене. Без цены сервер требует сверки при любом решении, кроме `open` и `historical`, а интерфейс — только для трёх. Сейчас такие заказы не создаются, но правила могут разойтись дальше. Поле `SettlementTotals::refund` никто не читает, а касса считает возврат по другому правилу.

**Решение.** Обе реализации остаются: перенести расчёт только на сервер нельзя. Их связывает общая таблица примеров в тестах.

- В `needsReview` при `balance === null` возвращать `true`, если решение есть и это не `open` и не `historical`. Для заказа без решения — `false`. Условие `paid !== null` в `OrderPayments` сохранить.
- Удалить `refund` и его расчёт. Переплату интерфейс по-прежнему берёт из отрицательного остатка.

Таблица примеров. Суммы в рублях, прочерк — значения нет.

| Решение | Цена | Оплачено | Остаток | Сверка |
| --- | --- | --- | --- | --- |
| open | — | 0 | — | нет |
| historical | 5000 | 0 | — | нет |
| settled | 3500 | 1000 | 2500 | да |
| settled | 3500 | 3500 | 0 | нет |
| collectible | 3500 | 1000 | 2500 | нет |
| collectible, previous, waived, buyout | — | 0 | — | да |
| review | 3500 | 3500 | 0 | да |
| open | 1000 | 1500 | −500 | нет |

**Не менять:** `settlementLabel`, `isDebt`, правила возврата в `crates/mw-core/src/cash/refunds.rs`.

- [x] Тест: одна и та же таблица в `apps/ui/src/lib/orders/view.test.ts` и в тестах `settlement.rs`, в каждой комментарий со ссылкой на вторую. До исправления в интерфейсе падают строки `collectible`, `previous` и `buyout` без цены.
- [x] Исправление. В `settlement_cases` вместо `extra.refund` проверить `extra.balance == Some(rub(-200))`, из теста задачи 2.1 проверку `refund` убрать.
- [x] Проверки: `cargo test -p mw-domain settlement`, `cargo check --workspace`, `npx vitest run src/lib/orders/view.test.ts src/lib/orders/OrderPayments.test.ts`.
- [x] Коммит: `Сверить расчёт остатка в интерфейсе с правилами сервера`

**Готово, когда** одна таблица примеров проходит в Rust и TypeScript, а поля `refund` нет.

### 12.9. Справочники: одно состояние и общий поиск

**Важность:** мелкая · **Зависит от:** 9.8, 10.6, 12.7 · **Находки:** x-dup-ui-10, x-dup-ui-09, ui-stock-a-07, x-dup-ui-14

**Где:** `apps/ui/src/lib/settings/catalog.svelte.ts:63-155, 215-237`, `apps/ui/src/lib/settings/named-catalog.svelte.ts:44-162`, `apps/ui/src/lib/stock/StockAddDialog.svelte:129-135, 190-195, 227-232`, `apps/ui/src/lib/stock/StockFields.svelte:107-114`, `apps/ui/src/lib/stock/StockPanel.svelte:108-125`, `apps/ui/src/lib/stock/fields.ts`.

**Что не так.**

- Чтение, действия и перестановка с откатом написаны дважды: для справочников и для статусов с точками. Задача 10.6 правит одни и те же ошибки в обеих копиях.
- Запрос «стекло защитное» не находит «Защитное стекло» в настройках, хотя внутри заказа находит.
- Форма новой позиции и карточка отдельно загружают справочники и отдельно составляют подсказку наименования.

**Решение.**

1. Общее ядро — `createCatalogState` в `apps/ui/src/lib/settings/catalog-state.svelte.ts` (новый). Параметры: `source`, `label`, `mistake`, `withCounts`, `changed?`. `source()` возвращает `{ list, usage, reorder }` и вызывается один раз в начале каждой операции. Поэтому запрос и откат относятся к тому справочнику, с которого начали. Ядро даёт `items`, `counts`, `loading`, `loadError`, `row`, `load`, `refresh`, `act`, `reorder`, `clear`. Сюда же перенести `mergeOrder`, `usageCounts` и `CatalogRow`.
2. `createNamedCatalog` остаётся тонкой обёрткой. `createCatalog` добавляет `kind`, `query`, `rewrite` и очистку при смене справочника. Набор полей у обоих не меняется.
3. Удалить `fold`. В `matches` использовать `matchesQuery(i.value, query)` из `#lib/format/search.js`.
4. В `stock/fields.ts` добавить `generatedStockName(parts: Pick<NewStockItem, 'part_type' | 'device_type' | 'brand' | 'model' | 'color'>): string` и `loadStockDictionaries()`. Первая обрезает пробелы, пропускает пустые части и соблюдает порядок `mw_domain::stock::derived_name`. Вторая возвращает четыре списка строк, при ошибке отдельного справочника — пустой. Отмена позднего ответа остаётся в эффектах компонентов.

Сохранить отличия: тексты ошибок у справочников и имён разные; `changed` вызывается только для статусов и точек; `rewrite` не проходит через `act`.

- [x] Тест в `apps/ui/src/lib/settings/catalog.test.ts`: запросы «стекло защитное» и «защитное  стекло» с двумя пробелами оставляют «Защитное стекло». До исправления список пуст.
- [x] Тест в `apps/ui/src/lib/stock/fields.test.ts`: порядок частей, обрезка пробелов, пропуск пустых.
- [x] Шаги 1–2. Тесты `catalog.test.ts` и `named-catalog.test.ts` проходят, меняется только импорт `mergeOrder`.
- [x] Шаги 3–4. Закрыть пункт о справочниках и подсказке наименования в `docs/superpowers/plans/TODO.md`.
- [ ] Проверки: `npx vitest run src/lib/settings src/lib/stock`, `npx playwright test settings-dictionaries settings-statuses stock`.
- [x] Коммит: `Вести справочники и статусы одним состоянием`

**Готово, когда** перестановка с откатом написана один раз, а поиск в справочниках не зависит от порядка слов.

### 12.10. Списки, истории и подсказки

**Важность:** мелкая · **Зависит от:** 4.1, 4.2, 4.3, 4.4, 4.5, 4.16, 9.3, 9.5, 9.7, 9.9, 9.11, 9.12, 10.3, 10.4, 11.4 · **Находки:** x-dup-ui-06, x-dup-ui-08, x-dup-ui-12, x-dup-ui-07

**Где:** `apps/ui/src/routes/(app)/orders/+page.svelte:136-146, 585-601`, `apps/ui/src/routes/(app)/clients/+page.svelte:87-97, 218-234`, `apps/ui/src/routes/(app)/stock/+page.svelte:268-277, 531-547`, `apps/ui/src/lib/cash/Filters.svelte:75-83`, `apps/ui/src/lib/orders/FiltersMenu.svelte:123-149`, `apps/ui/src/lib/intake/IntakeSheet.svelte:664-702`, `apps/ui/src/lib/checklists/TemplateEditor.svelte:125-152`, `apps/ui/src/lib/reports/ReportFilters.svelte:145-162`, `apps/ui/src/lib/stock/history.svelte.ts:50-80`, `apps/ui/src/lib/stock/load/LoadLinkSearch.svelte`, `apps/ui/src/lib/stock/catalog/StockLinkPicker.svelte`.

**Что не так.**

- Поле фильтра и уведомление о непрочитанной странице скопированы на трёх экранах. Четвёртая копия поля появляется в кассе в задаче 9.11.
- Подсказки из прошлых заказов загружают четыре копии одной функции. Две из них не отменяют прежний запрос, и сервер ищет лишнее.
- История позиции склада после большого числа новых записей начинается заново, но под ней остаётся старое сообщение об ошибке.
- При загрузке прайса в окне «Связать с позицией» не видны бренд и цена, а в каталоге поставщиков видны.

**Решение.**

1. `apps/ui/src/lib/app/ListFilterField.svelte` (новый): параметры `filter` (результат `createListFilter`), `label`, `placeholder`. Внутри `TextInput`, значок и `Kbd`. Подключить на трёх экранах и в кассе. Обёртка `.filter` и её стили остаются на страницах: у склада своя ширина.
2. `apps/ui/src/lib/app/page-failure.svelte.ts` (новый): `toastPageFailure(list: () => PagedList<…>, title: string): void` с нынешним эффектом. Подключить на трёх экранах. Список передаётся функцией, потому что склад переключает действующие и архивные позиции. В кассе показ ошибки не менять.
3. `createValueSuggestions({ field, text, brand?, enabled })` в `apps/ui/src/lib/orders/value-suggestions.svelte.ts` (новый). Возвращает `values: string[]`. Пауза 200 мс, прежний запрос отменяется, отказ сервера молча пропускается. Время ожидания в тестах фильтров обновить, если оно задано под прежние 150 мс. Прежние значения остаются до ответа и очищаются только при смене бренда. Условия `open`, `intake.isOpen`, `settings && linked && !standard` и условие отчёта передаются через `enabled`.
4. `apps/ui/src/lib/stock/catalog/CatalogSearch.svelte` (новый): поле, `catalogList`, ошибка с повтором, «ещё», пустой результат. Параметры: `load`, `label`, `placeholder`, `line: (row) => { title; details; price }`, `onpick`. `StockLinkPicker` и `LoadLinkSearch` остаются обёртками в `Dialog`. Для позиции обе берут одну функцию строки: наименование, артикул, бренд, модель, цвет, цена. Правило высоты поля на телефоне перенести в новый файл вместе с записью в `apps/ui/src/lib/design/tokens.test.ts`.
5. Историю заказа и склада не объединять. У заказа один запрос на 500 записей заполняет два списка, у склада один список по 20. Общие `mergeHistory` и `historyCursor` уже используются. В `createStockHistory` при начале заново сбрасывать `moreFailed`.

**Не менять:** `StockCompatibility` (объединяет два источника), `StockPickDialog` и `PlaceDialog` (выбор точки и количества), отложенное применение фильтра в `typed()` отчётов.

- [x] Тесты: `apps/ui/src/lib/orders/value-suggestions.svelte.test.ts` (новый) — после двух быстрых правок один запрос, отменённый ответ не виден, смена бренда очищает модели, при `enabled = false` запроса нет; `apps/ui/src/lib/app/page-failure.svelte.test.ts` (новый) — ошибка при пустом списке не показывается, при непустом есть одно уведомление с «Повторить».
- [x] Тест в `apps/ui/src/lib/stock/history.svelte.test.ts`: догрузка не удалась, затем `refresh` вернул полную страницу более новых записей — `moreFailed` равно `false`. До исправления `true`.
- [x] Тест в `apps/ui/src/lib/stock/load/StockLoadSheet.test.ts`: в окне выбора позиции видны бренд и цена. Имя кнопки в этом тесте обновить.
- [x] Шаги 1–2, затем 3, затем 4–5.
- [ ] Проверки: `npx vitest run src/lib/app src/lib/orders src/lib/intake src/lib/checklists src/lib/reports src/lib/stock src/lib/cash src/lib/design`, `npx playwright test orders clients stock cash intake stock-load stock-catalog`.
- [x] Коммит: `Использовать общие поле фильтра, подсказки и выбор позиции`

**Готово, когда** `orderValues` вызывается только из общего загрузчика и `StockCompatibility`, а оба окна связи показывают одинаковые строки.

### 12.11. Группа переключателей, роль, кнопка заказа

**Важность:** мелкая · **Зависит от:** 4.7, 4.8, 10.10 · **Находки:** x-dup-ui-11, x-dup-ui-15, x-dup-ui-16

**Где:** `apps/ui/src/lib/settings/MergeDialog.svelte:78-88`, `apps/ui/src/lib/settings/UserMergeDialog.svelte:114-133`, `apps/ui/src/lib/settings/NetworkAddress.svelte:31-38`, `apps/ui/src/lib/checklists/SkipChecksDialog.svelte:57-67`, `apps/ui/src/lib/settings/UserAddDialog.svelte:113-123`, `apps/ui/src/lib/settings/UserEditDialog.svelte:172-178`, `apps/ui/src/lib/reports/MovesReport.svelte:62-64, 125-141`, `apps/ui/src/lib/import/ReportView.svelte:105-109, 310-326`.

**Что не так.**

- Выбор одного варианта из списка свёрстан четыре раза. Рамка фокуса вокруг строки есть только у выбора адреса, в объединении значений справочника выбранная строка не выделена.
- Подпись «Роль» со справкой собрана вручную в двух окнах и не связана с полем, хотя `Select` умеет это сам.
- Номер заказа в отчёте о перемещениях и в отчёте импорта рисуют свои стили вместо `Button`.

**Решение.**

- `apps/ui/src/lib/ui/RadioList.svelte` (новый): `items`, `key(item)`, `value` (привязка), `label` или `ariaLabel`, `disabled`, сниппет `row(item)`. Корень — `fieldset` с `role="radiogroup"`, имя группы из `$props.id()`. Экспортировать из `apps/ui/src/lib/ui/index.ts` и показать в `apps/ui/src/routes/design/sections/Fields.svelte`. Перевести четыре места и удалить их стили строк. `NetworkAddress` после 10.10 получает `options`: ключ и значение — `value`, в строке — `label`.
- В окнах пользователя передать в `Select` `label={t.role}` и `help={ru.help.users.role}`, удалить `.role-head` и `.role-label`. В окне добавления рядом с подписью появится «*». Импорт `HelpHint` удалить только в `UserAddDialog`: в `UserEditDialog` он нужен для отключения записи.
- В отчётах заменить `button.order` на `<Button size="sm" class="num">`, как в `apps/ui/src/lib/reports/DebtsReport.svelte`.

Сохранить у вызывающих: поле «Своя причина», прокрутку длинного списка пользователей, моноширинный адрес, число заказов справа. Переключатели в таблице `apps/ui/src/lib/clients/MergeDialog.svelte` не переводить: там сравниваются столбцы.

Повтор `daysIn` в `apps/ui/src/lib/intake/draft.ts` исчезает в 12.14 вместе с неиспользуемым расчётом гарантии. Заменять его здесь не нужно.

**Решение владельца:** сделать ли строки выбора одинаковыми во всех четырёх местах? По умолчанию: да, как при выборе адреса сети — с рамкой, выделением выбранной строки и видимым фокусом. Это самый полный из нынешних вариантов.

- [x] Тест `apps/ui/src/lib/ui/RadioList.test.ts` (новый): группа доступна по имени, выбор меняет значение, `disabled` блокирует все варианты, две группы на странице независимы.
- [x] Тест в `apps/ui/src/lib/settings/users-page.test.ts`: в окне добавления видимая подпись «Роль» — элемент `label`, связанный с полем, кнопка «Что такое «Роль»» на месте. До исправления подпись — `span` без связи.
- [x] Исправление. Если проверка искала `fieldset` по роли `group`, заменить роль на `radiogroup`.
- [ ] Проверки: `npx vitest run src/lib/ui/RadioList.test.ts src/lib/settings src/lib/checklists src/lib/reports`, `npx playwright test settings-users settings-dictionaries help-everywhere checklists reports import`.
- [x] Коммит: `Добавить общий список с выбором одного варианта`

**Готово, когда** вертикальный выбор одного варианта виден в `/design` и используется в четырёх местах.

### 12.12. Панели свойств шаблона и предпросмотр

**Важность:** средняя · **Зависит от:** 4.10, 10.7, 10.8 · **Находки:** ui-templates-print-b-04, ui-templates-print-b-07, ui-templates-print-a-07, ui-templates-print-a-06

**Где:** `apps/ui/src/lib/templates/props/BarcodeProps.svelte`, `apps/ui/src/lib/templates/props/ColumnsProps.svelte`, `apps/ui/src/lib/templates/props/CopyLabelProps.svelte`, `apps/ui/src/lib/templates/props/LogoProps.svelte`, `apps/ui/src/lib/templates/props/PatternProps.svelte`, `apps/ui/src/lib/templates/props/QrProps.svelte`, `apps/ui/src/lib/templates/props/SignaturesProps.svelte`, `apps/ui/src/lib/templates/props/SpacerProps.svelte`, `apps/ui/src/lib/templates/props/TextProps.svelte` (начало каждого файла, функция `set`), `apps/ui/src/lib/print/DocumentPreview.svelte:111-137`, `apps/ui/src/lib/templates/TemplatePreview.svelte:43-71`, `apps/ui/src/lib/print/platform.ts:37-87`, `apps/ui/src/lib/print/print.svelte.ts:340-341`.

**Что не так.**

- Девять панелей содержат одну и ту же запись блока и шагов отмены, шесть — один выбор выравнивания. У графического ключа и подписи экземпляра над кнопками выравнивания уже нет видимой подписи.
- Панель QR-кода держит свой список документов без заказа. При новом виде документа она предложит ссылку, которая не напечатается.
- Превращение страниц PNG в картинки повторено в двух предпросмотрах.
- Выбор принтера по умолчанию в `platform.ts` недостижим: имя принтера уже выбрано в `print.svelte.ts`.

**Решение.**

- `apps/ui/src/lib/templates/props/block-props.svelte.ts` (новый): `blockProps(editor: () => TemplateEditor, path: () => BlockPath, type)` возвращает `block`, `body` нужного типа и `set(patch, field?)`. Ключ шага отмены прежний: «путь.поле». В панелях оставить `const body = $derived(p.body)`, иначе TypeScript не сохранит тип в обработчиках.
- `apps/ui/src/lib/templates/props/AlignField.svelte` (новый): видимая подпись и `SegmentedControl`, параметры `value`, `onchange`, `disabled?`, `hint?`. Использовать в шести панелях.
- В `QrProps` вызвать `forOrder(editor.template.kind)` из `#lib/print/print.svelte.js`, локальную переменную назвать `withOrder`.
- В `apps/ui/src/lib/print/pages.ts` добавить `pageUrls(pages: readonly string[]): string[]` и `freeUrls(urls: readonly string[]): void`. При повреждённой странице `pageUrls` освобождает уже созданные адреса и пробрасывает ошибку.
- Сделать `printer: string` обязательным в `printPdf` и `printPages`. Удалить `resolvePrinter`, строку `ru.print.noDefaultPrinter` и сравнение по тексту в `noPrinter`.

Сохранить отличия: `choose` в `QrProps` записывает блок сам; у текста с нумерацией выравнивание отключено с пояснением; `DocumentPreview` освобождает картинки при очистке эффекта, `TemplatePreview` — после замены страниц и при закрытии. `FieldsProps`, `CopiesField` и `TypstCodeProps` не переводить: они записывают иначе.

- [ ] Тест `apps/ui/src/lib/templates/props/PatternProps.test.ts` (новый): виден текст «Выравнивание», выбор «Справа» даёт `body.align = 'right'`, один `editor.undo()` возвращает прежнее значение. До исправления подписи нет.
- [ ] Тест в `apps/ui/src/lib/templates/props/QrProps.test.ts`: для `intake_act`, `sticker`, `blank_intake_act`, `cell_sticker` пункт «Статус заказа» есть только тогда, когда `forOrder(kind)` истинно.
- [ ] Тест в `apps/ui/src/lib/print/pages.test.ts`: для `['iVBORw0KGgo=', '%%%']` функция бросает ошибку, а `revokeObjectURL` вызван один раз с первым адресом.
- [ ] Исправление. Удалить из `platform.test.ts` два теста о принтере по умолчанию, из `print.test.ts` — тест о сообщении «Принтер по умолчанию не задан».
- [ ] Проверки: `npx vitest run src/lib/templates src/lib/print`, `npx playwright test template-editor print bulk-print`.
- [ ] Коммит: `Убрать повторы в панелях шаблона и предпросмотре`

**Готово, когда** `replaceBlock` в девяти панелях вызывается через `blockProps` (кроме `choose`), а выбор принтера остался только в `print.svelte.ts`.

### 12.13. Даты, тексты и деньги через общие модули

**Важность:** мелкая · **Зависит от:** 4.1, 4.3, 4.4, 4.14, 9.11, 10.2, 10.3, 10.4, 12.10 · **Находки:** ui-intake-a-04, ui-intake-a-03s, ui-intake-a-04s, ui-intake-b-03s, ui-kit-d-07, ui-orders-d-08

**Где:** `apps/ui/src/lib/devices/DeviceList.svelte:91-93`, `apps/ui/src/lib/devices/DeviceVisits.svelte:45-47`, `apps/ui/src/lib/devices/DeviceHistoryDialog.svelte:58, 178`, `apps/ui/src/lib/intake/DeviceChoice.svelte:174-180`, `apps/ui/src/lib/intake/IntakeSheet.svelte:976-981, 1137-1139`, `apps/ui/src/lib/checklists/ChecklistWizard.svelte:726-728`, `apps/ui/src/lib/orders/WarrantyCaseDialog.svelte:199-211`, `apps/ui/src/lib/orders/WarrantyDecision.svelte:52`, `apps/ui/src/lib/orders/parts.svelte.ts:116`, `apps/ui/src/routes/design/sections/Charts.svelte:11`.

**Что не так.**

- Четыре места дописывают время к дате гарантии, хотя `formatDate` принимает дату без времени.
- «Без серийного номера», «Сначала сохраните изменения заказа», «Гарантия до…» и подсказка о смене устройства повторены в нескольких компонентах.
- Запчасти и приём сами решают, потерян ли ответ сервера. Если правило `uncertainWrite` изменится, повтор списания может уйти с новым ключом, и запчасть спишется дважды.
- Витрина графиков округляет копейки своей функцией.

**Решение.**

- Везде вызывать `formatDate(x)` без склейки. Новую функцию не добавлять: имя `formatDay` в `date.ts` уже занято.
- В `ru.devices` добавить `noSerial`, `saveOrderFirst`, `warrantyUntil(date)` («Гарантия до …») и `warrantyExpired(date)` («Гарантия истекла …»). Заменить ими повторы.
- Подсказку «Устройство изменилось…» положить в `ru.intake.templateDeviceChanged` и взять в приёме и в осмотре. Условия показа не менять: в приёме включение сохранения уже убирает признак `deviceChanged`.
- В `parts.svelte.ts` и `IntakeSheet` использовать `uncertainWrite` из `apps/ui/src/lib/orders/write-context.ts`. В приёме условие — `timedOut || uncertainWrite(e)`.
- В `Charts.svelte` передать `format={formatMoney}`.

Сохранить отличия: `DeviceList` пишет «на гарантии до …» из `ru.intake`, потому что показывает только действующие гарантии; `DeviceVisits` пишет «Гарантия до …» и для прошедших сроков; `startOfDay` и границы фильтра в `orders/view.ts` нужны для запросов. Одноразовые тексты в `ru.ts` не переносить.

- [ ] Тест в `apps/ui/src/lib/format/date.test.ts`: `formatDate('2027-01-31')` равно «31.01.2027» и результату для `'2027-01-31T00:00:00'`. Он закрепляет правило и проходит до правки.
- [ ] Исправление.
- [ ] Проверки: `npx vitest run src/lib/format src/lib/devices src/lib/intake src/lib/orders src/lib/checklists`, `npx playwright test devices intake order-parts warranty-complaint`.
- [ ] Коммит: `Брать даты, общие тексты и признак потерянного ответа из общих модулей`

**Готово, когда** `rg "\+ 'T00:00:00'|Без серийного номера|Сначала сохраните изменения заказа" apps/ui/src/lib` находит строки только в `ru.ts` и тестах.

### 12.14. Лишний код интерфейса

**Важность:** мелкая · **Зависит от:** 4.3, 4.4, 4.9, 4.10, 8.10, 9.2, 10.3, 10.7, 10.9, 10.11, 12.13 · **Находки:** ui-kit-a-04, ui-kit-b-06, ui-kit-c-06, ui-kit-d-06, ui-intake-b-02s, ui-mobile-support-08, ui-templates-print-b-08, x-ui-architecture-06

**Где:** `apps/ui/src/lib/ui/ChipGroup.svelte`, `apps/ui/src/lib/ui/PeriodPicker.svelte`, `apps/ui/src/lib/ui/Divider.svelte`, `apps/ui/src/lib/ui/index.ts:22, 47`, `apps/ui/src/routes/design/sections/Charts.svelte:2, 13-22, 67-71`, `apps/ui/src/routes/design/sections/Basics.svelte:16, 81`, `apps/ui/src/routes/(app)/+layout.svelte:64, 389`, `apps/ui/src/lib/app/undo.svelte.ts:24-48`, `apps/ui/src/lib/intake/draft.ts:204-227, 780-812`, `apps/ui/src/lib/demo/fake.ts:235-276`, `apps/ui/src/lib/templates/history.svelte.ts:51-55`, `apps/ui/src/lib/templates/order-search.svelte.ts:20-21, 86-88`, `apps/ui/src/lib/templates/ops.ts:134-135`, `apps/ui/src/lib/templates/editor.svelte.ts:43-44`, `apps/ui/src/lib/i18n/ru.ts`.

**Что не так.** Часть кода видят только витрина и тесты. Витрина предлагает устаревшие компоненты, а тесты гарантии в приёме проверяют расчёт, который давно выполняет сервер. Сочетание отмены зарегистрировано дважды, и что сработает, зависит от порядка монтирования.

**Решение.** Удалить:

1. В `ChipGroup` — `allowCustom`, `customLabel`, `oncreate`, поле ввода, `extra`, `commit` и их стили. Свои значения добавляет `MultiCombobox`. Убрать эти параметры из витрины и `FieldHarness.test-helper.svelte`, два теста из `ChipGroup.test.ts`, строку `ru.fields.custom`.
2. `PeriodPicker.svelte`, `PeriodPicker.test.ts`, `Divider.svelte`, их экспорт и примеры, строки `ru.period.from` и `ru.period.to`. Рабочий выбор периода — `DateRangePicker`. Модуль `period.ts` и остальные строки `ru.period` оставить. В таблице компонентов `docs/superpowers/specs/2026-11-15-ui-design-system-design.md` убрать `Divider` и «+ своё» у `ChipGroup`.
3. Регистрацию отмены в `(app)/+layout.svelte` и метод `undo.run`. Остаётся `toast.undoLast` в `Toaster`: он работает и на `/design`. `undo.push`, список `entries` и сообщение об ошибке отмены сохранить. Регистрацию в `TemplateEditor.svelte` не менять.
4. В `intake/draft.ts` — `serialHits`, `warrantyUntil`, `underWarranty`, `asMillis`, `daysIn`, их тесты и лишние импорты. У `readText`, `readList`, `readMoney` убрать `export`. В `docs/superpowers/plans/TODO.md` пункт о `warrantyUntil` направить на расчёт сервера в `crates/mw-core/src/orders/devices/read.rs`.
5. `makeDictionaries` с тестом. `DEVICES`, `MALFUNCTIONS` и `MASTERS` нужны `makeOrders`.
6. `reset` в истории шаблона и `offered` в поиске заказа вместе с тестами. `Choice` удалить, `Selection` перенести в `ops.ts`. Отсев повторов в `known` оставить.
7. В `ru.ts` — `stock.places.itemNone`, `stock.places.searchLabel`, `intake.inService`, `orderParts.giveBackLabel`, `reports.groupByMaster`, `groupByPoint`, `groupByType`, `groupByBrand`, `groupBySource`, `media.addFile`, `support.events.network.requestFailed`. Ключи, которые выбираются по коду ошибки, не трогать.

- [ ] Тест в `apps/ui/src/lib/app/undo.test.ts`: после `undo.push` вызов `toast.undoLast()` выполняет действие один раз, повторный возвращает `false`, при отказе видна ошибка. В `undo.test.ts` и `orders/actions.test.ts` заменить `undo.run()` на `toast.undoLast()` и дождаться результата через `vi.waitFor`.
- [ ] Тест в `apps/ui/src/lib/ui/toast/Toaster.test.ts`: Ctrl/⌘+Z вне поля отменяет последнее действие один раз.
- [ ] Пункты 3 и 4. Коммит: `Оставить одну отмену последнего действия и убрать старый расчёт гарантии`
- [ ] Пункты 1, 2, 5–7. Коммит: `Удалить неиспользуемые компоненты и тексты интерфейса`
- [ ] Проверки: `npm run check`, `npx vitest run src/lib/app src/lib/ui src/lib/intake src/lib/orders src/lib/templates src/lib/demo`, `npx playwright test basics fields layers template-editor`.

**Готово, когда** поиск удалённых имён по `apps/ui/src` ничего не находит, а проверка типов проходит.

### 12.15. Лишний код сервера и сборки

**Важность:** мелкая · **Зависит от:** 3.7, 3.10, 4.8, 5.13, 11.1 · **Находки:** x-dup-rust-10, build-scripts-05, build-scripts-06

**Где:** `crates/mw-core/src/search_index.rs:259-295`, `crates/mw-core/src/clients.rs:745-757`, `crates/mw-core/src/auth/users.rs:654, 722-734`, `apps/desktop/scripts/update-release.mjs:260-277, 297-350`, `apps/desktop/scripts/update-release.test.mjs:61-70, 88-260`, `apps/desktop/scripts/release-inputs.mjs:34-69`, `apps/desktop/scripts/release-inputs.test.mjs:27-54`, `docs/update-release.md:125`.

**Что не так.**

- `reindex_search`, `find_clients` и `change_own_password` вызывают только тесты, но они входят в рабочую сборку и выглядят как команды администратора.
- `prepareDraft` и режимы `draft` и `vps` больше не участвуют в выпуске. Их тесты проходят, даже если сломан настоящий путь загрузки.
- Проверка сборки содержит исключение для прерванного выпуска 0.1.9, который уже опубликован.

**Решение.**

- Трём методам поставить `#[cfg(any(test, feature = "testing"))]`. В `search_index.rs` — только на `reindex_search` и на импорты, которые нужны только ему: в том же `impl Core` после 11.1 находится рабочая `refresh_search_index`. Комментарии о смене пароля направить на `change_own_password_with_check`. `refresh_search_index` и общий с ней проход порциями не менять.
- Удалить `prepareDraft`, ветки `vps` и `draft` в `main()` и ставшие лишними импорты. Последняя проверка режима допускает только `notes`. Оставить `github()`, `signVps`, `verifyVps`, `manifestFiles`, `packages`, `saveNotes`.
- Тесты пакетов вызывают `manifestFiles` напрямую: неверный номер, нет подписи DEB, чужая подпись или ключ, подмена пакета, дубликаты и небезопасные имена. Порядок файлов с `latest.json` в конце проверяется там же. Проверки черновика (опубликован, непустой, чужой тег, текст не на русском) перевести на `saveNotes`. Остальные тесты `prepareDraft` удалить: посторонний и изменённый файл уже проверяют тесты `syncDraft` в `release-files.test.mjs`.
- В `verifyBuild` требовать `run.conclusion === 'success'` для любой версии. В `docs/update-release.md` три предложения, начиная с «Для начатого по прежней схеме выпуска 0.1.9», заменить на «Все задания исходной сборки обязаны завершиться успешно».

**Не менять:** `.github/workflows/` и сделанное в 3.10.

- [x] Тест в `release-inputs.test.mjs`: тест прежнего запуска заменить одной проверкой — тот же состав заданий с `conclusion: 'failure'` отклоняется и для версии 0.1.9. До исправления он допускается.
- [x] Правка Rust. Проверки: `cargo clippy -p mw-core --all-targets -- -D warnings`, `cargo test -p mw-core --test search_index --test users --test clients --test stock_compatibility`, а из `apps/desktop/src-tauri` — `cargo clippy --all-targets -- -D warnings` (там `mw-core` собирается без `testing`).
- [x] Коммит: `Оставить тестовые команды ядра только в тестовой сборке`
- [x] Правка сценариев выпуска. Проверка из `apps/desktop`: `node --test scripts/*.test.mjs`.
- [x] Коммит: `Удалить прежний путь загрузки выпуска и исключение 0.1.9`

**Готово, когда** `rg "prepareDraft|RELEASE_DRAFT_ID|0\.1\.9" apps/desktop/scripts` находит только номер версии в тестовых данных, а настольная программа собирается без предупреждений.

## Завершение этапа

- [ ] Rust из корня, с `MW_TEST_PG_URL` для PostgreSQL: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --workspace`, `cargo test --workspace`. Из `apps/desktop/src-tauri` — те же `fmt`, `clippy`, `check`, `test`.
- [ ] Интерфейс из `apps/ui`: `npm run verify && npm run test:e2e` в Chromium и WebKit.
- [ ] Контракт API не должен измениться: `cargo test -p mw-api --test contract` без обновления, `git diff --stat crates/mw-api` пуст.
- [ ] Сценарии выпуска из `apps/desktop`: `node --test scripts/*.test.mjs`.
- [ ] Сравнить объём кода до и после этапа (`git diff --stat`). Для задач, где кода стало больше, записать причину.
- [ ] Итог этапа записан в журнал: что проверено, что осталось непроверенным, какие решения владельца приняты по умолчанию.
