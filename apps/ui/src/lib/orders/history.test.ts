// @vitest-environment node
import Banknote from '@lucide/svelte/icons/banknote';
import type { AuditEntry } from '$api/AuditEntry';
import MapPin from '@lucide/svelte/icons/map-pin';
import Warehouse from '@lucide/svelte/icons/warehouse';
import { describe, expect, it } from 'vitest';
import { order, STATUSES } from '#lib/app/fixtures.test-helper.js';
import {
	historyCursor,
	historyItems,
	mergeHistory,
	statusBeforeIssue,
	statusTimeline
} from './history.js';

function entry(id: number, action: string, details: AuditEntry['details'] = null): AuditEntry {
	return {
		id,
		at: `2026-11-1${id % 10}T10:00:00`,
		user_id: 1,
		user_name: 'Администратор',
		action,
		order_id: 7,
		client_id: 3,
		stock_item_id: null,
		summary: `Запись ${id}`,
		details
	};
}

describe('statusBeforeIssue', () => {
	// Newest first, as the server gives them.
	const entries = [
		entry(5, 'order.updated'),
		entry(4, 'order.status_changed', { from: 6, to: 8 }),
		entry(3, 'order.status_changed', { from: 2, to: 6 }),
		entry(2, 'order.status_changed', { from: 1, to: 8 }),
		entry(1, 'order.created')
	];

	it('is the status the newest change to the current one came from', () => {
		expect(statusBeforeIssue(entries, 8, [1, 2, 6])).toBe(6);
	});

	it('skips a status that cannot be chosen now', () => {
		expect(statusBeforeIssue(entries, 8, [1, 2])).toBeNull();
	});

	it('without such a change there is none', () => {
		expect(statusBeforeIssue([entry(1, 'order.created')], 8, [1])).toBeNull();
		expect(statusBeforeIssue([entry(2, 'order.status_changed', 'broken')], 8, [1])).toBeNull();
	});
});

describe('historyItems', () => {
	it('показывает заданный при приёме момент и разницу при правке, оставляет автора и время записи', () => {
		const before = '2026-11-09T14:37:05';
		const after = '2026-11-08T19:00:00';
		const created = entry(1, 'order.created', { received_at: before });
		const changed = entry(2, 'order.updated', { changes: { received_at: [before, after] } });
		const [edit, intake] = historyItems([changed, created]);
		expect(intake).toMatchObject({ at: created.at, who: 'Администратор' });
		expect(intake?.text).toContain('09.11.2026 14:37');
		expect(edit).toMatchObject({ at: changed.at, who: 'Администратор' });
		expect(edit?.text).toContain('09.11.2026 14:37 → 08.11.2026 19:00');
	});

	it('не дублирует разницу для связанной выдачи и не прячет очистку даты', () => {
		const pair = ['2026-11-10T12:15:05', '2026-11-10T12:30:00'];
		const changed = entry(4, 'order.updated', {
			changes: { issued_at: pair, status_date: pair },
			status_audit_id: 3
		});
		const cleared = entry(5, 'order.updated', { changes: { issued_at: [pair[1]!, null] } });
		const [edit, clear] = historyItems([changed, cleared]);
		expect(edit?.text).toContain('10.11.2026 12:15 → 10.11.2026 12:30');
		expect(edit?.text.match(/12:30/g)).toHaveLength(1);
		expect(clear?.text).toContain('10.11.2026 12:30 → —');
	});

	it('показывает отмену выдачи одной строкой смены статуса', () => {
		const cancellation = {
			...entry(4, 'order.status_changed', {
				from: 8,
				to: 6,
				intent: 'undo_issue',
				undo_issue_audit_id: 3
			}),
			summary: 'Выдача отменена: «Выдан» → «Готов»'
		};
		expect(historyItems([cancellation]).map((line) => line.text)).toEqual([cancellation.summary]);
	});

	it('turns entries into timeline lines with who did it', () => {
		expect(historyItems([entry(3, 'order.status_changed')])).toEqual([
			{ id: 3, at: '2026-11-13T10:00:00', who: 'Администратор', text: 'Запись 3' }
		]);
	});
});

describe('stock actions', () => {
	it.each(['order.part_added', 'order.part_returned', 'order.costs_split'])(
		'%s shows the text of the entry with the warehouse icon',
		(action) => {
			const [line] = historyItems([entry(3, action)]);
			expect(line?.text).toBe('Запись 3');
			expect(line?.icon).toBe(Warehouse);
		}
	);

	it('other actions have no icon', () => {
		expect(historyItems([entry(3, 'order.updated')])[0]?.icon).toBeUndefined();
	});
});

describe('moves between points', () => {
	it('show the text of the entry as is with the map pin', () => {
		const moved = {
			...entry(3, 'order.moved', { from: 1, to: 2 }),
			summary: 'Перемещён: «Центр» → «Север»'
		};
		const [line] = historyItems([moved]);
		expect(line?.text).toBe('Перемещён: «Центр» → «Север»');
		expect(line?.icon).toBe(MapPin);
	});
});

describe('statusTimeline', () => {
	const edit = {
		from: 1,
		to: 2,
		from_kind: 'open',
		to_kind: 'diagnostics',
		from_issued: false,
		to_issued: false,
		intent: 'edit'
	};
	const previous = {
		...entry(2, 'order.status_changed', edit),
		summary: 'Статус: «Принят» → «Диагностика»'
	};
	const current = {
		...entry(7, 'order.status_changed', {
			...edit,
			from: 2,
			to: 3,
			from_kind: 'diagnostics',
			to_kind: 'ready'
		}),
		summary: 'Статус: «Диагностика» → «Готов»'
	};

	it('не раскрывает скрытый статус в следующей подписи, сохраняет исправление и исходный журнал', () => {
		const changed = entry(9, 'order.status_visibility', {
			audit_id: 2,
			hidden: true,
			from: 1,
			to: 2
		});
		const entries = [changed, current, entry(6, 'order.warranty_case'), previous];
		const before = historyItems(entries);
		expect(before[0]?.text).toContain(previous.summary);
		const o = order(7, {
			hidden_status_ids: [2],
			status_dates: [{ audit_id: 2, at: '2026-11-12T08:30:00' }]
		});
		const items = statusTimeline(entries, o, STATUSES);
		expect(items[0]?.text).toContain('Готов');
		expect(items[0]?.text).not.toContain('Диагностика');
		expect(items[0]?.fullText).toBe(current.summary);
		expect(items[2]).toMatchObject({ hidden: true, canToggle: true, at: '2026-11-12T08:30:00' });
		expect(historyItems(entries)).toEqual(before);
		expect(historyItems(entries)[1]?.text).toBe(current.summary);
		expect(statusTimeline([current], o, STATUSES)[0]?.text).not.toContain('Диагностика');
	});

	it('последнюю смену определяет по номеру, игнорируя прочие события и время', () => {
		const entries = [entry(9, 'legacy.status'), { ...current, at: previous.at }, previous];
		const o = order(7);
		const toggles = () => statusTimeline(entries, o, STATUSES).filter((row) => row.canToggle);
		expect(toggles().map((row) => row.id)).toEqual([2]);
		Reflect.deleteProperty(o, 'hidden_status_ids');
		expect(toggles()).toHaveLength(0);
	});

	it.each([
		{ from: 1, to: 2 },
		{ ...edit, intent: 'issue' },
		{ ...edit, intent: 'undo_issue' },
		{ ...edit, from_issued: true },
		{ ...edit, to_issued: true },
		{ ...edit, from_kind: 'issued' },
		{ ...edit, to_kind: 'issued' },
		{ ...edit, from_kind: null },
		{ ...edit, to_kind: 'other' },
		{ ...edit, from: 2 },
		{ ...edit, to: 0 },
		{ ...edit, from: 1.5 },
		{ ...edit, amount: 123 },
		{ ...edit, settlement: null }
	])('не предлагает скрывать неоднозначный переход %j', (details) => {
		const items = statusTimeline([current, { ...previous, details }], order(7), STATUSES);
		expect(items.filter((row) => row.canToggle)).toHaveLength(0);
	});

	it.each([1, 2])(
		'гарантийное назначение статуса %i запрещает скрытие, но не восстановление',
		(id) => {
			const statuses = STATUSES.map((s) => ({ ...s, warranty_intake: s.id === id }));
			const entries = [current, previous];
			expect(statusTimeline(entries, order(7), statuses)[1]?.canToggle).toBeFalsy();
			const o = order(7, { hidden_status_ids: [2] });
			expect(statusTimeline(entries, o, statuses)[1]?.canToggle).toBe(true);
		}
	);

	it('показывает фактический приём и выбранный из одинаковых переходов без правки журнала', () => {
		const entries = [
			entry(6, 'order.warranty_case'),
			entry(5, 'order.status_changed', { from: 6, to: 8 }),
			entry(4, 'order.status_changed', { from: 8, to: 6 }),
			entry(3, 'order.status_changed', { from: 6, to: 8 }),
			entry(2, 'legacy.status'),
			entry(1, 'order.created')
		];
		const before = historyItems(entries);
		const o = order(7, {
			received_at: '2026-11-09T19:34:11',
			status_dates: [
				{ audit_id: 2, at: '2026-11-11T08:12:34' },
				{ audit_id: 3, at: '2026-11-12T10:56:00' }
			]
		});
		expect(statusTimeline(entries, o).map((row) => [row.id, row.at, row.kind])).toEqual([
			[6, '2026-11-16T10:00:00', 'warranty'],
			[5, '2026-11-15T10:00:00', 'status'],
			[4, '2026-11-14T10:00:00', 'status'],
			[3, '2026-11-12T10:56:00', 'status'],
			[2, '2026-11-11T08:12:34', 'status'],
			[1, '2026-11-09T19:34:11', 'receipt']
		]);
		expect(historyItems(entries)).toEqual(before);
	});

	it('приём известен и без записи создания, после подгрузки он не дублируется', () => {
		const imported = [entry(3, 'legacy.status')];
		const o = order(7, { received_at: '2026-11-09T19:34:11' });
		expect(statusTimeline(imported, o)).toMatchObject([
			{ kind: 'status', id: 3 },
			{ kind: 'receipt', at: o.received_at }
		]);
		expect(historyItems(imported)).toHaveLength(1);
		expect(statusTimeline([...imported, entry(1, 'order.created')], o)).toHaveLength(2);
	});

	it('keeps the creation, status changes, imported statuses and warranty cases', () => {
		const entries = [
			entry(6, 'order.warranty_case', {
				complaint: 'Снова не включается',
				at: '2026-11-16T09:00:00'
			}),
			entry(5, 'order.updated'),
			entry(4, 'order.status_changed', { from: 6, to: 8 }),
			entry(3, 'legacy.status'),
			entry(2, 'legacy.history'),
			entry(1, 'order.created')
		];
		expect(statusTimeline(entries, order(7)).map((i) => i.id)).toEqual([6, 4, 3, 1]);
	});
});

describe('mergeHistory', () => {
	it('puts new entries on top of those shown, each once, newest first', () => {
		const shown = [entry(3, 'a'), entry(2, 'a'), entry(1, 'a')];
		const fresh = [entry(5, 'a'), entry(4, 'a'), entry(3, 'a')];
		expect(mergeHistory(shown, fresh).map((e) => e.id)).toEqual([5, 4, 3, 2, 1]);
		expect(mergeHistory(shown, [entry(1, 'b')]).find((e) => e.id === 1)?.action).toBe('b');
	});
});

describe('historyCursor', () => {
	it('goes on after the last entry of the page as the server gave it, whatever its time', () => {
		// 9 is at «2026-11-19», later than 8 («…18»), yet the last of the page: the cursor is after it.
		const page = [entry(8, 'a'), entry(9, 'a')];
		expect(historyCursor(page)).toEqual({ before_at: '2026-11-19T10:00:00', before_id: 9 });
		expect(historyCursor([])).toBeUndefined();
	});
});

it.each(['order.payment_added', 'order.payment_removed', 'order.settlement_changed'])(
	'%s has the banknote icon',
	(action) => {
		expect(historyItems([entry(3, action)])[0]?.icon).toBe(Banknote);
	}
);

describe('Изменения чек-листа в истории заказа', () => {
	const sheet = {
		template: {
			id: 'local',
			name: 'Скрытое название формы',
			items: ['Wi-Fi', 'Корпус', 'Экран'].map((label, i) => ({
				key: String(i),
				label,
				group: 'Тест',
				icon: 'screen'
			}))
		},
		results: [
			{ key: '0', status: 'ok', note: '' },
			{ key: '1', status: 'skipped', note: '' },
			{ key: '2', status: 'defect', note: 'Личное пояснение' }
		],
		photos: [
			{ attachment_id: 4597, description: 'Скрытое описание', x: 0, y: 0, width: 1, height: 1 }
		],
		note: 'Скрытое примечание'
	};

	it('при приёме в первую очередь показывает дефект и ограничивает число пунктов', () => {
		const created = {
			...entry(1, 'order.created', { checklist: sheet }),
			summary: 'Заказ № 7 принят, заполнен чек-лист при приёме'
		};
		const [item] = historyItems([created]);
		expect(item?.who).toBe('Администратор');
		expect(item?.text).toBe(
			created.summary + ' · Экран — Дефект, Wi-Fi — Исправно, ещё 1 · 1 фото'
		);
		expect(statusTimeline([created], order(7))[0]?.text).toBe(created.summary);
	});

	it('различает этапы, снятие отдельной отметки и удаление всей проверки', () => {
		const changed = {
			...sheet,
			results: [{ ...sheet.results[0]! }, { key: '2', status: 'ok', note: '' }],
			photos: []
		};
		const updated = entry(3, 'order.updated', {
			changes: {
				checklist: [sheet, changed],
				outgoing_checklist: [sheet, null]
			}
		});
		expect(historyItems([updated])[0]?.text).toBe(
			'Запись 3 · Приём · Корпус — Пропущено → отметка снята, Экран — Дефект → Исправно · Фото 1 → 0 · Выдача · проверка удалена'
		);
	});

	it('при замене пункта с тем же ключом не приписывает новому пункту прежний результат', () => {
		const changed = {
			...sheet,
			template: {
				...sheet.template,
				items: sheet.template.items.map((i) => (i.key === '2' ? { ...i, label: 'Камера' } : i))
			},
			results: sheet.results.filter((r) => r.key !== '2')
		};
		const updated = entry(3, 'order.updated', {
			changes: { outgoing_checklist: [sheet, changed] }
		});
		const text = historyItems([updated])[0]?.text;
		expect(text).toContain('Экран — пункт удалён');
		expect(text).not.toContain('Камера — Дефект');
	});

	it('игнорирует повреждённые данные и не выводит содержание пояснений и идентификаторы фото', () => {
		const cases: AuditEntry['details'][] = [
			{ checklist: [sheet, {}] },
			{ checklist: [sheet] },
			{ checklist: [true, null] },
			{ outgoing_checklist: [sheet, { ...sheet, note: 'Другое пояснение' }] },
			{ checklist: [sheet, { ...sheet, results: [...sheet.results].reverse() }] }
		];
		for (const changes of cases) {
			expect(historyItems([entry(3, 'order.updated', { changes })])[0]?.text).toBe('Запись 3');
		}
	});
});
