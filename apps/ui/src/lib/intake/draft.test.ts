import { afterEach, describe, expect, it, vi } from 'vitest';
import { phoneDraft } from '#lib/format/phone-entry.js';
import type { AppSettings } from '$api/AppSettings';
import type { Status } from '$api/Status';
import { device, order, STATUSES } from '#lib/app/fixtures.test-helper.js';
import {
	acceptedAnswer,
	applyDevice,
	unlinkDevice,
	attemptOf,
	claimDraft,
	INTAKE_DRAFT_KEY,
	storeDraft,
	checkTemplateDevice,
	emptyDraft,
	finishClientName,
	intakeStatuses,
	joinChips,
	lateAnswer,
	mergeSuggestions,
	missingRequired,
	newDraftKey,
	parseDraft,
	phoneIssue,
	photoLock,
	prepareTemplatePublication,
	photosMayBeOrders,
	REQUIRED_LABELS,
	startsAnotherOrder,
	serialQuery,
	selectedMalfunctions,
	setReceivedAt,
	splitChips,
	suggestPaymentTime,
	toNewOrder,
	updateMalfunctionChips,
	withPrefill,
	type IntakeDraft
} from './draft.js';

const SETTINGS: AppSettings = {
	currency_symbol: '₽',
	master_percent: 40,
	diagnostics_overdue_days: 3,
	ready_stale_days: 14,
	default_warranty: '30 дней',
	intake_required_fields: false,
	show_partner_order_number: true,
	issue_required: [],
	default_service_point_id: null,
	default_master_user_id: 7,
	firm_name: '',
	firm_phone: '',
	firm_details: '',
	firm_legal_details: '',
	firm_links: [],
	status_url: '',
	intake_terms: '',
	intake_terms_formatted: false,
	issue_terms: '',
	issue_terms_formatted: false,
	client_part_warranty: 'Условия сервиса.',
	timezone: 'UTC',
	phone_country: 'RU'
};
const STATUS_LIST: Status[] = [
	...STATUSES,
	{
		id: 5,
		name: 'Старая диагностика',
		kind: 'diagnostics',
		color: 'red',
		warranty_intake: false,
		sort_order: 0,
		archived: true
	},
	{
		id: 6,
		name: 'Ещё диагностика',
		kind: 'diagnostics',
		color: 'red',
		warranty_intake: false,
		sort_order: 9,
		archived: false
	}
];
const empty = () => emptyDraft(SETTINGS, STATUS_LIST);
/** The required fields filled for a new client. */
const filled = (over: Partial<IntakeDraft> = {}): IntakeDraft => ({
	...empty(),
	phones: [{ phone: '89211234567', note: '' }],
	deviceType: 'Телефон',
	malfunction: 'не заряжается',
	...over
});
/** A draft key: a UUID, as `crypto.randomUUID` makes it. */
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
/** Every new draft has a key of its own: compare the rest. */
const sansKey = (d: IntakeDraft) => ({ ...d, key: '' });

function replayOf(d: IntakeDraft) {
	const form = toNewOrder(d, null);
	return order(7, {
		...form,
		device: null,
		client_id: d.clientId ?? 5,
		status_id: form.status_id ?? 1,
		received_at: d.receivedAt ?? '2026-12-14T19:50:15',
		created_at: '2026-12-14T19:50:15'
	});
}
const replay = replayOf(filled());

it('помечает сохранённый черновик временем, сохраняя поля и возможность повтора', () => {
	const draft = filled({ password: '4821', pattern: '1596', owner: 5 });
	draft.attempt = attemptOf(draft);
	try {
		storeDraft(draft, 1234567);
		const raw = localStorage.getItem(INTAKE_DRAFT_KEY)!;
		expect(JSON.parse(raw)).toEqual({ ...draft, savedAt: 1234567 });
		expect(draft).not.toHaveProperty('savedAt');
		const restored = parseDraft(claimDraft(raw, 5), SETTINGS, STATUS_LIST);
		expect(restored).toEqual(draft);
		expect(acceptedAnswer(restored, replayOf(draft))).toBe('close');
	} finally {
		localStorage.removeItem(INTAKE_DRAFT_KEY);
	}
});

it('повтор без прежней попытки сравнивает содержимое с заказом', () => {
	const original = filled({
		model: 'M-1',
		clientId: 7,
		checklist: {
			template: {
				id: 'ports',
				name: 'Осмотр',
				items: [{ key: 'one', label: 'USB', group: 'Разъёмы', icon: 'usb' }]
			},
			results: [{ key: 'one', status: 'defect', note: 'Люфт' }],
			note: 'Без кабеля',
			photos: []
		}
	});
	const saved = replayOf(original);
	expect(acceptedAnswer({ ...original, model: ' M-1 ' }, saved)).toBe('close');
	for (const change of [
		{ model: 'M-2' },
		{ malfunction: 'Другая' },
		{ clientId: 11 },
		{ clientPart: '' },
		{ prepayment: 77 },
		{ checklist: null },
		{ checklist: { ...original.checklist!, note: 'С кабелем' } }
	]) {
		const changed = { ...original, ...change };
		expect(acceptedAnswer(changed, saved)).toBe('keep');
		expect(lateAnswer(structuredClone(changed), changed, saved)).toBe('mark');
	}
});

afterEach(() => vi.unstubAllGlobals());

describe('emptyDraft', () => {
	it('в старом черновике номер партнёра пустой, при создании пустое поле не отправляется', () => {
		const d = parseDraft('{"fullName":"СЦ Орбита"}', SETTINGS, STATUS_LIST);
		expect(d.partnerOrderNumber).toBe('');
		expect(empty().partnerOrderNumber).toBe('');
		d.partnerOrderNumber = '  ';
		expect(toNewOrder(d, null)).not.toHaveProperty('partner_order_number');
		d.partnerOrderNumber = ' СЦ-007/26 ';
		const restored = parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST);
		expect(toNewOrder(restored, null).partner_order_number).toBe('СЦ-007/26');
		expect(attemptOf(restored)).not.toBe(attemptOf({ ...d, partnerOrderNumber: '' }));
	});

	it('empty draft takes master, warranty and the first diagnostics status', () => {
		const d = empty();
		expect(d.masterId).toBe(7);
		expect(d.warranty).toBe('30 дней');
		// «Диагностика» (2) comes before «Ещё диагностика» (6); the archived one (5) is skipped.
		expect(d.statusId).toBe(2);
		expect(d.clientId).toBeNull();
		expect(d.phones).toEqual([{ phone: '', note: '' }]);
		expect(d.completeness).toEqual([]);
		expect(d.prepayment).toBeNull();
		expect(d.pattern).toBe('');
		expect(d.acceptedAs).toBeNull();
	});

	it('every draft gets a key of its own', () => {
		const [a, b] = [empty(), empty()];
		expect(a.key).toMatch(UUID);
		expect(b.key).toMatch(UUID);
		expect(a.key).not.toBe(b.key);
	});

	it('the key is made without randomUUID too (a page not on a secure address)', () => {
		const getRandomValues = crypto.getRandomValues.bind(crypto);
		vi.stubGlobal('crypto', { getRandomValues });
		const [a, b] = [newDraftKey(), newDraftKey()];
		expect(a).toMatch(UUID);
		expect(a).not.toBe(b);
	});

	it('without a diagnostics status the server picks the status', () => {
		expect(
			emptyDraft(
				SETTINGS,
				STATUSES.filter((s) => s.kind !== 'diagnostics')
			).statusId
		).toBe(null);
	});

	it('a new order starts in work: open and diagnostics statuses, not archived, in their order', () => {
		expect(intakeStatuses(STATUS_LIST).map((s) => s.id)).toEqual([1, 2, 6]);
	});
});

describe('toNewOrder', () => {
	it('не классифицирует старый номер и игнорирует неизвестный тип в черновике', () => {
		for (const serialKind of [undefined, 'unknown', 1]) {
			const d = parseDraft(
				JSON.stringify({ serial: '00123456', serialKind }),
				SETTINGS,
				STATUS_LIST
			);
			expect(d.serialKind).toBeNull();
			expect(toNewOrder(d, null, false, true)).not.toHaveProperty('serial_kind');
		}
	});

	it.each(['sn', 'imei'] as const)(
		'хранит %s в черновике отдельно от номера и сверяет повтор',
		(serialKind) => {
			const d = filled({ serial: ' 00123456 ', serialKind });
			const restored = parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST);
			expect(restored).toEqual(d);
			expect(toNewOrder(restored, null, false, true)).toMatchObject({
				serial: '00123456',
				serial_kind: serialKind
			});
			expect(toNewOrder(restored, null)).not.toHaveProperty('serial_kind');
			const saved = { ...replayOf(d), serial_kind: serialKind };
			expect(acceptedAnswer(restored, saved)).toBe('close');
			const changed = { ...restored, serialKind: null };
			expect(acceptedAnswer(changed, saved)).toBe('keep');
			expect(acceptedAnswer({ ...changed, attempt: attemptOf(d) }, saved)).toBe('keep');
			restored.serial = ' ';
			expect(toNewOrder(restored, null, false, true)).not.toHaveProperty('serial_kind');
			expect(parseDraft(JSON.stringify(restored), SETTINGS, STATUS_LIST).serialKind).toBe(
				serialKind
			);
		}
	);

	it.each([
		['Иванов иВАН иванович', 'Иванов Иван Иванович'],
		[' сервис 24 ', 'сервис 24'],
		[' ПЕТРОВа-сЁМИНА  анна-мАрия ', 'Петрова-Сёмина  Анна-Мария'],
		['иВаНоВ и.и.', 'Иванов И.И.'],
		['и. п. семёнов', 'И. П. Семёнов'],
		['ООО ТехноСервис', 'ООО ТехноСервис'],
		['ип ПЕТРОВ', 'ип ПЕТРОВ'],
		['«Фирма и К°»', '«Фирма и К°»']
	])('готовит ФИО «%s» даже при отправке прямо из поля', (fullName, expected) => {
		const draft = filled({ fullName });
		expect(toNewOrder(draft, null).client).toMatchObject({ new: { full_name: expected } });
		expect(draft.fullName).toBe(fullName);
	});

	it('после отмены отправляет исходное ФИО из черновика и при повторной попытке', () => {
		const fullName = 'Иванов иВАН иванович';
		const draft = filled({ fullName, nameCase: 'original' });
		draft.attempt = attemptOf(draft);
		const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
		expect(restored.nameCase).toBe('original');
		expect(toNewOrder(restored, null).client).toMatchObject({ new: { full_name: fullName } });
		expect(acceptedAnswer(restored, replay)).toBe('close');
	});

	it('потеря фокуса после Ctrl+Enter не превращает отправленный черновик в изменённый', () => {
		const draft = filled({ fullName: 'Иванов иВАН иванович' });
		expect(finishClientName(draft)).toBe(true);
		const sent = structuredClone(draft);
		const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
		expect(finishClientName(restored)).toBe(false);
		expect(lateAnswer(restored, sent, null)).toBe('close');
		expect(toNewOrder(restored, null).client).toMatchObject({
			new: { full_name: 'Иванов Иван Иванович' }
		});
	});

	it('повторяет незавершённый приём старой версии с тем же написанием ФИО', () => {
		const draft = filled({ fullName: 'Иванов иВАН', nameCase: 'original' });
		const raw = JSON.stringify({ ...draft, attempt: attemptOf(draft), nameCase: undefined });
		const restored = parseDraft(raw, SETTINGS, STATUS_LIST);
		expect(toNewOrder(restored, null).client).toMatchObject({ new: { full_name: 'Иванов иВАН' } });
		expect(acceptedAnswer(restored, replay)).toBe('close');
	});

	it('builds a new client order with kopecks and trimmed text', () => {
		const d = {
			...empty(),
			fullName: ' Пётр ',
			phones: [{ phone: '89211234567', note: '' }],
			deviceType: 'Телефон',
			malfunction: 'не заряжается',
			prepayment: 200_000
		};
		expect(toNewOrder(d, 1)).toMatchObject({
			client: {
				new: { full_name: 'Пётр', phones: [{ phone: '89211234567', note: '' }] }
			},
			service_point_id: 1,
			prepayment: 200_000
		});
	});

	it('uses the existing client id', () => {
		const order = toNewOrder(filled({ clientId: 5, fullName: 'Другое имя' }), null);
		expect(order.client).toEqual({ existing: 5 });
		expect(order.service_point_id).toBeNull();
	});

	it('takes every field of the form', () => {
		const draft = filled({
			fullName: 'ПЕТРОВ ПЁТР',
			phones: [
				{ phone: '89211234567', note: ' ' },
				{ phone: '', note: '' },
				{ phone: '+7 (921) 000-00-01', note: ' жена ' }
			],
			source: ' Авито ',
			address: ' ул. Тестовая, 1 ',
			brand: ' Тест ',
			model: 'Модель 5 ',
			color: 'Чёрный',
			serial: ' 356000000000001 ',
			password: ' 12 34 ',
			pattern: '1596',
			completeness: ['Чехол', 'Зарядка'],
			condition: ['Царапины'],
			malfunctionChips: ['Не включается', 'Залит'],
			malfunction: ' Не включается, Залит, после падения ',
			masterId: 3,
			statusId: 6,
			estimateFrom: 500_000,
			estimateTo: 700_000,
			prepayment: null,
			warranty: ' 90 дней ',
			comment: ' позвонить вечером '
		});
		const order = toNewOrder(draft, 2);
		expect(order).toEqual({
			client: {
				new: {
					full_name: 'Петров Пётр',
					phones: [
						{ phone: '89211234567', note: '' },
						{ phone: '79210000001', note: 'жена' }
					],
					address: 'ул. Тестовая, 1',
					note: '',
					source: 'Авито',
					blacklisted: false
				}
			},
			service_point_id: 2,
			status_id: 6,
			device_type: 'Телефон',
			brand: 'Тест',
			model: 'Модель 5',
			serial: '356000000000001',
			color: 'Чёрный',
			// A password may have spaces of its own.
			device_password: ' 12 34 ',
			device_pattern: '1596',
			completeness: 'Чехол, Зарядка',
			device_condition: 'Царапины',
			client_part: null,
			malfunction: 'Не включается, Залит, после падения',
			internal_comment: 'позвонить вечером',
			master_user_id: 3,
			estimate_from: 500_000,
			estimate_to: 700_000,
			prepayment: 0,
			warranty: '90 дней',
			need_call: false,
			need_parts: false,
			attachment_draft: draft.key,
			request_key: draft.key
		});
	});

	it('the pattern key of the draft goes to the order; without one it is empty', () => {
		expect(toNewOrder(filled({ pattern: '1596' }), null).device_pattern).toBe('1596');
		expect(toNewOrder(filled(), null).device_pattern).toBe('');
	});

	it('передаёт ключ, даже когда ещё нет уведомления о снимке, и узнаёт прежнюю попытку', () => {
		const d = filled();
		expect(toNewOrder(d, null)).toMatchObject({
			attachment_draft: d.key,
			request_key: d.key
		});
		expect(JSON.parse(attemptOf(d)).attachment_draft).toBeNull();
	});
});

describe('missingRequired', () => {
	it('на сервере без поддержки стран отличает номер с выбором страны от местного без него', () => {
		const restored = phoneDraft({ selected: 'RU', text: '21234' }, '');
		const draft = filled({ phones: [restored] });
		expect(phoneIssue(draft, undefined)?.message).toContain('обновите сервер');
		expect(missingRequired(draft, false, undefined)).toEqual(['contact']);
		expect(phoneIssue(draft, 'RU')).toBeUndefined();
		expect(missingRequired(draft, false, 'RU')).toEqual([]);

		const local = { phone: '21234', note: '' };
		const legacy = filled({ phones: [local] });
		expect(phoneIssue(legacy, undefined)).toBeUndefined();
		expect(missingRequired(legacy, false, undefined)).toEqual([]);
		const both = filled({ phones: [restored, local] });
		expect(missingRequired(both, false, undefined)).toEqual([]);
		expect(phoneIssue(both, undefined)?.index).toBe(0);
		const chosen = { ...draft, clientId: 7 };
		expect(missingRequired(chosen, false, undefined)).toEqual([]);
		expect(phoneIssue(chosen, undefined)).toBeUndefined();
	});

	it.each([
		{
			reason: 'международный номер не дописан',
			phone: phoneDraft({ selected: 'RU', text: '+37529' }, '')
		},
		{
			reason: 'отклонена вставка',
			phone: { phone: '21234', note: '', rejectedPaste: true as const }
		},
		{
			reason: 'введённый и сохранённый номера различаются',
			phone: { ...phoneDraft({ selected: 'RU', text: '21234' }, ''), phone: '21235' }
		}
	])('не засчитывает ошибочный контакт, если $reason', ({ phone }) => {
		const draft = filled({ phones: [phone] });
		expect(phoneIssue(draft, 'RU')?.index).toBe(0);
		expect(missingRequired(draft, false, 'RU')).toEqual(['contact']);
		expect(missingRequired({ ...draft, fullName: 'Анна' }, false, 'RU')).toEqual([]);
		expect(missingRequired({ ...draft, clientId: 7 }, false, 'RU')).toEqual([]);
		const local = phoneDraft({ selected: 'RU', text: '21234' }, '');
		for (const phones of [
			[phone, local],
			[local, phone]
		]) {
			const other = { ...draft, phones };
			expect(missingRequired(other, false, 'RU')).toEqual([]);
			expect(phoneIssue(other, 'RU')?.index).toBe(phones.indexOf(phone));
		}
	});

	it('requires a phone or a name, a device type and a malfunction', () => {
		expect(missingRequired(empty()).map((k) => REQUIRED_LABELS[k])).toEqual([
			'Телефон или ФИО',
			'Тип устройства',
			'Неисправность'
		]);
		const base = filled({ phones: [{ phone: '', note: '' }] });
		expect(missingRequired(base)).toEqual(['contact']);
		expect(missingRequired({ ...base, fullName: '  ' })).toEqual(['contact']);
		expect(missingRequired({ ...base, phones: [{ phone: '1234', note: '' }] })).toEqual([
			'contact'
		]);
		// A small town number «2-12-34» is a phone; any of the phones counts.
		expect(
			missingRequired({
				...base,
				phones: [
					{ phone: '', note: '' },
					{ phone: '21234', note: '' }
				]
			})
		).toEqual([]);
		expect(missingRequired({ ...base, fullName: 'ПЕТРОВ' })).toEqual([]);
		// The client chosen among the found ones is the contact.
		expect(missingRequired({ ...base, clientId: 5 })).toEqual([]);
		expect(missingRequired(filled({ deviceType: ' ' }))).toEqual(['deviceType']);
		expect(missingRequired(filled({ malfunction: ' ' }))).toEqual(['malfunction']);
		expect(missingRequired(filled({ malfunction: '', malfunctionChips: ['Залит'] }))).toEqual([
			'malfunction'
		]);
	});

	it('with «intake_required_fields» the brand and the model too, as the server checks', () => {
		expect(missingRequired(filled(), true).map((k) => REQUIRED_LABELS[k])).toEqual([
			'Бренд',
			'Модель'
		]);
		expect(missingRequired(empty(), true)).toEqual([
			'contact',
			'deviceType',
			'brand',
			'model',
			'malfunction'
		]);
		expect(missingRequired(filled({ brand: 'Тест', model: ' М1 ' }), true)).toEqual([]);
	});
});

describe('редактирование неисправности', () => {
	const options = ['Не включается', 'Перегрев', 'Разбит экран'];

	it('узнаёт фразы без учёта регистра и ё, сохраняя знаки и написание в поле', () => {
		const text = 'После  воды,\nне включается, РАЗЪЕМ  C++';
		const chips = ['Не включается', 'Разъём C++'];
		expect(selectedMalfunctions(text, [...chips, 'Разъём C+'])).toEqual(chips);
		expect(updateMalfunctionChips(text, [], chips)).toBe(text);
		expect(updateMalfunctionChips(text, chips, ['Разъём C++'])).toBe('После  воды,\nРАЗЪЕМ  C++');
		const restored = parseDraft(
			JSON.stringify({ malfunction: text, malfunctionChips: chips }),
			SETTINGS,
			STATUS_LIST
		);
		expect(restored.malfunction).toBe(text);
		expect(toNewOrder(restored, null).malfunction).toBe(text);
	});

	it('оставляет вторую или первую фразу при снятии соседней через перенос строки', () => {
		const both = ['Не включается', 'Перегрев'];
		for (const sep of ['\n', '\r\n', ',\n', ', \r\n']) {
			const text = 'Не включается' + sep + 'Перегрев';
			expect(updateMalfunctionChips(text, both, ['Перегрев'])).toBe('Перегрев');
			expect(updateMalfunctionChips(text, both, ['Не включается'])).toBe('Не включается');
		}
	});

	it('добавляет отдельную фразу и сохраняет введённый текст и остальные отметки', () => {
		const note = 'Не включается после дождя,\n  проверить разъём';
		const first = updateMalfunctionChips(note, [], ['Не включается']);
		expect(first).toBe(note + ', Не включается');
		const both = updateMalfunctionChips(first, ['Не включается'], ['Не включается', 'Перегрев']);
		expect(selectedMalfunctions(both, options)).toEqual(['Не включается', 'Перегрев']);
		expect(updateMalfunctionChips(both, ['Не включается', 'Перегрев'], ['Перегрев'])).toBe(
			note + ', Перегрев'
		);
	});

	it('узнаёт только целую фразу, введённую вручную, и сохраняет изменённое описание', () => {
		const text = 'Не включается иногда,\nРазбит экран,  Перегрев';
		expect(selectedMalfunctions(text, options)).toEqual(['Перегрев', 'Разбит экран']);
		expect(updateMalfunctionChips(text, [], ['Разбит экран'])).toBe(text);
		expect(updateMalfunctionChips(text, options, ['Перегрев'])).toBe(
			'Не включается иногда,\nПерегрев'
		);
	});

	it('снимает отметку в начале и конце отдельной строки, в том числе у старого многострочного названия', () => {
		const phrase = 'Шлейф (экран)\nотошёл';
		expect(selectedMalfunctions(phrase + ', мигает', [phrase])).toEqual([phrase]);
		expect(updateMalfunctionChips(phrase + ', мигает', [phrase], [])).toBe('мигает');
		expect(updateMalfunctionChips('Мигает\r\n' + phrase, [phrase], [])).toBe('Мигает');
	});

	it('продолжает начатую строку или список, сохраняя разделители вокруг свободного текста', () => {
		for (const text of ['Мигает, ', 'Мигает\n  ']) {
			expect(updateMalfunctionChips(text, [], ['Перегрев'])).toBe(text + 'Перегрев');
		}
		expect(updateMalfunctionChips('Мигает,', [], ['Перегрев'])).toBe('Мигает, Перегрев');
		expect(updateMalfunctionChips('Мигает, Перегрев\n  после воды', ['Перегрев'], [])).toBe(
			'Мигает\n  после воды'
		);
	});
});

describe('parseDraft', () => {
	it('переносит старые отметки в описание, включая убранные из справочника', () => {
		const old = JSON.stringify({
			malfunctionChips: ['Редкая поломка', 'Перегрев'],
			malfunction: 'Перегрев,\nпроверить разъём'
		});
		const d = parseDraft(old, SETTINGS, STATUS_LIST);
		expect(d.malfunction).toBe('Редкая поломка, Перегрев,\nпроверить разъём');
		expect(d.malfunctionChips).toEqual(['Редкая поломка', 'Перегрев']);
		expect(parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST)).toEqual(d);
		expect(toNewOrder(d, null).malfunction).toBe(d.malfunction);
	});
	it('garbage in storage gives an empty draft', () => {
		for (const raw of [null, '', '{', '[]', 'null', '42', '"x"']) {
			const d = parseDraft(raw, SETTINGS, STATUS_LIST);
			expect(sansKey(d), String(raw)).toEqual(sansKey(empty()));
			expect(d.key).toMatch(UUID);
		}
	});

	it('a round trip keeps everything', () => {
		const d = filled({
			clientId: 7,
			newClient: true,
			fullName: 'ПЕТРОВ ПЁТР',
			phones: [
				{ phone: '89211234567', note: '' },
				{ phone: '89210000001', note: 'жена' }
			],
			source: 'Авито',
			address: 'ул. Тестовая, 1',
			pattern: '1596',
			completeness: ['Чехол'],
			condition: ['Царапины'],
			malfunctionChips: ['Залит'],
			malfunction: 'Залит, не заряжается',
			masterId: null,
			statusId: 1,
			estimateFrom: 1,
			estimateTo: 2,
			prepayment: 100_000,
			warranty: '',
			comment: 'тест'
		});
		d.acceptedAs = { id: 12, key: d.key, clientId: 7 };
		d.attempt = attemptOf(d);
		expect(parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST)).toEqual(d);
		for (const attempt of [42, null, ['x']]) {
			const raw = JSON.stringify({ attempt });
			expect(parseDraft(raw, SETTINGS, STATUS_LIST).attempt, String(attempt)).toBeNull();
		}
	});

	it('a draft of the old kind (without a key) gets a new one', () => {
		const raw = JSON.stringify({ malfunction: 'Не включается' });
		const [a, b] = [parseDraft(raw, SETTINGS, STATUS_LIST), parseDraft(raw, SETTINGS, STATUS_LIST)];
		expect(a.malfunction).toBe('Не включается');
		expect(a.key).toMatch(UUID);
		expect(a.key).not.toBe(b.key);
		// The server takes 1–64 letters, digits and dashes: anything else is no key either.
		for (const key of ['', 'с пробелом', 'x'.repeat(65), 42]) {
			const d = parseDraft(JSON.stringify({ key }), SETTINGS, STATUS_LIST);
			expect(d.key, String(key)).toMatch(UUID);
		}
		expect(parseDraft('{"key":"Ab-1"}', SETTINGS, STATUS_LIST).key).toBe('Ab-1');
	});

	it('the mark of an order accepted from the draft belongs to its key', () => {
		const key = 'k-1';
		const read = (acceptedAs: unknown) =>
			parseDraft(JSON.stringify({ key, acceptedAs }), SETTINGS, STATUS_LIST).acceptedAs;
		expect(read({ id: 7, key, clientId: 3 })).toEqual({ id: 7, key, clientId: 3 });
		for (const acceptedAs of [
			// A mark of 5.1 (a number) has no key to belong to.
			7,
			'12',
			null,
			{ id: 7, key: 'k-2', clientId: 3 },
			{ id: 0, key, clientId: 3 },
			{ id: 1.5, key, clientId: 3 },
			{ id: 7, clientId: 3 },
			{ id: 7, key, clientId: -1 }
		]) {
			expect(read(acceptedAs), JSON.stringify(acceptedAs)).toBeNull();
		}
	});

	it('keeps valid fields and drops invalid ones', () => {
		const d = parseDraft(
			JSON.stringify({
				clientId: '5',
				phones: [{ phone: '+7 921 123-45-67', note: 'раб' }, { phone: 5 }, 'x'],
				deviceType: 'Телефон',
				completeness: ['Чехол', 7, 'Зарядка'],
				condition: 'Царапины, скол ',
				estimateFrom: 600000,
				estimateTo: -5,
				prepayment: 1.5,
				master: 42,
				statusId: 4,
				extra: 'ignored'
			}),
			SETTINGS,
			STATUS_LIST
		);
		expect(d).toEqual({
			...empty(),
			key: d.key,
			phones: [{ phone: '79211234567', note: 'раб' }],
			deviceType: 'Телефон',
			completeness: ['Чехол', 'Зарядка'],
			// Chips stored as text (R16) come back as chips.
			condition: ['Царапины', 'скол'],
			estimateFrom: 600000
		});
		// «Выдан» (4) cannot start an order: the default status instead.
		expect(d.statusId).toBe(2);
	});

	it('a pattern the server would not take is not restored: no pattern', () => {
		const parse = (pattern: unknown) =>
			parseDraft(JSON.stringify({ pattern }), SETTINGS, STATUS_LIST).pattern;
		expect(parse('15963')).toBe('15963');
		// Three points, a repeat, a point off the grid, not text.
		for (const pattern of ['159', '1559', '1590', 1596, null])
			expect(parse(pattern), String(pattern)).toBe('');
	});

	it('the master is a user: a draft of an older version (master as text) gets the default one', () => {
		const parse = (o: object) => parseDraft(JSON.stringify(o), SETTINGS, STATUS_LIST).masterId;
		expect(parse({ master: 'АНТОН' })).toBe(7);
		expect(parse({ masterId: 3 })).toBe(3);
		expect(parse({ masterId: null })).toBeNull();
	});

	it('a draft without phones still has the phone field', () => {
		expect(parseDraft(JSON.stringify({ phones: [] }), SETTINGS, STATUS_LIST).phones).toEqual([
			{ phone: '', note: '' }
		]);
	});
});

describe('withPrefill', () => {
	it('intake for a client keeps the draft of that client and replaces any other', () => {
		const mine = filled({ clientId: 5, malfunction: 'своё' });
		expect(withPrefill(mine, { clientId: 5 }, SETTINGS, STATUS_LIST)).toEqual(mine);
		for (const other of [filled({ clientId: 6 }), filled()]) {
			const d = withPrefill(other, { clientId: 5 }, SETTINGS, STATUS_LIST);
			expect(sansKey(d)).toEqual(sansKey({ ...empty(), clientId: 5 }));
			// A new draft: its photos and its attempt are not those of the one replaced.
			expect(d.key).not.toBe(other.key);
		}
	});

	it('a draft already accepted is replaced by intake for any client', () => {
		for (const clientId of [5, 6, null]) {
			const accepted = filled({ clientId });
			accepted.acceptedAs = { id: 9, key: accepted.key, clientId: 5 };
			const d = withPrefill(accepted, { clientId: 5 }, SETTINGS, STATUS_LIST);
			expect(sansKey(d), String(clientId)).toEqual(sansKey({ ...empty(), clientId: 5 }));
			expect(d.key).not.toBe(accepted.key);
		}
	});

	it('without a prefill the draft stays', () => {
		const d = filled({ clientId: 6 });
		expect(withPrefill(d, {}, SETTINGS, STATUS_LIST)).toBe(d);
	});
});

describe('chips as text (R16)', () => {
	it('joins with a comma and splits back trimmed', () => {
		expect(joinChips(['Чехол', ' Зарядка '])).toBe('Чехол, Зарядка');
		expect(splitChips(' Чехол, Зарядка ,, ')).toEqual(['Чехол', 'Зарядка']);
		expect(splitChips('')).toEqual([]);
	});
});

describe('mergeSuggestions', () => {
	it('dictionary first, then the values of past orders not in it, ignoring case', () => {
		expect(mergeSuggestions(['Телефон', 'Ноутбук'], ['телефон', 'Планшет', 'Ноутбук '])).toEqual([
			'Телефон',
			'Ноутбук',
			'Планшет'
		]);
	});
});

describe('lookups', () => {
	it('the serial is looked up from five characters', () => {
		expect(serialQuery(' 3560 ')).toBeNull();
		expect(serialQuery(' 35600 ')).toBe('35600');
	});
});

describe('lateAnswer', () => {
	const sent = filled({ fullName: 'Тестов', brand: 'Тест', model: 'М1', serial: '356789' });

	it('the very draft that was sent goes', () => {
		expect(lateAnswer(structuredClone(sent), sent, null)).toBe('close');
	});

	it('the draft changed since then is marked as accepted, whatever was changed', () => {
		// Its key is the key of the attempt: the name, the phone or the device edited is still it.
		for (const now of [
			{ ...sent, fullName: 'Тестов Пётр' },
			{ ...sent, phones: [{ phone: '89210000001', note: '' }] },
			{ ...sent, deviceType: 'Ноутбук', model: 'М2', serial: '356780' },
			{ ...sent, comment: 'Позвонить вечером', prepayment: 50_000 }
		]) {
			expect(lateAnswer(now, sent, null), JSON.stringify(now)).toBe('mark');
		}
	});

	it('a repeat after no answer comes late: changed since the first attempt, it is marked, not closed', () => {
		const first = filled({ comment: '' });
		// «Принять» pressed again after an edit, then Esc: the repeat's answer comes to a closed sheet.
		const repeat = { ...first, comment: 'Позвонить вечером', attempt: attemptOf(first) };
		expect(lateAnswer(structuredClone(repeat), repeat, replay)).toBe('mark');
		// Nothing changed since the first attempt: it goes.
		const same = { ...first, attempt: attemptOf(first) };
		expect(lateAnswer(structuredClone(same), same, replay)).toBe('close');
	});

	it('a draft begun after it (another key) is left alone', () => {
		expect(lateAnswer({ ...sent, key: newDraftKey() }, sent, null)).toBe('other');
	});
});

describe('an earlier «Принять» of the draft that may have made the order', () => {
	const mark = (d: IntakeDraft, clientId: number) => ({ id: 9, key: d.key, clientId });
	const client = (id: number, ...phones: string[]) => ({
		id,
		full_name: '',
		phones: phones.map((phone) => ({ phone, note: '' }))
	});

	it('locks the photos: they would not go to that order', () => {
		const d = filled();
		expect(empty().attempt).toBeNull();
		expect(photoLock(d)).toBeNull();
		// No answer in time: whether the order is there is not known yet.
		expect(photoLock({ ...d, attempt: attemptOf(d) })).toBe('unanswered');
		expect(photoLock({ ...d, attempt: attemptOf(d), acceptedAs: mark(d, 1) })).toBe('accepted');
	});

	it('its photos are not released when the draft goes: the order may still take them', () => {
		const d = filled();
		expect(photosMayBeOrders(d)).toBe(false);
		// No answer yet: the POST /orders may still attach them; the server's 24 h cleanup is the way out.
		expect(photosMayBeOrders({ ...d, attempt: attemptOf(d) })).toBe(true);
		expect(photosMayBeOrders({ ...d, acceptedAs: mark(d, 1) })).toBe(true);
	});

	it('the order it made closes the sheet, unless the draft was changed since', () => {
		const d = filled({ fullName: 'Тестов', model: 'М1' });
		// No earlier attempt: whatever came is this draft's order.
		expect(acceptedAnswer(d, null)).toBe('close');
		const sent = { ...d, attempt: attemptOf(d) };
		expect(acceptedAnswer(sent, replay)).toBe('close');
		// Only what goes to the server counts: spaces around a value are no change.
		expect(acceptedAnswer({ ...sent, model: ' М1 ' }, replay)).toBe('close');
		for (const changed of [
			{ ...sent, comment: 'Позвонить вечером' },
			{ ...sent, fullName: 'Тестов Пётр' },
			{ ...sent, model: 'М2' },
			{ ...sent, prepayment: 100_000 }
		]) {
			expect(acceptedAnswer(changed, replay), JSON.stringify(changed)).toBe('keep');
		}
	});

	it('another client than the one it was sent for starts another order', () => {
		const fresh = filled();
		expect(startsAnotherOrder(fresh, client(5))).toBe(false);
		const existing = filled({ clientId: 5 });
		const timedOut = { ...existing, attempt: attemptOf(existing) };
		expect(startsAnotherOrder(timedOut, client(5))).toBe(false);
		expect(startsAnotherOrder(timedOut, client(6))).toBe(true);
		// Accepted: the client of that order is known.
		const marked = { ...fresh, attempt: attemptOf(fresh), acceptedAs: mark(fresh, 5) };
		expect(startsAnotherOrder(marked, client(5))).toBe(false);
		expect(startsAnotherOrder(marked, client(6))).toBe(true);
	});

	it('the client a new-client attempt may have made is the same client: one with its phone', () => {
		const fresh = filled({ phones: [{ phone: '89211234567', note: '' }] });
		const timedOut = { ...fresh, attempt: attemptOf(fresh) };
		// Found by that phone after Esc and N: as the server keeps it, among others or not first.
		expect(startsAnotherOrder(timedOut, client(5, '79211234567'))).toBe(false);
		expect(startsAnotherOrder(timedOut, client(5, '74950000000', '9211234567'))).toBe(false);
		expect(startsAnotherOrder(timedOut, client(6, '79210000001'))).toBe(true);
		expect(startsAnotherOrder(timedOut, client(7))).toBe(true);
		// Sent with a name only: a client found by a phone typed later is another one.
		const named = filled({ phones: [{ phone: '', note: '' }], fullName: 'Тестов' });
		expect(startsAnotherOrder({ ...named, attempt: attemptOf(named) }, client(5, '1'))).toBe(true);
	});

	it('сохраняет ключ после потери ответа, если найден клиент без номера с отправленным полным ФИО', () => {
		const sent = filled({ phones: [{ phone: '', note: '' }], fullName: 'Тестов Пётр' });
		const restored = parseDraft(
			JSON.stringify({ ...sent, fullName: 'Тес', attempt: attemptOf(sent) }),
			SETTINGS,
			STATUS_LIST
		);
		const chosen = { ...client(5), full_name: 'ТЕСТОВ  Петр' };
		expect(startsAnotherOrder(restored, chosen)).toBe(false);
		expect(startsAnotherOrder(restored, { ...chosen, full_name: 'Тестов' })).toBe(true);
		expect(startsAnotherOrder(restored, { ...chosen, full_name: 'Тес' })).toBe(true);
		expect(
			startsAnotherOrder(restored, { ...client(5, '123456'), full_name: chosen.full_name })
		).toBe(true);
		expect(startsAnotherOrder({ ...restored, acceptedAs: mark(restored, 6) }, chosen)).toBe(true);
	});
});

describe('claimDraft', () => {
	const draftOf = (owner?: number) =>
		JSON.stringify({ fullName: 'ТЕСТОВ', ...(owner === undefined ? {} : { owner }) });

	it("another user's draft is dropped", () => {
		expect(claimDraft(draftOf(5), 6)).toBeNull();
	});
	it("the same user's draft stays as it is", () => {
		const raw = draftOf(5);
		expect(claimDraft(raw, 5)).toBe(raw);
	});
	it('a draft from before owners is kept once and gets the owner', () => {
		const claimed = claimDraft(draftOf(), 5)!;
		expect(JSON.parse(claimed)).toMatchObject({ fullName: 'ТЕСТОВ', owner: 5 });
		// Claimed: now it is not for anyone else.
		expect(claimDraft(claimed, 6)).toBeNull();
	});
	it('nothing stored, no sign-in, or an unreadable draft: left to the parser', () => {
		expect(claimDraft(null, 5)).toBeNull();
		expect(claimDraft(draftOf(5), null)).toBe(draftOf(5));
		expect(claimDraft('{oops', 5)).toBe('{oops');
		expect(parseDraft(draftOf(5), {} as AppSettings, STATUSES).owner).toBe(5);
	});
});

it.each([null, '', 'Дисплей'])(
	'сохраняет отметку о запчасти клиента %s в черновике и заказе',
	(clientPart) => {
		const draft = filled({ clientPart });
		const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
		expect(restored.clientPart).toBe(clientPart);
		expect(toNewOrder(restored, null).client_part).toBe(clientPart);
	}
);

describe('Дата приёма', () => {
	const now = { year: 2026, month: 12, day: 15, hour: 9, minute: 23, second: 18 };
	const restore = (draft: unknown) => parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);

	it('не фиксирует время в новом, старом и повреждённом черновике', () => {
		for (const draft of [
			empty(),
			restore({ deviceType: 'Телефон' }),
			restore({ receivedAt: '2026-02-29T10:05:00' }),
			restore({ receivedAt: '2026-12-14' }),
			restore({ receivedAt: 123 })
		]) {
			expect(draft.receivedAt).toBeNull();
			expect(toNewOrder(draft, null)).not.toHaveProperty('received_at');
		}
	});

	it('после потери ответа повторяет ручную дату и различает правку только времени', () => {
		const draft = filled({ receivedAt: '2026-12-14T19:50:15' });
		const first = toNewOrder(draft, null);
		expect(first).toHaveProperty('received_at', '2026-12-14T19:50:15');
		draft.attempt = attemptOf(draft);
		const restored = restore(draft);
		expect(toNewOrder(restored, null)).toEqual(first);
		expect(acceptedAnswer(restored, replay)).toBe('close');
		restored.receivedAt = '2026-12-14T19:51:00';
		expect(acceptedAnswer(restored, replay)).toBe('keep');
		expect(lateAnswer(restored, draft, replay)).toBe('mark');
		expect(lateAnswer(restore(restored), restored, replay)).toBe('mark');
	});

	it('проверяет фактическую дату при повторе без снимка попытки и после двух потерянных ответов', () => {
		const draft = filled({ receivedAt: '2026-12-14T19:50:00' });
		const saved = { ...replay, received_at: '2026-12-14T19:51:00' };
		for (const attempt of [null, attemptOf(draft)]) {
			const current = { ...draft, attempt };
			expect(acceptedAnswer(current, saved)).toBe('keep');
			expect(lateAnswer(restore(current), current, saved)).toBe('mark');
			const same = { ...replay, received_at: '2026-12-14T19:50:00' };
			expect(acceptedAnswer(current, same)).toBe('close');
			expect(lateAnswer(restore(current), current, same)).toBe('close');
		}
	});

	it('после двух обрывов возврат к «Сейчас» отличается от принятого вчера заказа', () => {
		const draft = filled({ receivedAt: null, prepayment: null });
		draft.attempt = attemptOf(draft);
		const saved = { ...replay, created_at: '2026-12-15T09:23:00' };
		expect(acceptedAnswer(draft, saved)).toBe('keep');
		expect(lateAnswer(restore(draft), draft, saved)).toBe('mark');
		expect(acceptedAnswer(draft, replay)).toBe('close');
	});

	it('если первая отправка не дошла, успешный приём после правки закрывает и переоткрытую форму', () => {
		const draft = filled({ receivedAt: '2026-12-14T19:50:00' });
		draft.attempt = attemptOf(draft);
		draft.receivedAt = '2026-12-14T19:51:00';
		expect(acceptedAnswer(draft, null)).toBe('close');
		expect(lateAnswer(restore(draft), draft, null)).toBe('close');
		expect(lateAnswer({ ...draft, receivedAt: null }, draft, null)).toBe('mark');
	});

	it('предлагает время приёма и для новой, и для уже заполненной в форме предоплаты', () => {
		const draft = filled();
		setReceivedAt(draft, '2026-12-14T19:50:15', now);
		expect(suggestPaymentTime(draft, now)).toBe('19:50');
		draft.prepayment = 50000;
		draft.paymentTime = '19:50';
		const restored = restore(draft);
		setReceivedAt(restored, '2026-12-14T20:05:00', now);
		expect(toNewOrder(restored, null).payment_time).toBe('20:05:00');
		setReceivedAt(restored, null, now);
		expect(toNewOrder(restored, null)).not.toHaveProperty('received_at');
		expect(toNewOrder(restored, null).payment_time).toBe('09:23:00');
	});

	it('оставляет время кассира, в том числе из черновика без признака ручного ввода', () => {
		for (const data of [
			{ prepayment: 50000, paymentTime: '19:56' },
			filled({ prepayment: 50000, paymentTime: '19:56', paymentTimeEdited: true })
		]) {
			const draft = restore(data);
			setReceivedAt(draft, '2026-12-14T19:50:00', now);
			expect(toNewOrder(draft, null)).toMatchObject({
				received_at: '2026-12-14T19:50:00',
				payment_time: '19:56:00'
			});
			setReceivedAt(draft, null, now);
			expect(toNewOrder(draft, null).payment_time).toBe('19:56:00');
		}
	});

	it('начинает следующий заказ того же клиента с автоматическим временем', () => {
		const draft = filled({
			clientId: 7,
			receivedAt: '2026-12-14T19:50:00',
			prepayment: 50000,
			paymentTime: '19:56',
			paymentTimeEdited: true
		});
		draft.acceptedAs = { key: draft.key, clientId: 7, id: 8 };
		const next = withPrefill(draft, { clientId: 7 }, SETTINGS, STATUS_LIST);
		expect(next.clientId).toBe(7);
		expect(next.paymentTimeEdited).toBe(false);
		expect(next.paymentTime).toBe('');
		expect(toNewOrder(next, null)).not.toHaveProperty('received_at');
	});
});

it('сохраняет выбор кассы отдельно от точки заказа и скрывает его для старой версии сервера', () => {
	const draft = filled({ prepayment: 15000, paymentPointId: 0 });
	const next = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
	expect(toNewOrder(next, 3, true)).toMatchObject({ service_point_id: 3, payment_point_id: 0 });
	expect(toNewOrder(next, 3, false)).not.toHaveProperty('payment_point_id');
	expect(attemptOf(next)).not.toBe(attemptOf({ ...next, paymentPointId: 3 }));
	expect(toNewOrder({ ...next, prepayment: null }, 3, true)).not.toHaveProperty('payment_point_id');
});

it('сохраняет способ и время внесения предоплаты в черновике', () => {
	const draft = filled({ prepayment: 12345, paymentMethod: 'transfer', paymentTime: '8:17' });
	const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
	expect(toNewOrder(restored, null)).toMatchObject({
		prepayment: 12345,
		payment_method: 'transfer',
		payment_time: '08:17:00'
	});
	expect(toNewOrder({ ...restored, prepayment: null }, null)).not.toHaveProperty('payment_method');
});

it('сохраняет чек-лист только своего черновика и различает повтор после его изменения', () => {
	const draft = empty();
	expect(toNewOrder(draft, null)).not.toHaveProperty('checklist');
	const attempt = attemptOf(draft);
	draft.checklist = {
		template: {
			id: 'phone',
			name: 'Телефон',
			items: [{ key: 'glass', label: 'Стекло', group: 'Осмотр', icon: 'glass' }]
		},
		results: [{ key: 'glass', status: 'defect', note: 'Скол' }],
		photos: [
			{ attachment_id: 5, description: 'Скол у угла', x: 0.1, y: 0, width: 0.5, height: 0.6 }
		],
		note: 'Не включается'
	};
	const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
	expect(toNewOrder(restored, null).checklist).toEqual(draft.checklist);
	expect(attemptOf(restored)).not.toEqual(attempt);
	expect(
		parseDraft(JSON.stringify({ ...draft, key: '!' }), SETTINGS, STATUS_LIST).checklist
	).toBeNull();
	expect(
		parseDraft(JSON.stringify({ ...draft, checklist: { template: null } }), SETTINGS, STATUS_LIST)
			.checklist
	).toBeNull();
});

function configuredDraft() {
	const source = {
		id: 'laptop',
		name: 'Ноутбук',
		items: [{ key: 'hdmi', group: 'Разъёмы', label: 'HDMI', icon: 'hdmi' }]
	};
	return filled({
		deviceType: 'Ноутбук',
		brand: 'Lenovo',
		model: 'X550',
		checklist: {
			template: { ...source, outline: 'tablet' },
			results: [],
			photos: [],
			note: 'Осмотр'
		},
		templateChange: { source, enabled: true }
	});
}

it.each(['deviceType', 'brand', 'model'] as const)(
	'замена заполненного поля %s снимает согласие, в том числе после перезапуска',
	(field) => {
		const draft = configuredDraft();
		const before = { ...draft };
		draft[field] += 'A';
		checkTemplateDevice(draft, before);
		const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
		expect(restored.templateChange).toMatchObject({ enabled: false, deviceChanged: true });
		prepareTemplatePublication(restored, true);
		expect(toNewOrder(restored, null).checklist).not.toHaveProperty('published_template_id');
	}
);

it('дополнение пустой модели с нормализацией остальных полей разрешает публикацию с неизменным ключом после потери ответа', () => {
	const draft = configuredDraft();
	checkTemplateDevice(draft, { deviceType: 'ноутбук ', brand: ' LENOVO ', model: '' });
	prepareTemplatePublication(draft, true);
	const first = toNewOrder(draft, null);
	expect(first.checklist?.published_template_id).toMatch(UUID);
	expect(first.checklist?.published_template_id).not.toBe(draft.key);
	expect(first.checklist?.template.id).toBe('laptop');
	draft.attempt = attemptOf(draft);
	const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
	prepareTemplatePublication(restored, true);
	expect(toNewOrder(restored, null)).toEqual(first);
	expect(acceptedAnswer(restored, replay)).toBe('close');
});

it('не отправляет старую привязку без права записи или при обновлении формы единственной модели', () => {
	const draft = configuredDraft();
	prepareTemplatePublication(draft, true);
	expect(toNewOrder(draft, null).checklist?.published_template_id).toMatch(UUID);
	prepareTemplatePublication(draft, false);
	expect(toNewOrder(draft, null).checklist).not.toHaveProperty('published_template_id');
	draft.templateChange!.source.device = { device_type: 'Ноутбук', brand: 'Lenovo', model: 'X550' };
	prepareTemplatePublication(draft, true);
	expect(toNewOrder(draft, null).checklist).not.toHaveProperty('published_template_id');
	draft.templateChange!.source.other_devices = [
		{ device_type: 'Ноутбук', brand: 'Lenovo', model: 'X560' }
	];
	prepareTemplatePublication(draft, true);
	expect(toNewOrder(draft, null).checklist?.published_template_id).toMatch(UUID);
});

it('восстанавливает выбор сохранения шаблона только с его чек-листом, не передаёт его в заказ', () => {
	const item = { key: 'hdmi', label: 'HDMI', group: 'Разъёмы', icon: 'hdmi' };
	const source = { id: 'laptop', name: 'Ноутбук', items: [item] };
	const template = { ...source, items: [{ ...item, label: 'HDMI · справа' }] };
	const draft = filled({
		checklist: { template, results: [], photos: [], note: '' },
		templateChange: { source, enabled: false }
	});
	const restore = (value: unknown) => parseDraft(JSON.stringify(value), SETTINGS, STATUS_LIST);
	const restored = restore(draft);
	expect(restored.templateChange).toEqual({ source, enabled: false });
	expect(toNewOrder(restored, null)).not.toHaveProperty('templateChange');
	expect(restore({ ...draft, checklist: null }).templateChange).toBeNull();
	expect(restore({ ...draft, key: '!' }).templateChange).toBeNull();
	expect(
		restore({ ...draft, templateChange: { source: {}, enabled: true } }).templateChange
	).toBeNull();
});

describe('повторный приём того же аппарата', () => {
	it('помнит явный выбор чужой гарантии только для того же клиента, аппарата и заказа, без нового поля в запросе', () => {
		const d = filled({ clientId: 7 });
		applyDevice(d, device());
		d.device = { ...d.device!, warranty: true, related_order_id: 16, related_version: 4 };
		const request = toNewOrder(d, null);
		d.confirmedSource = { clientId: 7, deviceId: device().id, orderId: 16 };
		const restore = (fields: object) =>
			parseDraft(JSON.stringify({ ...d, ...fields }), SETTINGS, STATUS_LIST);
		const restored = restore({});
		expect(restored.confirmedSource).toEqual(d.confirmedSource);
		expect(toNewOrder(restored, null)).toEqual(request);
		expect(restore({ clientId: 8 }).confirmedSource).toBeNull();
		expect(
			restore({ device: { ...d.device, device_id: '0'.repeat(32) } }).confirmedSource
		).toBeNull();
		expect(restore({ device: { ...d.device, related_order_id: 15 } }).confirmedSource).toBeNull();
		expect(restore({ device: { ...d.device, warranty: false } }).confirmedSource).toBeNull();
		expect(restore({ confirmedSource: true }).confirmedSource).toBeNull();
		unlinkDevice(restored);
		expect(restored.confirmedSource).toBeNull();
		applyDevice(d, device());
		expect(d.confirmedSource).toBeNull();
	});

	it('повтор после обрыва ответа и восстановления гарантии сохраняет ключ и снимок принятого заказа', () => {
		const d = filled({ clientId: 7 });
		applyDevice(d, device());
		d.device!.warranty = true;
		d.device!.related_order_id = 16;
		d.device!.related_version = 4;
		d.attempt = attemptOf(d);
		const restored = parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST);
		expect(toNewOrder(restored, null).request_key).toBe(d.key);
		expect(acceptedAnswer(restored, replayOf(d))).toBe('close');
		restored.device!.related_version = 5;
		expect(acceptedAnswer(restored, replayOf(d))).toBe('keep');
	});

	it('передаёт тип номера в повтор и гарантию, снимает выбор при переходе к старому аппарату', () => {
		const card = device({ serial: '00123000', serial_kind: 'sn' });
		const d = withPrefill(empty(), { clientId: 15, device: card }, SETTINGS, STATUS_LIST);
		expect(d.serialKind).toBe('sn');
		d.device = { ...d.device!, related_order_id: 18, related_version: 2, warranty: true };
		const restored = parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST);
		expect(toNewOrder(restored, null, false, true)).toMatchObject({
			serial: card.serial,
			serial_kind: 'sn',
			device: { warranty: true }
		});
		applyDevice(d, device({ serial_kind: undefined }));
		expect(d.serialKind).toBeNull();
	});

	it('в новый заказ переходят только аппарат и клиент, связь сохраняется при перезагрузке', () => {
		const card = {
			...device(),
			device_password: 'Секрет',
			internal_comment: 'Личное',
			work_done: 'Дисплей',
			prepayment: 500000
		};
		const d = withPrefill(empty(), { clientId: 15, device: card }, SETTINGS, STATUS_LIST);
		const request = toNewOrder(d, null);
		expect(request.device?.device_id).toBe(card.id);
		expect(request).toMatchObject({
			device_type: card.device_type,
			brand: card.brand,
			model: card.model,
			color: card.color,
			serial: card.serial,
			device_password: '',
			internal_comment: '',
			malfunction: '',
			prepayment: 0,
			client: { existing: 15 }
		});
		expect(d.checklist).toBeNull();
		expect(d.deviceAnchor).toBe(18);
		expect(toNewOrder(parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST), null)).toEqual(request);
		expect(toNewOrder({ ...empty(), clientId: 15 }, null).device).toBeUndefined();
	});
	it('повтор дефекта и гарантия ссылаются на конкретную версию заказа', () => {
		const d = filled({ clientId: 3 });
		applyDevice(d, device({ open_order_id: 42 }));
		expect(d.openDeviceOrder).toBe(42);
		expect(d.device?.confirm_open).toBe(false);
		d.device = { ...d.device!, related_order_id: 12, related_version: 5, confirm_open: true };
		const restored = parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST);
		expect(toNewOrder(restored, null).device).toMatchObject({
			warranty: false,
			related_order_id: 12,
			related_version: 5
		});
		restored.device!.warranty = true;
		const request = toNewOrder(restored, null);
		expect(request.device).toMatchObject({
			warranty: true,
			related_order_id: 12,
			confirm_open: true
		});
		expect(request.warranty).toBe('');
		expect(request.status_id).toBeNull();
		unlinkDevice(restored);
		expect(toNewOrder(restored, null).device).toBeUndefined();
		expect(restored.model).toBe('Модель А');
		expect(restored.openDeviceOrder).toBeNull();
	});
	it('оставляет непустой черновик с другим заказом и игнорирует повреждённую связь', () => {
		for (const draft of [
			filled({ clientId: 20, password: 'Черновик' }),
			filled({ clientId: 15 }),
			filled({ clientId: null })
		]) {
			expect(withPrefill(draft, { clientId: 15, device: device() }, SETTINGS, STATUS_LIST)).toEqual(
				draft
			);
		}
		const broken = parseDraft(
			JSON.stringify({ ...empty(), deviceAnchor: 9, device: { device_id: 'bad' } }),
			SETTINGS,
			STATUS_LIST
		);
		expect(broken.device).toBeNull();
	});
	it('сохраняет незаконченный выбор исходного ремонта при перезапуске и очищает при отвязке', () => {
		const draft = filled({ clientId: 15 });
		applyDevice(draft, device());
		draft.device!.warranty = true;
		draft.needsSource = true;
		const restored = parseDraft(JSON.stringify(draft), SETTINGS, STATUS_LIST);
		expect(restored.device?.warranty).toBe(true);
		expect(restored.needsSource).toBe(true);
		unlinkDevice(restored);
		expect(restored.needsSource).toBe(false);
	});
	it('рабочий статус проверки гарантии нельзя выставить без основания', () => {
		const statuses = [...STATUS_LIST, { ...STATUS_LIST[0]!, id: 57, warranty_intake: true }];
		expect(intakeStatuses(statuses).some((s) => s.id === 57)).toBe(false);
	});
});

it('сохраняет выбор страны, недописанный международный номер и повтор после смены настроек', () => {
	const row = phoneDraft({ selected: 'RU', text: '+1 202 555-0143' }, 'рабочий');
	const d = filled({ phones: [row] });
	const sent = { ...d, attempt: attemptOf(d) };
	const restored = parseDraft(
		JSON.stringify(sent),
		{ ...SETTINGS, phone_country: 'BY' },
		STATUS_LIST
	);
	expect(restored.phones).toEqual([row]);
	expect(attemptOf(restored)).toBe(sent.attempt);
	expect(
		startsAnotherOrder(restored, {
			id: 5,
			full_name: '',
			phones: [{ phone: '12025550143', country: 'US', note: '' }]
		})
	).toBe(false);
	expect(
		startsAnotherOrder(restored, {
			id: 6,
			full_name: '',
			phones: [{ phone: '12025550143', country: 'none', note: '' }]
		})
	).toBe(true);
	const entry = { selected: 'BY', manual: true, text: '+1' };
	const unfinished = filled({ phones: [phoneDraft(entry, '')] });
	expect(parseDraft(JSON.stringify(unfinished), SETTINGS, STATUS_LIST).phones[0]?.entry).toEqual(
		entry
	);
	expect(phoneIssue(unfinished, 'RU')?.index).toBe(0);
	expect(phoneIssue(restored, undefined)?.message).toContain('обновите сервер');
	expect(phoneIssue(restored, 'none')).toBeUndefined();
});

it('не отправляет ошибочный номер даже при заполненном ФИО, не меняет старые номера', () => {
	for (const text of ['+', '+999', '+120255', '890000000', '9000000000000']) {
		const d = filled({
			fullName: 'Мария',
			phones: [{ phone: '', note: '' }, phoneDraft({ selected: 'RU', text }, '')]
		});
		expect(phoneIssue(d, 'RU')?.index).toBe(1);
		expect(phoneIssue({ ...d, clientId: 17 }, 'RU')).toBeUndefined();
	}
	const local = filled({ phones: [phoneDraft({ selected: 'RU', text: '812345' }, '')] });
	expect(toNewOrder(local, null).client).toMatchObject({
		new: { phones: [{ phone: '812345', country: 'none' }] }
	});
	const old = filled({ phones: [{ phone: '123456789', note: 'старый' }] });
	expect(phoneIssue(old, 'RU')).toBeUndefined();
	expect(parseDraft(JSON.stringify(old), SETTINGS, STATUS_LIST).phones).toEqual(old.phones);
});

it('не отправляет прежний номер после неоднозначной вставки, даже после перезапуска', () => {
	const old = phoneDraft({ selected: 'RU', text: '9000000000' }, '');
	const d = filled({ phones: [{ ...old, rejectedPaste: true }] });
	const restored = parseDraft(JSON.stringify(d), SETTINGS, STATUS_LIST);
	expect(phoneIssue(restored, 'RU')?.message).toContain('Введите один номер');
	restored.phones[0] = old;
	expect(phoneIssue(restored, 'RU')).toBeUndefined();
});
