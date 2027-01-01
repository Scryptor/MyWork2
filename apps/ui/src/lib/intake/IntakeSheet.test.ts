import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { DeviceHistory } from '$api/DeviceHistory';
import type { NewOrder } from '$api/NewOrder';
import type { ServerInfo } from '$api/ServerInfo';
import * as devices from '#lib/api/devices.js';
import { mockIPC } from '@tauri-apps/api/mocks';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import type { LabelPrinter } from '$api/LabelPrinter';
import * as labelApi from '#lib/api/labels.js';
import * as printing from '#lib/print/print.svelte.js';
import { rememberRoute } from '#lib/labels/routing.svelte.js';
import * as orders from '#lib/api/orders.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { setToken, clearToken } from '#lib/api/session.js';
import { app } from '#lib/app/context.svelte.js';
import { client, device, order, STATUSES, user } from '#lib/app/fixtures.test-helper.js';
import { isMac } from '#lib/design/hotkeys.svelte.js';
import { phoneDraft } from '#lib/format/phone-entry.js';
import { printSettings, DEFAULT_PRINT_SETTINGS } from '#lib/print/settings.svelte.js';
import { INTAKE_DRAFT_KEY, newDraftKey } from './draft.js';
import { intake } from './intake.svelte.js';
import IntakeSheet from './IntakeSheet.svelte';

vi.mock('$app/navigation', () => ({ afterNavigate: vi.fn() }));
vi.mock('$app/state', () => ({ navigating: { to: null } }));

afterEach(() => {
	vi.useRealTimers();
	intake.reset();
	printSettings.set(DEFAULT_PRINT_SETTINGS);
	localStorage.removeItem(INTAKE_DRAFT_KEY);
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

async function openIntake(
	editable = true,
	ready = false,
	showPartner = true,
	partnerOrderNumber?: string,
	fields: Record<string, unknown> = {},
	{
		thermal = false,
		serialKind = false,
		defaultMaster = null as number | null,
		assignMaster = false,
		strict = false,
		phoneCountry = undefined as string | undefined
	} = {}
) {
	serverClock.sync('2026-12-15T09:23:00', 'Europe/Moscow');
	app.set({
		server: { thermal_labels: thermal, serial_kind: serialKind } as ServerInfo,
		me: user({
			permissions: [
				'orders_create',
				...(thermal ? ['labels_print' as const] : []),
				...(fields.device ? ['orders_edit' as const] : []),
				'cash',
				...(editable ? ['order_dates_edit' as const] : []),
				...(assignMaster ? ['order_master_assign' as const] : [])
			]
		}),
		statuses: STATUSES,
		points: [],
		settings: {
			timezone: 'Europe/Moscow',
			default_warranty: '',
			intake_required_fields: strict,
			phone_country: phoneCountry,
			show_partner_order_number: showPartner,
			default_master_user_id: defaultMaster
		} as AppSettings
	});
	vi.stubGlobal('fetch', async (url: string) => {
		if (url === '/api/v1/settings') return Response.json({ phone_country: phoneCountry });
		if (url === '/api/v1/masters' && defaultMaster)
			return Response.json([
				{ id: 1, display_name: 'Антон', active: true },
				{ id: 2, display_name: 'Борис', active: true }
			]);
		if (url.startsWith('/api/v1/devices?')) return Response.json({ items: [], total: 0 });
		if (url === '/api/v1/clients/7') return Response.json(client(7));
		if (url.startsWith('/api/v1/orders?')) return Response.json({ items: [], total: 0 });
		return Response.json([]);
	});
	localStorage.setItem(
		INTAKE_DRAFT_KEY,
		JSON.stringify({
			...(ready ? { fullName: 'Петров', deviceType: 'Телефон', malfunction: 'Нет звука' } : {}),
			partnerOrderNumber,
			receivedAt: '2026-12-14T19:50:00',
			prepayment: 50000,
			paymentTime: '19:50',
			paymentTimeEdited: false,
			...fields
		})
	);
	render(IntakeSheet, {}, { wrapper: Tooltip.Provider });
	intake.open();
	if (fields.device) return screen.findByRole('textbox', { name: 'IMEI или серийный номер' });
	return screen.findByRole('textbox', { name: 'Время оплаты' });
}

const edit = { name: 'Изменить дату и время приёма' };
const partner = { name: 'Номер заказа партнёра' };

const serialInput = () => screen.getByRole('textbox', { name: 'IMEI или серийный номер' });
const imeiInfo = { name: 'Сведения по IMEI' };
const tacEndpoint = '/api/v1/devices/tac-lookup';

it('на сервере без поддержки стран номер из черновика оставляет подсказку контакта и ошибку', async () => {
	const phoneRow = phoneDraft({ selected: 'RU', text: '21234' }, '');
	await openIntake(true, false, true, undefined, { phones: [phoneRow] });
	const phone = screen.getByRole('combobox', { name: 'Телефон' });
	const name = screen.getByRole('combobox', { name: 'ФИО' });
	const summary = screen.getByRole('complementary', { name: 'Сводка' });
	expect(phone).toHaveAttribute('aria-invalid', 'true');
	expect(screen.getByText(/обновите сервер/)).toBeVisible();
	expect(name.closest('.mw-box')).toHaveClass('missing');
	expect(summary).toHaveTextContent('Телефон или ФИО');
	await fireEvent.input(name, { target: { value: 'Анна' } });
	expect(name.closest('.mw-box')).not.toHaveClass('missing');
	expect(summary).not.toHaveTextContent('Телефон или ФИО');
	expect(summary).toHaveTextContent('Проверьте номер телефона');
	expect(phone).toHaveAttribute('aria-invalid', 'true');
});

it('недописанный международный номер сохраняет подсказку контакта в полях и сводке', async () => {
	await openIntake(true, false, true, undefined, {}, { phoneCountry: 'RU' });
	const phone = screen.getByRole('combobox', { name: 'Телефон' });
	const name = screen.getByRole('combobox', { name: 'ФИО' });
	const summary = screen.getByRole('complementary', { name: 'Сводка' });
	await fireEvent.input(phone, { target: { value: '+37529' } });
	expect(phone.closest('.mw-box')).toHaveClass('missing');
	expect(name.closest('.mw-box')).toHaveClass('missing');
	expect(summary).toHaveTextContent('Телефон или ФИО');
	await fireEvent.input(name, { target: { value: 'Анна' } });
	expect(name.closest('.mw-box')).not.toHaveClass('missing');
	expect(summary).not.toHaveTextContent('Телефон или ФИО');
	expect(summary).toHaveTextContent('Проверьте номер телефона');
	await fireEvent.input(name, { target: { value: '' } });
	await fireEvent.input(phone, { target: { value: '+375290000000' } });
	expect(phone.closest('.mw-box')).not.toHaveClass('missing');
	expect(name.closest('.mw-box')).not.toHaveClass('missing');
	expect(summary).not.toHaveTextContent('Телефон или ФИО');
	expect(summary).not.toHaveTextContent('Проверьте номер телефона');
});

it.each([true, false])(
	'подсветка и подсказки следуют сводке, обязательность бренда и модели — %s',
	async (strict) => {
		await openIntake(true, false, true, undefined, {}, { strict });
		const type = screen.getByRole('combobox', { name: /^Тип устройства/ });
		const brand = screen.getByRole('combobox', { name: /^Бренд/ });
		const model = screen.getByRole('combobox', { name: /^Модель/ });
		const fault = screen.getByRole('textbox', { name: /^Неисправность/ });
		const name = screen.getByRole('combobox', { name: 'ФИО' });
		expect(fault).toHaveAttribute('placeholder', 'Что случилось с устройством?');
		expect(fault).toHaveValue('');
		expect(type).toHaveAttribute('placeholder', 'Укажите тип устройства');
		for (const [field, hint] of [
			[brand, 'Укажите бренд'],
			[model, 'Укажите модель']
		] as const) {
			if (strict) expect(field).toHaveAttribute('placeholder', hint);
			else expect(field).not.toHaveAttribute('placeholder', hint);
			expect(field).toHaveValue('');
		}
		for (const input of [name, type, fault, brand, model, serialInput()]) {
			const required =
				[name, type, fault].includes(input) || (strict && [brand, model].includes(input));
			expect(input.closest('.mw-box')?.classList.contains('missing')).toBe(required);
			expect(input).not.toHaveAttribute('aria-invalid');
		}
		for (const input of [name, type, brand, model, fault]) {
			await fireEvent.input(input, { target: { value: 'Тест' } });
			expect(input.closest('.mw-box')).not.toHaveClass('missing');
		}
		await fireEvent.input(fault, { target: { value: '  ' } });
		expect(fault.closest('.mw-box')).toHaveClass('missing');
		for (const field of [type, brand, model])
			await fireEvent.input(field, { target: { value: '' } });
		await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
		expect(fault).toHaveAttribute('aria-invalid', 'true');
		expect(screen.getByText('Опишите неисправность')).toBeVisible();
		// После проверки требование уже написано под полем.
		for (const field of strict ? [type, brand, model] : [type]) {
			expect(field).toHaveAttribute('aria-invalid', 'true');
			expect(field).not.toHaveAttribute('placeholder');
		}
	}
);

function sourceHistory(other_client: boolean): DeviceHistory {
	return {
		device: device(),
		note: '',
		serial_matches: [],
		visits: [
			{
				order_id: 16,
				version: 4,
				received_at: '2026-10-10T12:00:00',
				issued_at: '2026-10-14T10:00:00',
				status: 'Выдан',
				other_client,
				can_reference: true,
				warranty_until: null,
				warranty_state: null,
				related_order_id: null,
				details: null
			}
		]
	};
}

async function restoreSource(warranty: boolean, fields: Record<string, unknown> = {}) {
	const card = device();
	printSettings.set({ onIntake: { act: false } });
	return openIntake(true, true, true, undefined, {
		clientId: 7,
		prepayment: null,
		deviceAnchor: card.anchor_id,
		device: {
			device_id: card.id,
			device_version: card.version,
			confirm_open: false,
			related_order_id: 16,
			related_version: 4,
			warranty
		},
		...fields
	});
}

it.each([true, false])(
	'старый черновик не отправляет основание до ответа истории и при ошибке, гарантия — %s',
	async (warranty) => {
		const pending = Promise.withResolvers<DeviceHistory>();
		vi.spyOn(devices, 'deviceHistory')
			.mockReturnValueOnce(pending.promise)
			.mockResolvedValue(sourceHistory(true));
		const write = vi
			.spyOn(orders, 'createOrder')
			.mockResolvedValue({ order: order(7), replayed: false });
		const field = await restoreSource(warranty);
		await fireEvent.keyDown(field, { key: 'Enter', ctrlKey: !isMac(), metaKey: isMac() });
		await waitFor(() => expect(intake.submitting).toBe(false));
		expect(write).not.toHaveBeenCalled();
		expect(screen.getByText('Проверьте исходный заказ в истории устройства')).toBeVisible();
		pending.reject(new Error('Ошибка истории'));
		const retry = await screen.findByRole('button', { name: 'Повторить' });
		await fireEvent.click(screen.getByRole('button', { name: 'Ещё устройство' }));
		await waitFor(() => expect(intake.submitting).toBe(false));
		expect(write).not.toHaveBeenCalled();
		await fireEvent.click(retry);
		expect(await screen.findByRole('combobox', { name: /^Исходный заказ/ })).toHaveTextContent(
			'Выберите ремонт'
		);
		await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
		expect(write).not.toHaveBeenCalled();
	}
);

it.each([true, false])(
	'восстановленное основание можно отправить после подтверждения истории, чужая гарантия — %s',
	async (foreign) => {
		const pending = Promise.withResolvers<DeviceHistory>();
		vi.spyOn(devices, 'deviceHistory').mockReturnValue(pending.promise);
		await restoreSource(
			foreign,
			foreign ? { confirmedSource: { clientId: 7, deviceId: device().id, orderId: 16 } } : {}
		);
		await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
		expect(screen.getByText('Проверьте исходный заказ в истории устройства')).toBeVisible();
		pending.resolve(sourceHistory(foreign));
		await screen.findByRole('combobox', { name: /^Исходный заказ/ });
		expect(screen.queryByText('Проверьте исходный заказ в истории устройства')).toBeNull();
		const body = await submitIntake();
		expect(body.device).toMatchObject({
			warranty: foreign,
			related_order_id: 16,
			related_version: 4
		});
		expect(body).not.toHaveProperty('confirmedSource');
	}
);

it.each([true, false])(
	'предупреждение и подтверждение повтора после перезапуска, открытый заказ другого клиента — %s',
	async (foreign) => {
		const history = sourceHistory(false);
		history.device = device({ version: 3, open_order_id: 98 });
		history.visits.push({
			...history.visits[0]!,
			order_id: 98,
			other_client: foreign,
			status: 'Принят',
			issued_at: null,
			can_reference: false
		});
		vi.spyOn(devices, 'deviceHistory').mockResolvedValue(history);
		await restoreSource(false, { openDeviceOrder: 98 });
		const refresh = await screen.findByRole('button', { name: 'Обновить привязку' });
		const choice = screen.getByRole('region', { name: 'Выбранное устройство' });
		expect(choice).toHaveTextContent(/открыт/i);
		expect(choice.textContent?.includes('№ 98')).toBe(!foreign);
		await fireEvent.click(refresh);
		const check = screen.getByRole('checkbox', { name: /Создать ещё один заказ/ });
		expect(check).not.toBeChecked();
		expect(choice.textContent?.includes('№ 98')).toBe(!foreign);
		await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
		const warning = await screen.findByText(/Подтвердите новый приём/);
		expect(warning).toHaveTextContent(/открыт/i);
		expect(warning.textContent?.includes('№ 98')).toBe(!foreign);
		await fireEvent.click(check);
		expect(check).toBeChecked();
	}
);

it('после потери ответа и перезапуска возвращает уже созданную гарантию с тем же основанием и ключом', async () => {
	const old = sourceHistory(true);
	const current = { ...old, device: device({ version: 3, open_order_id: 19 }) };
	vi.spyOn(devices, 'deviceHistory').mockResolvedValueOnce(old).mockResolvedValue(current);
	const write = vi
		.spyOn(orders, 'createOrder')
		.mockRejectedValueOnce(new TypeError('Нет ответа'))
		.mockResolvedValue({
			order: order(19, { client_id: 7, received_at: '2026-12-14T19:50:00' }),
			replayed: true
		});
	await restoreSource(true, {
		key: newDraftKey(),
		confirmedSource: { clientId: 7, deviceId: device().id, orderId: 16 }
	});
	const accept = () => fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
	await screen.findByRole('combobox', { name: /^Исходный заказ/ });
	await accept();
	expect(await screen.findByRole('alert')).toHaveTextContent('второго заказа не будет');
	await fireEvent.click(screen.getByRole('button', { name: 'Закрыть' }));
	intake.open();
	expect(await screen.findByRole('combobox', { name: /^Исходный заказ/ })).toHaveTextContent(
		'Другой клиент · № 16'
	);
	await accept();
	await waitFor(() => expect(intake.isOpen).toBe(false));
	expect(write).toHaveBeenCalledTimes(2);
	expect(write.mock.calls[1]![0]).toEqual(write.mock.calls[0]![0]);
	expect(localStorage.getItem(INTAKE_DRAFT_KEY)).toBeNull();
});

async function submitIntake(): Promise<NewOrder> {
	const submitted = vi.fn<(body: NewOrder) => void>();
	vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
		if (url === '/api/v1/orders' && init?.method === 'POST') {
			submitted(JSON.parse(String(init.body)));
			return Response.json(order(7));
		}
		if (url.startsWith('/api/v1/devices?')) return Response.json({ items: [], total: 0 });
		return Response.json([]);
	});
	printSettings.set({ onIntake: { act: false } });
	await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
	await waitFor(() => expect(submitted).toHaveBeenCalledOnce());
	return submitted.mock.calls[0]![0];
}

it.each([
	{ defaultMaster: 1, assignMaster: false, shown: 'Антон', sent: 1 },
	{ defaultMaster: 2, assignMaster: false, shown: 'Не выбран', sent: null },
	{ defaultMaster: 2, assignMaster: true, shown: 'Борис', sent: 2 }
])(
	'подставляет допустимого мастера по умолчанию — $shown',
	async ({ defaultMaster, assignMaster, shown, sent }) => {
		await openIntake(true, true, true, undefined, {}, { defaultMaster, assignMaster });
		const field = screen.getByRole('combobox', { name: 'Мастер' });
		await waitFor(() => {
			expect(field).toBeEnabled();
			expect(field).toHaveTextContent(shown);
		});
		expect((await submitIntake()).master_user_id).toBe(sent);
	}
);

const samsung = {
	brand: 'Samsung',
	model: 'Galaxy A56 5G',
	manufacturer: 'Samsung Electronics',
	sources: [{ name: 'Optus', date: '2026-12-15' }]
};

// Время поиска перематываем только там, где не ждём автоматического открытия окна bits-ui.
function controlLookupTime() {
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'], shouldClearNativeTimers: true });
}

async function enterSerial(value: string) {
	await fireEvent.input(serialInput(), { target: { value } });
	await vi.advanceTimersByTimeAsync(300);
}

function lookupResponse(lookup: (init: RequestInit) => Response | Promise<Response>) {
	vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
		if (url === tacEndpoint) return lookup(init);
		if (url.startsWith('/api/v1/devices?')) return Response.json({ items: [], total: 0 });
		return Response.json([]);
	});
}

it.each([true, false])(
	'справка называет блоки поиска и объясняет доступные режимы номера, поддержка S/N — %s',
	async (serialKind) => {
		await openIntake(true, false, true, undefined, {}, { serialKind });
		await fireEvent.click(
			screen.getByRole('button', { name: 'Что такое «IMEI или серийный номер»' })
		);
		const help = await screen.findByRole('dialog', { name: 'IMEI или серийный номер' });
		expect(help).toHaveTextContent('Этот IMEI уже был');
		expect(help).toHaveTextContent('По первым восьми цифрам IMEI');
		expect(help).toHaveTextContent('С пятого знака');
		if (serialKind) {
			expect(help).toHaveTextContent('Для S/N программа не предлагает модель');
			expect(help).toHaveTextContent('Этот серийный номер уже был');
		} else {
			expect(help).not.toHaveTextContent('S/N');
			expect(help).not.toHaveTextContent('Этот серийный номер уже был');
		}
	}
);

it('S/N отменяет запрос по TAC и не даёт опоздавшей подсказке изменить форму', async () => {
	await openIntake(true, false, true, undefined, {}, { serialKind: true });
	controlLookupTime();
	const pending = Promise.withResolvers<Response>();
	const requests: RequestInit[] = [];
	lookupResponse((init) => {
		requests.push(init);
		return requests.length === 1 ? pending.promise : Response.json({ devices: [samsung] });
	});
	const sn = screen.getByRole('button', { name: 'S/N', pressed: false });
	const imei = screen.getByRole('button', { name: 'IMEI', pressed: false });
	await enterSerial('01124500');
	expect(requests).toHaveLength(1);
	await fireEvent.click(sn);
	expect(requests[0]?.signal?.aborted).toBe(true);
	expect(sn).toHaveAttribute('aria-pressed', 'true');
	expect(serialInput()).toHaveValue('01124500');
	pending.resolve(Response.json({ devices: [samsung] }));
	await enterSerial('350040840000007');
	expect(requests).toHaveLength(1);
	expect(screen.queryByRole('dialog', imeiInfo)).toBeNull();
	expect(screen.queryByRole('button', { name: 'Проверьте контрольную цифру IMEI' })).toBeNull();
	await fireEvent.click(imei);
	await vi.advanceTimersByTimeAsync(300);
	expect(sn).toHaveAttribute('aria-pressed', 'false');
	expect(imei).toHaveAttribute('aria-pressed', 'true');
	expect(screen.getByRole('button', { name: 'Проверьте контрольную цифру IMEI' })).toBeVisible();
	expect(requests).toHaveLength(2);
	await fireEvent.input(serialInput(), { target: { value: '' } });
	expect(imei).toHaveAttribute('aria-pressed', 'true');
	await fireEvent.click(imei);
	expect(imei).toHaveAttribute('aria-pressed', 'false');
});

it.each([false, true])(
	'отправляет тип номера из черновика только при поддержке сервером — %s',
	async (serialKind) => {
		await openIntake(
			true,
			true,
			true,
			undefined,
			{ serial: '000100', serialKind: 'sn' },
			{ serialKind }
		);
		expect(serialInput()).toHaveValue('000100');
		if (serialKind)
			expect(screen.getByRole('button', { name: 'S/N', pressed: true })).toBeVisible();
		else expect(screen.queryByRole('group', { name: 'Тип номера' })).toBeNull();
		const body = await submitIntake();
		expect(body.serial).toBe('000100');
		if (serialKind) expect(body.serial_kind).toBe('sn');
		else expect(body).not.toHaveProperty('serial_kind');
	}
);

it('дополняет пустое поле только по согласию и сверяет ручную правку без нового запроса', async () => {
	await openIntake();
	const lookup = vi.fn(() => Response.json({ devices: [samsung] }));
	lookupResponse(lookup);
	const brand = screen.getByRole('combobox', { name: /^Бренд/ });
	const model = screen.getByRole('combobox', { name: /^Модель/ });
	await fireEvent.input(brand, { target: { value: 'SAMSUNG' } });
	await fireEvent.input(serialInput(), { target: { value: '35004084' } });
	const card = await screen.findByRole('dialog', imeiInfo);
	expect(card).toHaveTextContent('15.12.2026');
	expect(model).toHaveValue('');
	await fireEvent.click(within(card).getByRole('button', { name: 'Заполнить' }));
	expect(brand).toHaveValue('SAMSUNG');
	expect(model).toHaveValue('Galaxy A56 5G');
	expect(screen.getByRole('button', { name: 'Данные совпадают с IMEI' })).toBeVisible();
	await fireEvent.input(model, { target: { value: 'Galaxy A56' } });
	await fireEvent.click(screen.getByRole('button', { name: 'Данные не совпадают с IMEI' }));
	await fireEvent.click(screen.getByRole('button', { name: 'Заменить по IMEI' }));
	expect(model).toHaveValue('Galaxy A56');
	await fireEvent.click(screen.getByRole('button', { name: 'Подтвердить замену' }));
	expect(model).toHaveValue('Galaxy A56 5G');
	await fireEvent.input(serialInput(), { target: { value: '350040840000007' } });
	expect(screen.queryByRole('button', { name: 'Данные совпадают с IMEI' })).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Проверьте контрольную цифру IMEI' }));
	expect(screen.getByRole('dialog', imeiInfo)).toHaveTextContent('контрольная цифра');
	expect(lookup).toHaveBeenCalledTimes(1);
});

it('игнорирует опоздавший ответ при смене TAC и убирает подсказку для серийного номера', async () => {
	await openIntake();
	const first = Promise.withResolvers<Response>();
	const requests: RequestInit[] = [];
	lookupResponse((init) => {
		requests.push(init);
		return requests.length === 1 ? first.promise : Response.json({ devices: [samsung] });
	});
	await fireEvent.input(serialInput(), { target: { value: '01124500' } });
	await waitFor(() => expect(requests).toHaveLength(1));
	await fireEvent.input(serialInput(), { target: { value: '350040840000006' } });
	const card = await screen.findByRole('dialog', imeiInfo);
	expect(requests[0]?.signal?.aborted).toBe(true);
	expect(JSON.parse(String(requests[1]?.body))).toEqual({ tac: '35004084' });
	first.resolve(Response.json({ devices: [] }));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(screen.getByRole('button', { name: 'Заполнить по IMEI' })).toHaveAttribute(
		'aria-expanded',
		'true'
	);
	expect(card).toBeInTheDocument();
	expect(card).toHaveTextContent('Samsung Galaxy A56 5G');
	await fireEvent.input(serialInput(), { target: { value: 'SN-35004084' } });
	expect(card).not.toBeInTheDocument();
});

it('закрытие отменяет поиск, а новый черновик с тем же TAC не получит старую модель', async () => {
	await openIntake();
	controlLookupTime();
	const pending = Promise.withResolvers<Response>();
	const requests: RequestInit[] = [];
	lookupResponse((init) => {
		requests.push(init);
		return requests.length === 1 ? pending.promise : Response.json({ devices: [samsung] });
	});
	await enterSerial('35004084');
	expect(requests).toHaveLength(1);
	await fireEvent.click(screen.getByRole('button', { name: 'Закрыть' }));
	await vi.advanceTimersByTimeAsync(0);
	expect(requests[0]?.signal?.aborted).toBe(true);
	localStorage.setItem(
		INTAKE_DRAFT_KEY,
		JSON.stringify({
			key: newDraftKey(),
			serial: '350040840000006',
			brand: samsung.brand,
			model: samsung.model
		})
	);
	intake.open();
	await tick();
	await vi.advanceTimersByTimeAsync(300);
	const mark = screen.getByRole('button', { name: 'Данные совпадают с IMEI' });
	expect(requests).toHaveLength(2);
	pending.resolve(Response.json({ devices: [{ ...samsung, model: 'Galaxy S24' }] }));
	await vi.advanceTimersByTimeAsync(0);
	expect(serialInput()).toHaveValue('350040840000006');
	expect(mark).toHaveAccessibleName('Данные совпадают с IMEI');
	await fireEvent.click(mark);
	expect(screen.getByRole('dialog', imeiInfo)).toHaveTextContent('Galaxy A56 5G');
});

it('когда сотрудник уже перешёл к другому полю, подсказка ждёт нажатия на значок', async () => {
	await openIntake();
	controlLookupTime();
	lookupResponse(() => Response.json({ devices: [samsung] }));
	const serial = serialInput();
	serial.focus();
	await fireEvent.input(serial, { target: { value: '35004084' } });
	const password = screen.getByLabelText('Пароль');
	password.focus();
	await vi.advanceTimersByTimeAsync(300);
	const mark = screen.getByRole('button', { name: 'Заполнить по IMEI' });
	expect(mark).toHaveAttribute('aria-expanded', 'false');
	expect(password).toHaveFocus();
	await fireEvent.click(mark);
	expect(screen.getByRole('dialog', imeiInfo)).toHaveTextContent('Galaxy A56 5G');
});

it('со старым сервером оставляет обычное поле и не повторяет неподдерживаемый запрос', async () => {
	await openIntake();
	controlLookupTime();
	const lookup = vi.fn(() => new Response(null, { status: 404 }));
	lookupResponse(lookup);
	await enterSerial('35004084');
	expect(lookup).toHaveBeenCalledTimes(1);
	await enterSerial('350168500000006');
	expect(lookup).toHaveBeenCalledTimes(1);
	expect(screen.queryByRole('button', { name: 'Не удалось проверить IMEI' })).toBeNull();
	expect(serialInput()).toHaveValue('350168500000006');
});

it('оставляет ручной приём при сетевом сбое, даёт повторить и отличает неизвестный код', async () => {
	await openIntake();
	controlLookupTime();
	let offline = true;
	lookupResponse(() => {
		if (offline) throw new Error('Сеть отключена');
		return Response.json({ devices: [] });
	});
	await enterSerial('123456780000002');
	await fireEvent.click(screen.getByRole('button', { name: 'Не удалось проверить IMEI' }));
	offline = false;
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	await vi.advanceTimersByTimeAsync(300);
	await fireEvent.click(screen.getByRole('button', { name: 'Модель по IMEI не найдена' }));
	expect(screen.getByRole('dialog', imeiInfo)).toHaveTextContent('вручную');
	expect(serialInput()).toHaveValue('123456780000002');
});

it('показывает пароль при вводе и группирует поля приёма без выбора срока гарантии', async () => {
	await openIntake();
	const password = screen.getByLabelText('Пароль');
	await fireEvent.input(password, { target: { value: '00аБ' } });
	expect(password).toHaveAttribute('type', 'text');
	expect(password).toHaveAttribute('autocomplete', 'off');
	expect(password).toHaveAttribute('autocapitalize', 'off');
	expect(password).toHaveAttribute('autocorrect', 'off');
	expect(password).toHaveAttribute('spellcheck', 'false');
	expect(password).toHaveValue('00аБ');
	expect(screen.queryByRole('button', { name: 'Показать пароль' })).toBeNull();
	expect(screen.queryByRole('combobox', { name: 'Гарантия' })).toBeNull();
	for (const name of [
		'Клиент',
		'Устройство',
		'Ремонт',
		'Фото устройства',
		'Деньги',
		'Для сервиса'
	]) {
		expect(screen.getByRole('region', { name })).toBeVisible();
	}
});

it('поле номера партнёра раскрывается с пояснением и восстанавливается из черновика', async () => {
	await openIntake();
	expect(screen.queryByRole('textbox', partner)).toBeNull();
	expect(screen.queryByText(/Если это обычный заказ/)).toBeNull();
	await fireEvent.click(screen.getByRole('button', partner));
	const input = screen.getByRole('textbox', partner);
	await waitFor(() => expect(input).toHaveFocus());
	expect(input).toHaveAccessibleDescription(
		'Укажите номер из другого сервиса для быстрого поиска. Если это обычный заказ, оставьте поле пустым.'
	);
	await fireEvent.click(screen.getByRole('button', { name: 'Свернуть поле номера партнёра' }));
	expect(screen.queryByRole('textbox', partner)).toBeNull();
	await fireEvent.click(screen.getByRole('button', partner));
	await fireEvent.input(screen.getByRole('textbox', partner), { target: { value: 'СЦ-007/26' } });
	expect(screen.queryByRole('button', { name: 'Свернуть поле номера партнёра' })).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Закрыть' }));
	intake.open();
	expect(await screen.findByRole('textbox', partner)).toHaveValue('СЦ-007/26');
});

it('«Ещё устройство» начинает приём с тем же клиентом без номера предыдущего аппарата', async () => {
	await openIntake(true, true);
	const submitted = vi.fn();
	vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
		if (url === '/api/v1/orders' && init?.method === 'POST') {
			submitted(JSON.parse(String(init.body)));
			return Response.json(order(7, { partner_order_number: '001220' }));
		}
		if (url === '/api/v1/clients/1007')
			return Response.json(client(1007, { full_name: 'СЦ Орбита' }));
		if (url.startsWith('/api/v1/orders?')) return Response.json({ items: [], total: 0 });
		return Response.json([]);
	});
	await fireEvent.click(screen.getByRole('button', partner));
	await fireEvent.input(screen.getByRole('textbox', partner), { target: { value: '001220' } });
	printSettings.set({ onIntake: { act: false } });
	await fireEvent.click(screen.getByRole('button', { name: 'Ещё устройство' }));
	await waitFor(() =>
		expect(submitted).toHaveBeenCalledWith(
			expect.objectContaining({ partner_order_number: '001220' })
		)
	);
	expect(await screen.findByText('СЦ Орбита')).toBeVisible();
	await fireEvent.click(await screen.findByRole('button', partner));
	expect(screen.getByRole('textbox', partner)).toHaveValue('');
});

it('при скрытом поле показывает сохранённый в черновике номер обычным текстом', async () => {
	await openIntake(true, false, false, 'СЦ-007/26');
	expect(screen.getByText('Заказ партнёра № СЦ-007/26')).toBeVisible();
	expect(screen.queryByRole('button', partner)).toBeNull();
	expect(screen.queryByRole('textbox', partner)).toBeNull();
});

it('скрывает и кнопку, и ввод номера партнёра по настройке', async () => {
	await openIntake(true, false, false);
	expect(screen.queryByRole('button', partner)).toBeNull();
	expect(screen.queryByRole('textbox', partner)).toBeNull();
});

it('вставка снимка при выборе даты не добавляет фото в черновик', async () => {
	await openIntake();
	await fireEvent.click(screen.getByRole('button', edit));
	const time = screen.getByRole('textbox', { name: 'Часы' });
	const paste = new Event('paste', { bubbles: true, cancelable: true });
	Object.defineProperty(paste, 'clipboardData', {
		value: { types: ['Files'], files: [new File(['image'], 'фото.png', { type: 'image/png' })] }
	});
	time.dispatchEvent(paste);
	expect(paste.defaultPrevented).toBe(false);
	await fireEvent.keyDown(time, { key: 'Escape' });
	expect(screen.getByRole('button', { name: 'Выбрать файлы' })).toBeEnabled();
	expect(screen.getByText('0 из 10')).toBeVisible();
});

it.each([
	{ failure: 'нет связи', replayed: true },
	{ failure: 'нет связи', replayed: false },
	{ failure: 'обрыв при чтении ответа', replayed: true },
	{ failure: 'неполный ответ', replayed: true },
	{ failure: 'ошибка прокси', replayed: true }
])(
	'$failure и правка времени при повторном приёме, заказ уже был создан — $replayed',
	async ({ failure, replayed }) => {
		await openIntake(true, true);
		let first = true;
		vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
			if (url !== '/api/v1/orders' || init?.method !== 'POST') return Response.json([]);
			if (first) {
				first = false;
				if (failure === 'неполный ответ') return new Response('{"id":');
				if (failure === 'ошибка прокси') return new Response('Bad Gateway', { status: 502 });
				if (failure === 'обрыв при чтении ответа') {
					const response = Response.json(order(7));
					vi.spyOn(response, 'text').mockRejectedValue(new TypeError('Нет связи'));
					return response;
				}
				throw new TypeError('Нет связи');
			}
			const received_at = replayed ? '2026-12-14T19:50:00' : '2026-12-14T19:51:00';
			return Response.json(order(7, { received_at }), {
				headers: replayed ? { 'X-MW-Replayed': '1' } : {}
			});
		});
		const accept = screen.getByRole('button', { name: /^Принять/ });
		printSettings.set({ onIntake: { act: false } });
		await fireEvent.click(accept);
		const alert = await screen.findByRole('alert');
		expect(alert).toHaveTextContent('второго заказа не будет');
		if (failure === 'нет связи') expect(alert).toHaveTextContent('нет связи с сервером');
		expect(screen.queryByText(/^Пока неясно, принят ли заказ/)).toBeVisible();
		const trigger = screen.getByRole('button', edit);
		await fireEvent.click(trigger);
		await fireEvent.click(screen.getByRole('button', { name: 'Увеличить минуты' }));
		await fireEvent.click(screen.getByRole('button', { name: 'Применить' }));
		await fireEvent.click(accept);
		if (replayed) {
			expect(await screen.findByText(/Изменения после первой попытки/)).toBeVisible();
			expect(trigger).toHaveTextContent('14.12.2026 19:51');
		} else {
			await waitFor(() => expect(intake.isOpen).toBe(false));
			expect(localStorage.getItem(INTAKE_DRAFT_KEY)).toBeNull();
		}
	}
);

it('после двух обрывов возврат к первой дате не скрывает несовпадение с принятым заказом', async () => {
	await openIntake(true, true);
	let attempts = 0;
	vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
		if (url !== '/api/v1/orders' || init?.method !== 'POST') return Response.json([]);
		if (++attempts <= 2) throw new TypeError('Нет связи');
		return Response.json(order(7, { received_at: '2026-12-14T19:51:00' }), {
			headers: { 'X-MW-Replayed': '1' }
		});
	});
	const accept = screen.getByRole('button', { name: /^Принять/ });
	const trigger = screen.getByRole('button', edit);
	for (const minute of ['51', '50']) {
		await fireEvent.click(accept);
		expect(await screen.findByRole('alert')).toHaveTextContent('нет связи с сервером');
		await fireEvent.click(trigger);
		await fireEvent.input(screen.getByRole('textbox', { name: 'Минуты' }), {
			target: { value: minute }
		});
		await fireEvent.click(screen.getByRole('button', { name: 'Применить' }));
	}
	await fireEvent.click(accept);
	await waitFor(() => expect(intake.submitting).toBe(false));
	expect(screen.queryByText(/Изменения после первой попытки/)).toBeVisible();
	expect(trigger).toHaveTextContent('14.12.2026 19:50');
});

it('после снятия права возвращает автоматический режим и время предоплаты', async () => {
	const time = await openIntake(false);
	expect(screen.queryByRole('button', edit)).toBeNull();
	expect(time).toHaveValue('09:23');
});

it('отменяет только правку даты по Escape, возвращает автоматическое время по «Сейчас»', async () => {
	const time = await openIntake();
	const trigger = screen.getByRole('button', edit);
	expect(trigger).toHaveTextContent('14.12.2026 19:50');
	expect(trigger).toHaveAttribute('aria-expanded', 'false');
	await fireEvent.click(trigger);
	await fireEvent.click(screen.getByRole('button', { name: 'Сегодня' }));
	await fireEvent.keyDown(screen.getByRole('textbox', { name: 'Часы' }), { key: 'Escape' });
	expect(trigger).toHaveAttribute('aria-expanded', 'false');
	expect(trigger).toHaveFocus();
	expect(time).toHaveValue('19:50');
	await fireEvent.click(trigger);
	await fireEvent.click(screen.getByRole('button', { name: 'Вернуть автоматическое время' }));
	expect(trigger).toHaveTextContent('Сейчас');
	expect(time).toHaveValue('09:23');
});

it('пока вводят дату, Enter и его автоповтор не отправляют форму заказа', async () => {
	const time = await openIntake();
	const trigger = screen.getByRole('button', edit);
	await fireEvent.click(trigger);
	const minutes = screen.getByRole('textbox', { name: 'Минуты' });
	await fireEvent.input(minutes, { target: { value: '60' } });
	await fireEvent.keyDown(minutes, { key: 'Enter' });
	expect(screen.getByRole('button', { name: 'Применить' })).toBeDisabled();
	await fireEvent.input(minutes, { target: { value: '51' } });
	const confirm = { key: 'Enter', ctrlKey: !isMac(), metaKey: isMac() };
	await fireEvent.keyDown(minutes, confirm);
	expect(trigger).toHaveTextContent('14.12.2026 19:51');
	expect(time).toHaveValue('19:51');
	await fireEvent.keyDown(trigger, { ...confirm, repeat: true });
	expect(screen.queryAllByText('Укажите телефон или ФИО')).toHaveLength(0);
	expect(trigger).toHaveFocus();
});

it('ручное время оплаты переживает возврат к черновику и подтверждение даты из поля', async () => {
	const time = await openIntake();
	expect(screen.getByRole('radio', { name: 'Наличные' })).toBeChecked();
	await fireEvent.input(time, { target: { value: '19:56' } });
	await fireEvent.click(screen.getByRole('button', { name: 'Закрыть' }));
	intake.open();
	const trigger = await screen.findByRole('button', edit);
	await fireEvent.click(trigger);
	const minutes = screen.getByRole('textbox', { name: 'Минуты' });
	await fireEvent.input(minutes, { target: { value: '48' } });
	await fireEvent.keyDown(minutes, { key: 'Enter' });
	expect(trigger).toHaveTextContent('14.12.2026 19:48');
	expect(screen.getByRole('textbox', { name: 'Время оплаты' })).toHaveValue('19:56');
});

it('в режиме «Сейчас» открывает выбор заново по часам мастерской после полуночи', async () => {
	await openIntake();
	const trigger = screen.getByRole('button', edit);
	await fireEvent.click(trigger);
	await fireEvent.click(screen.getByRole('button', { name: 'Вернуть автоматическое время' }));
	serverClock.sync('2026-12-16T00:02:00', 'Europe/Moscow');
	await fireEvent.click(trigger);
	expect(screen.getByRole('button', { name: /Выбрать день в календаре/ })).toHaveTextContent(
		'16.12.2026'
	);
	expect(screen.getByRole('textbox', { name: 'Часы' })).toHaveValue('00');
	expect(screen.getByRole('textbox', { name: 'Минуты' })).toHaveValue('02');
});

async function sendingDraft(holdPhoto = false) {
	const key = newDraftKey();
	await openIntake(true, true, true, undefined, { key });
	printSettings.set({ onIntake: { act: false } });
	const sent = vi.fn();
	const deleted: string[] = [];
	const answer = Promise.withResolvers<Response>();
	const photo = Promise.withResolvers<Response>();
	vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
		if (url === '/api/v1/orders' && init?.method === 'POST') {
			sent();
			return answer.promise;
		}
		if (url.includes('/attachments?') && init?.method === 'POST') return photo.promise;
		if (init?.method === 'DELETE') deleted.push(url);
		if (url === '/api/v1/clients/2000')
			return Response.json(client(2000, { full_name: 'Другой клиент' }));
		if (url.startsWith('/api/v1/orders?')) return Response.json({ items: [], total: 0 });
		return Response.json([]);
	});
	if (holdPhoto) {
		const input = document.querySelector<HTMLInputElement>('input[type=file]')!;
		await fireEvent.change(input, {
			target: { files: [new File(['image'], 'фото.png', { type: 'image/png' })] }
		});
	}
	await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
	if (holdPhoto) await screen.findByText('Загружаю фото…');
	else await waitFor(() => expect(sent).toHaveBeenCalledOnce());
	return {
		deleted,
		sent,
		path: '/api/v1/intake-drafts/' + key,
		uploaded: () => photo.resolve(Response.json({ id: 42, name: 'фото.png', kind: 'photo' })),
		async finish() {
			answer.resolve(Response.json(order(7)));
			await waitFor(() => expect(intake.submitting).toBe(false));
		}
	};
}

async function startAnotherIntake() {
	intake.close();
	await tick();
	intake.open({ clientId: 2000 });
	expect(await screen.findByText('Другой клиент')).toBeVisible();
	expect(screen.getByRole('textbox', { name: /^Неисправность/ })).toHaveValue('');
}

it('открытие приёма другого клиента во время отправки не удаляет фото отправляемого черновика', async () => {
	const draft = await sendingDraft();
	try {
		await startAnotherIntake();
		expect(draft.deleted).not.toContain(draft.path);
	} finally {
		await draft.finish();
	}
	expect(draft.deleted).not.toContain(draft.path);
});

it.each([false, true])(
	'«Отмена» во время загрузки фото относится только к открытому приёму, другой клиент — %s',
	async (another) => {
		const draft = await sendingDraft(true);
		try {
			if (another) await startAnotherIntake();
			await fireEvent.click(screen.getByRole('button', { name: 'Отмена' }));
		} finally {
			draft.uploaded();
			await draft.finish();
		}
		if (another) {
			expect(draft.sent).toHaveBeenCalledOnce();
			expect(draft.deleted).not.toContain(draft.path);
		} else {
			await waitFor(() => expect(draft.deleted).toEqual([draft.path]));
			expect(draft.sent).not.toHaveBeenCalled();
		}
	}
);

function removeInOtherTab(oldValue: string) {
	localStorage.removeItem(INTAKE_DRAFT_KEY);
	window.dispatchEvent(
		new StorageEvent('storage', { key: INTAKE_DRAFT_KEY, oldValue, newValue: null })
	);
}
const storedDraft = () => JSON.parse(localStorage.getItem(INTAKE_DRAFT_KEY) ?? '{}');

it('другая вкладка приняла заказ после записи наших правок, меняет ключ и оставляет текст и ответы без фото', async () => {
	const key = newDraftKey();
	const checklist = {
		template: {
			id: 'ports',
			name: 'Осмотр',
			items: [{ key: 'one', label: 'USB', group: 'Разъёмы', icon: 'usb' }]
		},
		results: [{ key: 'one', status: 'defect', note: 'Люфт' }],
		note: 'Без кабеля',
		photos: [{ attachment_id: 7, description: 'Порт', x: 0, y: 0, width: 1, height: 1 }],
		published_template_id: 'template'
	};
	await openIntake(true, true, true, undefined, { key, checklist });
	const first = localStorage.getItem(INTAKE_DRAFT_KEY)!;
	const field = screen.getByRole('textbox', { name: /^Неисправность/ });
	await fireEvent.input(field, { target: { value: 'Сломан порт' } });
	await waitFor(() => expect(storedDraft().malfunction).toBe('Сломан порт'));
	expect(storedDraft().savedAt).toEqual(expect.any(Number));
	const removed = vi.fn();
	vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
		if (init?.method === 'DELETE') removed(url);
		return Response.json([]);
	});
	removeInOtherTab(first);
	await tick();
	expect(field).toHaveValue('Сломан порт');
	expect(screen.getByRole('alert')).toHaveTextContent('Ваши правки остались здесь');
	await waitFor(() => expect(storedDraft().key).toBeTruthy());
	expect(storedDraft().key).not.toBe(key);
	expect(storedDraft().checklist).toMatchObject({
		results: checklist.results,
		note: checklist.note,
		photos: []
	});
	expect(storedDraft().checklist.published_template_id).toBeUndefined();
	expect(removed).not.toHaveBeenCalled();
});

it('другая вкладка закрывает неизменённую форму, даже если приняла более новый текст', async () => {
	await openIntake(true, true, true, undefined, { key: newDraftKey(), savedAt: 1 });
	expect(storedDraft().savedAt).toBe(1);
	removeInOtherTab(JSON.stringify({ ...storedDraft(), malfunction: 'Новее' }));
	await tick();
	expect(intake.isOpen).toBe(false);
	expect(localStorage.getItem(INTAKE_DRAFT_KEY)).toBeNull();
});

it('возврат к исходному значению до автосохранения не записывает промежуточный текст', async () => {
	await openIntake(true, true, true, undefined, { key: newDraftKey(), savedAt: 1 });
	const field = screen.getByRole('textbox', { name: /^Неисправность/ });
	await fireEvent.input(field, { target: { value: 'Лишний текст' } });
	await fireEvent.input(field, { target: { value: 'Нет звука' } });
	window.dispatchEvent(new Event('pagehide'));
	expect(storedDraft()).toMatchObject({ malfunction: 'Нет звука', savedAt: 1 });
});

it.each(['токен', 'попытка'])(
	'другая вкладка не меняет форму при особом состоянии — %s',
	async (kind) => {
		const key = newDraftKey();
		await openIntake(true, true, true, undefined, {
			key,
			attempt: kind === 'попытка' ? '{}' : null
		});
		try {
			if (kind === 'токен') setToken('next', false, 2);
			removeInOtherTab(JSON.stringify(storedDraft()));
			await tick();
			expect(intake.isOpen).toBe(true);
			expect(localStorage.getItem(INTAKE_DRAFT_KEY)).toBeNull();
		} finally {
			clearToken();
		}
	}
);

it.each([false, true])(
	'отмена передаёт соседней вкладке свою форму и сохраняет чужой черновик, другой ключ — %s',
	async (other) => {
		await openIntake(true, true, true, undefined, { key: newDraftKey() });
		const own = storedDraft();
		const another = { ...own, key: other ? newDraftKey() : own.key, malfunction: 'Чужая правка' };
		localStorage.setItem(INTAKE_DRAFT_KEY, JSON.stringify(another));
		const deleted: string[] = [];
		const original = Storage.prototype.removeItem;
		const spy = vi.spyOn(Storage.prototype, 'removeItem').mockImplementation(function (
			this: Storage,
			key
		) {
			if (key === INTAKE_DRAFT_KEY) deleted.push(storedDraft().malfunction);
			original.call(this, key);
		});
		try {
			await fireEvent.click(screen.getByRole('button', { name: 'Отмена' }));
			if (other) expect(storedDraft()).toEqual(another);
			else expect(deleted).toEqual(['Нет звука']);
		} finally {
			spy.mockRestore();
		}
	}
);
it.each([
	{ auto: true, replayed: false, sticker: true },
	{ auto: false, replayed: false, sticker: false },
	{ auto: true, replayed: true, sticker: false }
])(
	'термопринтер при приёме, согласие $auto, восстановление $replayed',
	async ({ auto, replayed, sticker }) => {
		const account = { scope: 'one', user: 1 };
		try {
			await openIntake(true, true, true, undefined, { key: newDraftKey() }, { thermal: true });
			mockIPC(() => []);
			vi.spyOn(labelApi, 'labelState').mockResolvedValue({ enabled: true, scope: account.scope });
			await app.refreshLabels();
			printSettings.set({ onIntake: { act: false, sticker: true }, labelCopies: 2 });
			const printer = { id: 3, version: 5, paired: true, online: true } as LabelPrinter;
			rememberRoute(account, printer, auto);
			await tick();
			const print = vi.spyOn(printing, 'printDocuments').mockResolvedValue();
			const answer = Promise.withResolvers<Response>();
			const sent = vi.fn();
			vi.stubGlobal('fetch', async (url: string, init?: RequestInit) => {
				if (url === '/api/v1/orders' && init?.method === 'POST') {
					sent();
					return answer.promise;
				}
				return Response.json([]);
			});
			await fireEvent.click(screen.getByRole('button', { name: /^Принять/ }));
			await waitFor(() => expect(sent).toHaveBeenCalledOnce());
			rememberRoute(account, { ...printer, id: 5 }, true);
			printSettings.set({ labelCopies: 4 });
			answer.resolve(
				Response.json(order(7), { headers: replayed ? { 'X-MW-Replayed': '1' } : {} })
			);
			await waitFor(() => expect(intake.submitting).toBe(false));
			await tick();
			if (replayed) expect(print).not.toHaveBeenCalled();
			else if (sticker)
				expect(print).toHaveBeenCalledWith(
					['sticker'],
					expect.objectContaining({ orderId: 7 }),
					expect.objectContaining({
						thermal: { ...account, id: 3, version: 5, automatic: true, copies: 2 }
					})
				);
			else expect(print.mock.calls.flatMap(([kinds]) => kinds)).not.toContain('sticker');
		} finally {
			rememberRoute(account, null, false);
			leaveDesktop();
		}
	}
);
