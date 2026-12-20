# Этап 2. Деньги и заказы

> Выручка, остаток и оплата мастеру перестают уходить в минус из-за скидки. Перенос из MyWork 2 сохраняет ту сумму, которую заплатил клиент. Повтор запроса не создаёт второй платёж и не перекладывает детали дважды, а устаревшая карточка не снимает чужую выдачу. [Обзор и очерёдность](2026-12-20-review.md) · [Результаты проверки](../../../review.md)

## Особенности этапа

- Команды `cargo` выполняются из корня, `npx vitest` — из `apps/ui`. Для проверки обеих СУБД до запуска задайте `MW_TEST_PG_URL` (`docs/development/testing.md`, «Базы данных»). Без неё `all_backends()` проверит только SQLite.
- Контракт API меняют задачи 2.2, 2.5 и 2.6: `MW_UPDATE_CONTRACT=1 cargo test -p mw-api --test contract -- --test-threads=1`. Сгенерированные файлы входят в коммит той же задачи.
- Уже сохранённые деньги этап не переписывает. Два связанных с этим вопроса владельцу — в 2.1 и 2.2.

### 2.1. Скидка и суммы заказа в допустимых пределах

**Важность:** серьёзная · **Зависит от:** — · **Находки:** domain-money-01, x-money-time-01, core-orders-b-02, core-orders-b-01, x-money-time-03

**Где:**
- `crates/mw-domain/src/money.rs:52-68` (`PriceAdjustment::resolve`), `crates/mw-domain/src/payment.rs:24-32`, `crates/mw-domain/src/settlement.rs:62-105` (`calculate_settlement`)
- `crates/mw-core/src/orders/update.rs:96-152` (`apply_price_rules`), `:181`, `:617-629`, `:1347`; `crates/mw-core/src/orders/create.rs:172-181`; `crates/mw-core/src/clients.rs:616-625` (`update_client`)
- `crates/mw-core/src/reports/orders.rs:543-613`, `crates/mw-core/src/documents.rs:1152`, `crates/mw-core/src/export/orders.rs:160`
- `apps/ui/src/lib/orders/view.ts:726-737` (`orderTotal`), `apps/ui/src/lib/ui/AdjustmentInput.svelte`

**Что не так.** Процентная скидка ограничена 100 %, а скидка суммой — ничем.
- У клиента постоянная скидка 500 ₽. Она копируется в заказ без цены, затем мастер ставит цену 300 ₽. Итог −200 ₽: карточка показывает «Переплата 200 ₽», отчёт уменьшает выручку, прибыль и оплату мастеру. То же при снижении цены ниже сохранённой скидки.
- У цены, скидки, срочности, расходов и оценки на сервере нет верхнего предела. Слишком большая сумма ломает сортировку списка по остатку и отчёты.

**Решение.** При записи каждая сумма — от 0 до `MAX_PAYMENT`, а скидка не больше базовой цены: процент тоже считается от неё. При чтении старых заказов скидка ограничена ценой вместе со срочностью. Так меняются только отрицательные итоги: выданный заказ с ценой 300 ₽, срочностью 500 ₽ и скидкой 500 ₽ оплачен на 300 ₽ и не должен получить долг.

1. Пределы. В `mw_domain::payment` добавить `pub fn money_in_range(m: Money) -> bool` (`0..=MAX_PAYMENT`). Использовать её:
   - в `resolve`: для `Amount` и для суммы, рассчитанной из процента (иначе `None`);
   - в `update.rs` в цикле по изменённым полям вместо `v < 0`, в `no_repair_patch` и проверке цены диагностики при выкупе;
   - в `create.rs` для `estimate_from`, `estimate_to`, `prepayment`.

   Код ошибки прежний — `out_of_range`. Если новая `final_price` вне пределов, `apply_price_rules` скидку и срочность не пересчитывает и возвращает `Ok`: ошибку цены вместе с остальными полями назовёт общий цикл. Иначе при скидке в процентах ошибка укажет на скидку. Скидка клиента получает предел через `resolve(None, …)`. В `update_client` вызывать его только для переданного `discount_rule`, иначе старая скидка выше предела не даст исправить даже имя клиента.
2. Запись. В конце `apply_price_rules`, если изменились `final_price`, `discount` или `discount_bps` и цена известна, проверить `m.discount > max(цена, 0)`. Вернуть `out_of_range` с сообщением «Скидка больше базовой цены. Уменьшите скидку или измените цену». Поле ошибки — `discount_rule` (`discount` для устаревшего поля), если правка меняет скидку, иначе `final_price`. Скидку молча не уменьшать: договорённость с клиентом потерялась бы. Пока цены нет, допустима любая скидка до `MAX_PAYMENT`, поэтому в `create_order` сравнения нет.
3. Чтение уже сохранённых заказов. В `settlement.rs` добавить `pub fn applied_discount(gross: Money, discount: Money) -> Money` — меньшее из скидки и `max(gross, 0)`, где `gross` — цена плюс срочность. `calculate_settlement` вычитает её. Так остаток, выдача, список, отчёты и акты считают одинаково. В строке отчёта (`crates/mw-core/src/reports/orders.rs`, отсутствующая цена = 0), в поле акта `order.discount` и в столбце скидки выгрузки заказов (в двух последних — если цена указана) показывать тоже применённую скидку, чтобы строка сходилась. `orderTotal` в интерфейсе ограничить так же в обеих ветках.
4. Заказ, где скидка уже больше цены, остаётся в базе без изменений. Его можно открыть, выдать и править в других полях. При следующей правке цены или скидки нужна допустимая пара.
5. В `AdjustmentInput` при `!urgency`, известной цене и `amount > price` показать ту же фразу как ошибку поля (новый текст `ru.order.discountAbovePrice`), если нет ошибки из `error`. `max` для суммы не задавать: иначе после повышения цены поле осталось бы ошибочным. Так сотрудник увидит и старые заказы с неверной парой.

**Решение владельца:** прежние отчёты, где скидка превышала цену вместе со срочностью, после обновления покажут выручку 0 ₽ вместо отрицательной, а оплата мастеру за эти заказы вырастет. По умолчанию: так и сделать, потому что меняется только расчёт, а не данные.

**Не менять:** проверку переполнения `final_price + urgency_fee` (она нужна для старых значений), `convertAdjustment`, формулу `balance`. Суммы выше предела, уже записанные прямым запросом, не исправлять: карточка открывается, и допустимое значение сохраняется. Общая арифметика `Money` — задача 12.1, дубль расчёта в интерфейсе — 12.8.

- [x] Тесты `mw-domain`: `money.rs` — `Amount(MAX_PAYMENT + 1)` и `PercentBps(i32::MAX)` от `MAX_PAYMENT` дают `None`, `Amount(500 ₽)` без цены — `Some`. `settlement.rs` — цена 300 ₽, скидка 500 ₽: выручка, остаток и `refund` равны 0; то же со срочностью 100 ₽; со срочностью 500 ₽ выручка прежняя, 300 ₽, и при оплате 300 ₽ `Settled` не требует сверки.
- [x] Тесты `crates/mw-core/tests/orders_update.rs`, `cores()`:
  - `discount_amount_cannot_exceed_price`: цена 3 000 ₽ и скидка 500 ₽, правка цены на 300 ₽ → ошибка `final_price`, версия прежняя; при цене 300 ₽ `Amount(301 ₽)` → ошибка `discount_rule`, `Amount(300 ₽)` сохраняется; заказ клиента со скидкой 500 ₽: цена 300 ₽ отклонена, 500 ₽ принята;
  - `update_rejects_money_above_limit`: `MAX_PAYMENT + 1` в `final_price`, `extra_costs`, `estimate_to`, `discount_rule`, `urgency_rule` → `out_of_range` у своего поля;
  - `saved_discount_above_price_counts_as_full_discount`: скидку больше цены записать в БД напрямую; остаток 0, правка `work_done` проходит, после выдачи выручка в отчёте 0.
- [x] Тест `crates/mw-core/tests/clients.rs`, `old_client_discount_above_limit_does_not_block_other_edits`, `cores()`: скидку `MAX_PAYMENT + 1` записать в БД напрямую; правка имени проходит, та же скидка в `discount_rule` → `out_of_range`.
- [x] Тесты интерфейса: `apps/ui/src/lib/orders/view.test.ts` — `remaining({ final_price: 300, discount: 500 }, 0)` равно 0. `apps/ui/src/lib/ui/AdjustmentInput.test.ts` (новый) — ошибка видна при цене 30000 и сумме 50000, исчезает при цене 50000, для срочности её нет.
- [x] Исправление сервера (пункты 1–4).
- [x] Исправление интерфейса (пункты 3 и 5) и уточнение формулы в `docs/superpowers/specs/2026-12-14-order-debts-design.md`, «Сценарии второго этапа».
- [x] Проверки: `cargo test -p mw-domain`, `cargo test -p mw-core --test orders_update --test orders_create --test clients --test reports --test exports --test order_settlements --test device_warranty --test documents`, `npx vitest run src/lib/orders src/lib/ui/AdjustmentInput.test.ts src/lib/format/money.test.ts`.
- [x] Коммит: `Ограничить скидку ценой заказа и задать пределы денежных полей`

**Готово, когда** ни правкой, ни чтением старого заказа нельзя получить отрицательную сумму за услуги, а сумма выше 999 999 999,99 ₽ отклоняется с указанием поля.

### 2.2. Скидка старых заказов при импорте MyWork 2

**Важность:** серьёзная · **Зависит от:** 2.1 · **Находки:** legacy-convert-b-01

**Где:**
- `crates/mw-legacy/src/convert/orders.rs:319-334, 376-379` (`build_order`), `crates/mw-legacy/src/report.rs:56-102` (`WarningCode`)
- `apps/ui/src/lib/i18n/ru.ts:148` (`importExplain`), `crates/mw-legacy/tests/real_db.rs:172-190, 385-431`
- Смысл старых сумм: `legacy/MyWork2/Graf.cs:55-59, 202-206`, `legacy/MyWork2/Printing_AKT_VIDACHI.cs:82`, `docs/legacy/mywork2-analysis.md` («Отчёты»)

**Что не так.** В MyWork 2 «Окончательная стоимость» — это сумма, которую платит клиент. Скидка в ней уже учтена: отчёт её намеренно не вычитает, акт считает «К оплате» как стоимость минус предоплату. MyWork 3 хранит цену до скидки и вычитает скидку сам, а импорт переносит обе суммы один к одному. Заказ на 4 500 ₽ со скидкой 500 ₽ после переноса даёт выручку 4 000 ₽, меньшую прибыль, оплату мастеру и «К оплате».

**Решение.** В `build_order` привести пару к смыслу MyWork 3:

| Исходные данные | `final_price` | `discount` | Отчёт импорта |
| --- | --- | --- | --- |
| Стоимость > 0, скидка > 0 | стоимость + скидка | скидка | `discount_added` |
| То же, но сумма больше `MAX_PAYMENT` (`money_in_range`) | стоимость | 0 | `discount_dropped` |
| Выдан, стоимость пустая, нулевая или не разобрана, скидка > 0 | как сейчас (0 ₽ или `None`) | 0 | `discount_dropped` |
| Не выдан, стоимость пустая, нулевая или не разобрана | `None` | скидка | — |

- Новые коды уровня `Info`: `DiscountAdded` — «Скидка прибавлена к итоговой цене», `DiscountDropped` — «Скидка не перенесена в расчёт». Ключ — номер заказа, поле — `Skidka`, значение — исходные стоимость и скидка. Число кодов в `codes_are_unique_and_levels_follow_the_table` (`report.rs`) вырастет на 2. Оба кода описать в `importExplain`: что было в MyWork 2, что сделал перенос, что сумма для клиента не изменилась.
- Складывать с проверкой переполнения. Исходная строка `Catalog` по-прежнему целиком лежит в `legacy_rows`.
- В `real_db.rs` ожидать Σ итогов = Σ (стоимость + скидка) по строкам с положительной стоимостью. Σ скидок сверять только по заказам с `final_price > 0`.

**Уже перенесённые базы.** Импорт их не исправит. Заказы со скидкой и без цены перестанут давать минус после 2.1, но у заказов с ценой выручка останется заниженной на скидку.

**Решение владельца:** исправлять ли итог в уже перенесённых базах? По умолчанию: сохранённые деньги не трогать, потому что правка изменит отчёты за закрытые периоды и оплату мастерам. Безопасная часть без ответа — запрос только на чтение. Он считает, сколько заказов затронуто и на какую сумму в рублях:

```sql
SELECT COUNT(*), SUM(o.discount) / 100
FROM orders o
JOIN legacy_rows l ON l.target_table = 'orders' AND l.target_id = o.id AND lower(l.source) = 'catalog'
WHERE o.discount > 0 AND o.discount_bps IS NULL AND o.final_price > 0
  AND l.raw LIKE '%"okonchatelnaya_stoimost_remonta":"' || (o.final_price / 100) || '"%';
```

Заказы нового импорта под него не попадают: у них цена уже отличается от исходной строки. Запрос видит только стоимость, записанную целыми рублями.

Если владелец согласится, это отдельная задача: действие администратора с предварительным просмотром по образцу `crates/mw-legacy/src/migrate_stock.rs` и `LegacyStockNotice`, запись через `Core::begin_write()`. Условия: цена и скидка совпадают с разобранной строкой `Catalog`, расчёт `historical` или `open`. Прежние значения сохраняются в журнале заказа, чтобы правку можно было вернуть. Автоматическую миграцию не делать.

- [x] Тесты `crates/mw-legacy/src/convert/mod.rs` через `conversion_with_sql(V32, …)`:
  - `legacy_discount_is_added_back_to_the_final_price`: заказ 1, стоимость `4500`, скидка `500` → 5 000 ₽ и 500 ₽, код `discount_added` с ключом `1`;
  - `legacy_discount_without_a_price`: выданный заказ 1 со стоимостью `0`, пустой и `abc` → скидка 0 и `discount_dropped`; невыданный заказ 2 без стоимости → `None` и 500 ₽.
- [x] Тест `crates/mw-legacy/tests/import.rs`, `imported_discount_keeps_the_mywork2_revenue`, `cores()`: те же суммы заказа 1 через `run_sql`, импорт, `order_report` за всё время → выручка 15 004 500 ₽ (сейчас 15 004 000 ₽).
- [x] Исправление конвертера, кодов и текстов, обновление контракта.
- [x] Документация: строка `Skidka` и таблица кодов в `docs/superpowers/plans/2026-11-12-03-legacy-import.md`, пункт о скидке в разделе 4 `docs/legacy/mywork2-analysis.md`, раздел с запросом и пояснением в `docs/development/legacy-import.md`.
- [x] Проверки: `cargo test -p mw-legacy`, `cargo test -p mw-api --test contract --test legacy_import`, `npm run check` из `apps/ui`.
- [x] Коммит: `Сохранять при импорте MyWork 2 сумму, которую заплатил клиент`

**Готово, когда** выручка и «К оплате» перенесённого заказа со скидкой совпадают с MyWork 2, а отчёт импорта называет каждый пересчитанный заказ.

### 2.3. Решение по гарантии не оставляет цену 0 ₽

**Важность:** средняя · **Зависит от:** — · **Находки:** core-orders-a-01

**Где:** `crates/mw-core/src/orders/devices/warranty.rs:350-427` (`Core::decide_warranty`); `crates/mw-core/src/orders/update.rs:1399` (`IssueRequirement::FinalPrice`) — только для понимания.

**Что не так.** Решение «Гарантия подтверждена» само ставит цену 0 ₽. Если мастер исправит его на «Негарантийный случай», ноль останется. Обязательная при выдаче цена считается указанной, и платный ремонт закрывается с суммой 0 ₽. В истории нет записи о том, что цену поставила программа.

**Решение.** При переходе из `Covered` в любое другое решение записать `final_price = NULL`, если цена равна 0. Ненулевой цены в этом состоянии быть не может: её не пропускают `free` и `guard_price`. Если решение меняет цену, добавить в `details` записи `order.warranty_decision` поле `"changes": {"final_price": [было, стало]}`, а в `summary` — «Базовая цена: 0 ₽» (сумма через `self.money_text`, валюта берётся из настроек) или «Базовая цена снята». Интерфейс показывает для этой записи только `summary`.

**Не менять:** уже сохранённые заказы с нулём — отличить его от введённого вручную нельзя.

- [ ] Тест `crates/mw-core/tests/device_warranty.rs`, `covered_then_rejected_clears_system_price`, `cores()`: обращение без цены → `Covered` (`Some(0)`) → `Rejected` (`None`); при `issue_required = [FinalPrice]` выдача отклоняется с полем `final_price`; `changes` двух записей — `[null, 0]` и `[0, null]`.
- [ ] Исправление.
- [ ] Проверки: `cargo test -p mw-core --test device_warranty --test documents`.
- [ ] Коммит: `Снимать нулевую цену при отмене решения о бесплатной гарантии`

**Готово, когда** после смены решения программа снова требует цену, а в истории видно, кто и когда её изменил.

### 2.4. Символ NUL отклоняется во всех текстах

**Важность:** средняя · **Зависит от:** — · **Находки:** core-orders-a-02, core-stock-a-01, x-db-schema-01, core-stock-a-02

**Где:**
- `crates/mw-api/src/extract.rs` (`Json`, `Query`)
- `crates/mw-core/src/stock/items.rs:397-416` (`search_stock`), `crates/mw-core/src/stock/racks.rs:356-366` (`list_stock_racks`), `crates/mw-core/src/stock/compatibility.rs:20-40` (`stock_device_values`), `crates/mw-core/src/stock/catalog/mod.rs:57-77` (`validate_text`)
- `crates/mw-db/src/transfer.rs:232-272` (`Table::copy`)
- `crates/mw-legacy/src/text.rs:13` (`decode_text`)

**Что не так.** PostgreSQL не хранит символ U+0000, SQLite хранит. Проверка есть в кассе, чек-листах и части складских команд, но не в заказах, клиентах, комментариях и правке позиции склада. На PostgreSQL сохранение падает внутренней ошибкой без имени поля. На SQLite текст сохраняется, а позже обрывает перенос мастерской на сервер. Поиск склада, кроме того, не ограничивает длину запроса: вставленный прайс превращается в тысячи условий `LIKE`.

**Решение.**
1. Проверять на границе API, в общих извлекателях, а не в каждом поле. Все маршруты принимают JSON через `Json<T>` и параметры через `Query<T>`, поэтому новые поля тоже будут защищены. Фото, файлы, логотип и прайс приходят байтами, а их имена — через `Query<T>`. Прайс с NUL уже отклоняет разбор CSV и XLSX, WebSocket в API нет.
   - `Json<T>`: прочитать тело. Если в нём есть последовательность `\u0000`, разобрать его в `serde_json::Value` и найти строку или ключ с настоящим NUL. Текст из обратной черты и `u0000` допустим. Затем передать то же тело в `axum::Json`, чтобы прежние ошибки типа, размера и `Content-Type` не изменились.
   - `Query<T>`: искать `%00` в строке запроса.
   - Ответ — `CoreError::Validation`, код `invalid`, сообщение «Удалите нулевой символ из текста». Поле — имя ближайшего ключа объекта или параметра.
2. `validate_text` перенести в `crates/mw-core/src/stock/mod.rs` (`pub(super)`). Вызвать до запроса к БД для `query`, `place`, `brand`, `model` в `search_stock` и `list_stock_racks`, для `query` и `brand` в `stock_device_values`. Предел прежний — `MAX_TEXT_CHARS`.
3. В `Table::copy` при переносе в PostgreSQL удалять NUL из текстовых значений пачки до вставки и сверять приёмник с очищенными строками. Импорт MyWork 2 поступает так же. Иначе владелец не смог бы перенести базу, где символ остался, например, в журнале. Миграция данных не нужна.
4. Импорт MyWork 2 идёт мимо извлекателей. Значения старой базы уже очищает `crates/mw-legacy/src/source.rs`, а списки и `Config.ini` — нет. Удалять NUL из результата `decode_text`.

**Не менять:** действующие проверки кассы, чек-листов, категорий, каталога и `check_item_text` — у них свои пределы и тесты. Параметры пути не трогать.

- [ ] Тест `crates/mw-api/tests/errors.rs`, `nul_is_rejected_in_any_text`, `apis()`: приём заказа с NUL в `malfunction`, правка `full_name` клиента, комментарий, правка `note` и `compatibility` позиции, `GET /stock?query=a%00` → 422 и имя поля. Заметка с обычным текстом `\u0000` (обратная черта и буквы) сохраняется.
- [ ] Тест `crates/mw-core/tests/stock.rs`, `stock_search_limits_text`: запрос из `MAX_TEXT_CHARS + 1` знаков → `query`/`too_long` в `search_stock` и `list_stock_racks`; NUL в `brand` для `stock_device_values` → `invalid`.
- [ ] Тест `crates/mw-core/tests/transfer.rs`, `transfer_to_postgres_drops_nul`: в SQLite напрямую записать `full_name` с `char(0)`; перенос в PostgreSQL проходит, имя читается без символа.
- [ ] Тест `crates/mw-legacy/src/text.rs`, `decode_text_drops_nul`: `A\0B` читается как `AB` в UTF-8 и Windows-1251.
- [ ] Исправление: извлекатели; поиск склада; перенос; `decode_text`.
- [ ] Проверки: `cargo test -p mw-api`, `cargo test -p mw-core --test stock --test stock_places --test transfer`, `cargo test -p mw-legacy`.
- [ ] Коммит: `Отклонять нулевой символ во всех запросах и не терять из-за него перенос`

**Готово, когда** любой запрос с NUL получает ответ 422 с именем поля на обеих СУБД, а старая база SQLite с таким символом переносится в PostgreSQL.

### 2.5. Раскладка по ячейкам не применяется дважды

**Важность:** средняя · **Зависит от:** — · **Находки:** x-data-integrity-01, f-stock-lifecycle-01, ui-stock-a-03, ui-stock-a-06

**Где:**
- `crates/mw-core/src/stock/mod.rs:167-200` (`StockPut`, `StockMove`), `crates/mw-core/src/stock/places.rs:296-392` (`put_stock`, `move_stock`), `crates/mw-core/src/stock/balances.rs:352` (`check_version`)
- `apps/ui/src/lib/stock/PlaceDialog.svelte:37-47, 123-149, 164-213`, `apps/ui/src/lib/stock/StockPlaces.svelte:347-378`, `apps/ui/src/lib/stock/map/CellPanel.svelte:101-105`, `apps/ui/src/lib/scan/ScanDialog.svelte:205-207`

**Что не так.**
- Команды передают приращение, но не версию позиции. Сотрудник кладёт 2 штуки в ячейку, ответ теряется, он нажимает ещё раз — в ячейке 4. Между шкафами разных точек так же искажается остаток точек.
- Если коллега списал часть остатка при открытом окне, кнопка «Положить» молча ничего не делает.
- Ошибка поиска позиции остаётся на экране после удачного поиска.

**Решение.**
1. Сервер: обязательное поле `version: i64` в `StockPut` и `StockMove`, как в `StockTransfer`. Вызвать `balances::check_version` сразу после `live_item`, до остальных проверок. Ключ повтора не нужен: версия закрывает и повтор, и параллельную правку. `unplace_stock` безопасен и остаётся прежним.
2. `PlaceDialog`: `onsubmit` получает позицию вместо номера — `(item: StockItem, ref, quantity, source?)`. Версия берётся из той позиции, чьи остатки видны в окне.
   - `StockPlaces`: перед открытием окна дождаться `ready()`, как для других складских окон. Отправлять через `editor.run(…, { expectedVersion: item.version })`. Без `expectedVersion` редактор сам повторит команду с новой версией, и защита не сработает.
   - `CellPanel` передаёт `item.version`, `ScanDialog` — `previous.version`.
3. Конфликт или неясный итог (`uncertainWrite` из `#lib/orders/write-context.js`): перечитать позицию через `reload`, в режиме `here` обновить `chosen`, ограничить количество доступным и оставить окно открытым без автоматического повтора. Тексты — `balanceText.changed` и `ru.scan.unknownResult`. Если перечитать не удалось, показать `t.failed`: повтор со старой версией безопасен.
4. В режиме `move` доступное количество брать из текущей позиции по `sameCell(p, from)`, а не из снимка `from`.
5. В `submit` при `quantity > available > 0` показать `exceedText`, привести количество к доступному и выйти. Запись — только по новому нажатию.
6. Ошибку поиска хранить отдельно (`searchProblem`). Очищать при успешном ответе и открытии окна, не стирая ошибку записи.

Рабочее место и сервер разных версий не смогут раскладывать детали, пока их не обновят. Такой случай уже описан в `docs/superpowers/specs/2026-12-15-version-warning-design.md`, предупреждение о версиях есть.

**Не менять:** поведение `QuantityInput` без `strict` (4.16), прочие операции карточки склада (9.8).

- [ ] Тест `crates/mw-core/tests/stock_places.rs`, `put_and_move_reject_a_stale_version`, `cores()`: 5 штук без ячейки, `put_stock` 2 штук дважды с одной версией → второй раз `Conflict`, в ячейке 2, `unplaced` 3, одна запись `stock.placed`. Для `move_stock` 2 из 4 — в ячейках 2 и 2, одна запись `stock.moved`.
- [ ] Тесты интерфейса:
  - `apps/ui/src/lib/stock/PlaceDialog.test.ts`: сетевая ошибка → один вызов `onsubmit`, позиция перечитана, виден текст о неподтверждённом перемещении; ошибка поиска исчезает после удачного;
  - `apps/ui/src/lib/stock/StockPlaces.test.ts`: ответ 409 → один вызов `putStock`; остаток уменьшился с 5 до 3 при открытом окне → «Столько нет — не разложено 3 шт.», `putStock` не вызван.
- [ ] Исправление сервера, обновление контракта и вызовов в тестах `stock_places.rs`, `stock_racks.rs`, `stock_operations.rs`, `stock_balances.rs`, `order_parts.rs` и `crates/mw-api/tests/stock_map.rs`. В `parallel_puts_never_place_more_than_the_quantity` второй параллельный запрос теперь получает `Conflict`.
- [ ] Исправление интерфейса.
- [ ] Проверки: `cargo test -p mw-core --test stock_places --test stock_racks --test stock_operations --test stock_balances --test order_parts --test api_types`, `cargo test -p mw-api --test stock_map --test contract`, `npx vitest run src/lib/stock src/lib/scan`, `npm run check`.
- [ ] Коммит: `Проверять версию позиции при раскладке по ячейкам`

**Готово, когда** повторное нажатие после потерянного ответа не меняет раскладку, а окно показывает текущий остаток и причину отказа.

### 2.6. Приём с предоплатой требует ключ запроса

**Важность:** мелкая · **Зависит от:** — · **Находки:** x-data-integrity-03

**Где:** `crates/mw-core/src/orders/create.rs:69-104` (`Core::create_order_marked`), `crates/mw-core/src/orders/types.rs:272-275` (`NewOrder::request_key`).

**Что не так.** Отдельный платёж без ключа запроса не принимается, а приём заказа с предоплатой — принимается. Внешний клиент API, повторивший запрос после обрыва, создаст второй заказ и вторую предоплату в кассе. Интерфейс MyWork ключ передаёт всегда.

**Решение.** После проверки права `Cash` при `prepayment > 0` и `request_key = None` вернуть `FieldError::required("request_key")`, как для гарантийного приёма. Приём без предоплаты ключа не требует. Тип поля не меняется, в описание поля добавить новое условие.

- [ ] Тест `crates/mw-core/tests/orders_create.rs`, `prepaid_intake_requires_request_key`, `cores()`: предоплата 100 ₽ без ключа → ошибка `request_key`/`required`, заказов и строк кассы нет; с ключом повтор возвращает тот же заказ и одну предоплату.
- [ ] Исправление и контракт. Помощники `create_order_with` (`crates/mw-core/tests/common/mod.rs`) и `createOrder` (`apps/ui/e2e/support/api.ts`) сами ставят уникальный ключ, если есть предоплата и ключ не задан. Остальным тестам с предоплатой задать разные ключи явно.
- [ ] Проверки: `cargo test -p mw-core`, `cargo test -p mw-api`.
- [ ] Коммит: `Требовать ключ запроса при приёме с предоплатой`

**Готово, когда** заказ с предоплатой нельзя создать запросом, который небезопасно повторить.

### 2.7. Удалённый заказ доступен только для чтения

**Важность:** средняя · **Зависит от:** — · **Находки:** core-attachments-02, ui-orders-b-01

**Где:**
- `crates/mw-core/src/orders/update.rs:49-65` (`deleted_error`, `load`), `crates/mw-core/src/attachments/mod.rs:278-349, 491-545`, `crates/mw-core/src/attachments/folders.rs:365-372, 489-500`
- `apps/ui/src/lib/orders/actions.svelte.ts:154-156` (`canEdit`), `apps/ui/src/lib/orders/OrderPanel.svelte`, `apps/ui/src/routes/(app)/orders/[id]/+page.svelte`, `apps/ui/src/lib/orders/FolderDialog.svelte:51`

**Что не так.** Сервер отклоняет правки, платежи и комментарии удалённого заказа, но позволяет добавлять и безвозвратно удалять его фото, менять подписи и файлы рабочей папки. В карточке остаются активными поля, выбор статуса, «Выдать», фото и файлы, а пометки об удалении нет. Мастер, у которого карточка открыта, узнаёт об удалении только из ошибки сохранения.

**Решение.**
1. Сервер: `pub(crate) async fn live_order(conn: &impl ConnectionTrait, id: i64) -> Result<order::Model, CoreError>` в `update.rs` — `load` и `deleted_error`, повторный экспорт из `crates/mw-core/src/orders/mod.rs`. Закрытые функции с тем же именем в `orders/payments.rs` и `stock/parts.rs` пока остаются, их уберёт 12.6. Вызвать:
   - в `add_order_attachment` до записи файла и в `insert_order_attachment` внутри транзакции;
   - в `update_attachment_caption` и `delete_attachment` после `require_edit`, если у вложения есть `order_id`;
   - в `order_folder` и `delete_order_file`. `order_folder` покрывает загрузку, создание папки и открытие в файловом менеджере: последнее даёт право записи, поэтому для удалённого заказа тоже запрещено.

   Списки, чтение и скачивание файлов остаются доступны.
2. Интерфейс: `OrderActions.canEdit` дополнительно требует `!this.editor?.order.deleted_at`. Лишние проверки `deleted_at` рядом с `canEdit` в `OrderPanel.svelte`, `+page.svelte` и `actions.svelte.ts` убрать. В `OrderParts.svelte`, `OrderPayments.svelte` и `OrderFields.svelte` оставить: там право считается отдельно. В `FolderDialog` `editable` ложно, если открыта папка самого удалённого заказа.
3. В начале панели и карточки удалённого заказа показать `Callout` «Заказ удалён. Изменить его нельзя.» (новый текст в `ru.order`).

**Не менять:** `MobileTarget::check` — он намеренно отвечает «не найден», чтобы телефон получил 401. Порядок записи файла и журнала — задача 11.7, копии проверки в других командах заказа и склада — 12.6.

- [ ] Тесты сервера, `cores()`: `crates/mw-core/tests/attachments.rs`, `deleted_order_attachments_are_read_only` — добавление, удаление и подпись → `id`/`deleted`, строка и файл на месте, `list_order_attachments` работает. `crates/mw-core/tests/order_folders.rs`, `deleted_order_folder_is_read_only` — `start_order_file`, `create_order_directory`, `delete_order_file`, `order_folder` → `id`/`deleted`, `order_files` и `read_order_file` работают.
- [ ] Тесты `apps/ui/src/lib/orders/OrderPanel.delete.test.ts`: «удалённый заказ открывается только для чтения» — «Неисправность», статус и «Выдать» недоступны, кнопок фото нет, пометка видна; «закрывает правку, когда заказ удалил коллега» — то же после `emitOrderChanged` с `deleted_at` и новой версией.
- [ ] Исправление сервера.
- [ ] Исправление интерфейса.
- [ ] Проверки: `cargo test -p mw-core --test attachments --test attachments_upload --test order_folders --test mobile`, `cargo test -p mw-api --test attachments --test mobile`, `npx vitest run src/lib/orders`, `npm run check`.
- [ ] Коммит: `Закрыть правку и вложения удалённого заказа`

**Готово, когда** удалённый заказ можно прочитать и увидеть, что он удалён, но нельзя изменить ни в карточке, ни прямым запросом.

### 2.8. Смена статуса не снимает выдачу коллеги

**Важность:** средняя · **Зависит от:** — · **Находки:** ui-orders-c-01

**Где:** `apps/ui/src/lib/orders/actions.svelte.ts:270-291` (`pickStatus`), `apps/ui/src/lib/orders/bulk.ts:250-294` (`performBulk`, функция `apply`); `apps/ui/src/lib/app/entity-editor.svelte.ts:315-342` (`run`) — для понимания.

**Что не так.** На компьютере А открыт заказ «Готов», на компьютере Б его выдают. На А выбирают «Диагностика»: первый запрос получает 409, редактор загружает новую версию и молча повторяет команду. Выдача снята без предупреждения, «Отменить» её не вернёт. Массовая смена статуса тоже берёт свежую версию и не замечает чужой выдачи.

**Решение.**
- `pickStatus`: до `run` запомнить `shown = ed.order.status_id`. Внутри действия перед каждым `changeStatus` сверить текущий `ed.order.status_id`: допустимы `shown`, `previous` и `id`. Иначе бросить `ApiError(422, 'validation', ru.order.statusMoved, null)` — «Статус уже изменили на другом компьютере. Проверьте заказ». Код 422, а не 409: иначе `run` ещё раз загрузит заказ и повторит действие. `previous` нужен для двух быстрых выборов подряд.
- `performBulk`: для смены статуса без `requests` отклонить заказ с тем же текстом, если он сейчас выдан (`ctx.isIssued`), а в выбранной строке списка был не выдан. Остальные заказы группы обрабатываются.

Повтор после чужой правки других полей сохраняется.

**Не менять:** общий `run`, действия «Вернуть в работу» и «Отменить».

- [ ] Тесты `apps/ui/src/lib/orders/actions.test.ts`:
  - «смена статуса не снимает выдачу, оформленную коллегой»: первый `changeStatus` → 409, `getOrder` возвращает выданный заказ; один вызов `changeStatus`, красный тост «Статус не изменён: …», «Отменить» нет;
  - чужая правка модели при прежнем статусе: второй вызов идёт с новой версией, «Отменить» есть;
  - два выбора подряд, первый отклонён с 422: второй отправлен.
- [ ] Тест `apps/ui/src/lib/orders/bulk.test.ts`: из двух заказов один выдан после загрузки списка → для него `changeStatus` не вызван, второй изменён.
- [ ] Исправление.
- [ ] Проверки: `npx vitest run src/lib/orders/actions.test.ts src/lib/orders/bulk.test.ts`.
- [ ] Коммит: `Не снимать чужую выдачу при выборе статуса в устаревшей карточке`

**Готово, когда** выбор статуса в устаревшей карточке или списке сообщает о чужой выдаче и оставляет её в силе.

### 2.9. Версии устройств и заказов растут при отмене выкупа и объединении клиентов

**Важность:** мелкая · **Зависит от:** — · **Находки:** core-orders-b-04, f-order-lifecycle-01, core-clients-04

**Где:** `crates/mw-core/src/orders/settlement.rs:285-355` (`cancel_buyout`), `crates/mw-core/src/orders/update.rs:1489-1492`, `crates/mw-core/src/orders/devices/change.rs:39-76` (`touch`, `touch_where`), `crates/mw-core/src/clients_merge.rs:229-234`.

**Что не так.**
- Отмена выкупа возвращает заказ в работу, но не повышает версию устройства, в отличие от других переходов через границу выдачи. Приёмщик с открытой историей устройства не узнает о новом открытом заказе.
- Объединение клиентов меняет владельца заказов, не повышая версии заказов и устройств. Открытая карточка вместо конфликта получает «клиент не найден».

**Решение.**
- `cancel_buyout`: перед `restage_payments` вызвать `super::devices::touch(tx, m.id)`.
- `merge_clients`: рядом с `touch_status` добавить `pub(crate) async fn touch_clients(tx, client_ids: &[i64])` на основе `touch_where` с подзапросом по `order.client_id` и открыть его для крейта через `orders/devices.rs` и `orders/mod.rs` (сейчас `touch` виден только внутри `orders`). Вызвать до переноса: после него заказы уже не найти по прежнему клиенту. В `update_many` заказов добавить `version + 1` и `updated_at = now`.

**Не менять:** удалённые заказы источников переносятся по-прежнему. Отдельные записи в историю каждого заказа не нужны.

- [ ] Тест `crates/mw-core/tests/order_settlements.rs`, `cancel_buyout_bumps_device_version`, `cores()`: после `CancelBuyout` `device_version` заказа выросла на 1.
- [ ] Тест `crates/mw-core/tests/clients_merge.rs`, `merge_bumps_moved_order_and_device_versions`, `cores()`: после объединения версии перенесённого заказа и его устройства выросли, правка `work_done` со старой версией → `Conflict`, заказ клиента-цели сохранил версию.
- [ ] Исправление.
- [ ] Проверки: `cargo test -p mw-core --test order_settlements --test clients_merge --test devices`.
- [ ] Коммит: `Повышать версии устройств и заказов при отмене выкупа и объединении клиентов`

**Готово, когда** устаревшая карточка заказа или устройства получает конфликт версии после обоих действий.

### 2.10. Отмена и массовая выдача честно сообщают результат

**Важность:** средняя · **Зависит от:** 2.8 (тот же `performBulk`) · **Находки:** x-error-handling-03, ui-orders-c-06

**Где:** `apps/ui/src/lib/orders/actions.svelte.ts:489-512` (`#undoIssue`), `apps/ui/src/lib/orders/editor.svelte.ts:154-168` (`revertIssue`), `apps/ui/src/lib/orders/bulk.ts:28-73, 277-326`. Образцы: `putBack` в `bulk.ts` и обработка обрыва в `OrderActions.issue` (`actions.svelte.ts:423-439`).

**Что не так.**
- Отмена выдачи — два запроса: статус и дата. Если второй не прошёл, программа пишет «Не удалось отменить», хотя заказ уже в работе, и молчит об оставшемся платеже 3 000 ₽.
- При обрыве связи массовая выдача сообщает «Ничего не изменено», хотя сервер мог выдать заказ и принять оплату.

**Решение.**
1. `revertIssue` возвращает `{ order: Order; dateError: unknown }` (`null` без ошибки): ошибка очистки даты не выбрасывается, ошибка смены статуса — выбрасывается. В `#undoIssue` так же перехватить только очистку даты открытого заказа. Затем в обоих случаях перечитать платежи, показать `t.payments.stayed`, а при ошибке даты — красный тост `ru.bulk.dateFailed('№ ' + id, errorReason(e))`. Очистку на новой версии не повторять.
2. `performBulk`: при `uncertainWrite(e)` после отправки `issueOrder` перечитать заказ через `api.getOrder`.
   - Выдан: вызвать `emit`, добавить заказ в новый список `BulkResult.confirmed` и показать тост `Выдача подтверждена после обрыва связи: № 7, № 9. Проверьте раздел «Деньги» в заказах.` В `done` не включать: свою выдачу от чужой отличить нельзя, поэтому «Отменить» для неё не предлагать.
   - Не выдан: оставить обычную ошибку.
   - Перечитать не удалось: оставить в `failed` с текстом «Итог неизвестен, проверьте заказ».
   - «Ничего не изменено» писать, только если нет ни `done`, ни `confirmed`, ни неизвестных итогов.

   Для этого `apply` в `runBulk` может вернуть `null` — «не считать ни успехом, ни отказом».

**Не менять:** выделение после частичной неудачи (9.5).

- [ ] Тест `apps/ui/src/lib/orders/actions.test.ts`, `it.each([false, true])` «отмена выдачи сообщает о платеже, если дату убрать не удалось, карточка закрыта %s»: право `order_dates_edit` есть, `updateOrder` отклонён сетью → тосты о платеже и о дате, нет «Не удалось отменить:».
- [ ] Тест `apps/ui/src/lib/orders/bulk.test.ts`: `issue` меняет заказ в `fakeServer` и бросает `ApiError(0, 'network')` → заказ в `confirmed`, «Ничего не изменено» нет, отмена не предложена; `getOrder` тоже недоступен → «Итог неизвестен».
- [ ] Исправление, в том числе ожидания `revertIssue` в `apps/ui/src/lib/orders/editor.test.ts`.
- [ ] Проверки: `npx vitest run src/lib/orders`, `npm run check`.
- [ ] Коммит: `Сообщать точный итог отмены и массовой выдачи при сбое связи`

**Готово, когда** после сбоя сообщение совпадает с состоянием заказа на сервере и упоминает оставшийся или принятый платёж.

## Завершение этапа

- [ ] Проверки этапа целиком, с `MW_TEST_PG_URL`: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo check --workspace && cargo test --workspace`.
- [ ] Из `apps/ui`: `npm run verify && npm run test:e2e` (Chromium и WebKit, актуальные сборки сервера и интерфейса).
- [ ] Из `apps/desktop/src-tauri`: `cargo check` — настольная программа использует изменённые крейты.
- [ ] Для заметок следующего выпуска в журнал записано: новый расчёт скидки больше цены, исправленный перенос скидок MyWork 2 и совет проверить ранее перенесённые базы.
- [ ] Итог этапа записан в журнал: что проверено, что осталось непроверенным, какие варианты по умолчанию приняты в 2.1 и 2.2.
