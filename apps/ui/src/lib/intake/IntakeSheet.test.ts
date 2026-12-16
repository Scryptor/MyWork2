import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { ServerInfo } from '$api/ServerInfo';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import { app } from '#lib/app/context.svelte.js';
import { client, order, STATUSES, user } from '#lib/app/fixtures.test-helper.js';
import { isMac } from '#lib/design/hotkeys.svelte.js';
import { printSettings, DEFAULT_PRINT_SETTINGS } from '#lib/print/settings.svelte.js';
import { INTAKE_DRAFT_KEY } from './draft.js';
import { intake } from './intake.svelte.js';
import IntakeSheet from './IntakeSheet.svelte';

vi.mock('$app/navigation', () => ({ afterNavigate: vi.fn() }));
vi.mock('$app/state', () => ({ navigating: { to: null } }));

afterEach(() => {
	intake.reset();
	printSettings.set(DEFAULT_PRINT_SETTINGS);
	localStorage.removeItem(INTAKE_DRAFT_KEY);
	vi.unstubAllGlobals();
});

async function openIntake(
	editable = true,
	ready = false,
	showPartner = true,
	partnerOrderNumber?: string
) {
	serverClock.sync('2026-12-15T09:23:00', 'Europe/Moscow');
	app.set({
		server: {} as ServerInfo,
		me: user({
			permissions: editable
				? ['orders_create', 'cash', 'order_dates_edit']
				: ['orders_create', 'cash']
		}),
		statuses: STATUSES,
		points: [],
		settings: {
			timezone: 'Europe/Moscow',
			default_warranty: '',
			show_partner_order_number: showPartner,
			default_master_user_id: null
		} as AppSettings
	});
	vi.stubGlobal('fetch', async () => Response.json([]));
	localStorage.setItem(
		INTAKE_DRAFT_KEY,
		JSON.stringify({
			...(ready ? { fullName: 'Петров', deviceType: 'Телефон', malfunction: 'Нет звука' } : {}),
			partnerOrderNumber,
			receivedAt: '2026-12-14T19:50:00',
			prepayment: 50000,
			paymentTime: '19:50',
			paymentTimeEdited: false
		})
	);
	render(IntakeSheet, {}, { wrapper: Tooltip.Provider });
	intake.open();
	return screen.findByRole('textbox', { name: 'Время оплаты' });
}

const edit = { name: 'Изменить дату и время приёма' };
const partner = { name: 'Номер заказа партнёра' };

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
