import { render, screen, fireEvent, waitFor, within } from '@testing-library/svelte';
import { SvelteMap } from 'svelte/reactivity';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { MasterRateHistory } from '$api/MasterRateHistory';
import { ApiError } from '#lib/api/client.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
import General from './MasterRatesHarness.test-helper.svelte';
import Page from './UsersPageHarness.test-helper.svelte';
vi.mock('#lib/api/users.js', () => ({
	listUsers: async () => [
		{
			id: 12,
			display_name: 'Олег',
			role_id: 1,
			login: '',
			active: false,
			is_master: true,
			has_password: false,
			can_sign_in: false,
			created_at: '2026-01-01T00:00:00',
			version: 7
		}
	],
	listRoles: async () => []
}));

const context = vi.hoisted(() => ({ me: { user_id: 1 }, can: vi.fn(), refreshCatalogs: vi.fn() }));
const settings = new SvelteMap<string, string>();
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		...context,
		get settings() {
			return {
				timezone: settings.get('timezone'),
				master_percent: Number(settings.get('percent'))
			};
		}
	}
}));
const api = vi.hoisted(() => ({ getMasterRates: vi.fn(), changeMasterRate: vi.fn() }));
vi.mock('#lib/api/master-rates.js', () => api);

const at = '2026-12-01T11:59:59';
const history: MasterRateHistory = {
	master_user_id: 12,
	version: 3,
	now: '2026-12-02T10:20:30',
	initial_percent: 35,
	general_percent: 38,
	current_percent: 40,
	effective_at: at,
	rates: [
		{ effective_at: at, percent: 40 },
		{ effective_at: '2027-01-01T00:00:00', percent: 50 }
	]
};
beforeEach(() => {
	vi.resetAllMocks();
	context.can.mockReturnValue(true);
	settings.set('timezone', 'Asia/Vladivostok');
	settings.set('percent', '50');
	serverClock.sync(history.now);
	api.getMasterRates.mockResolvedValue(history);
});

async function show() {
	render(Page);
	await fireEvent.click(await screen.findByRole('button', { name: 'Изменить: Олег' }));
}
const button = (name: string | RegExp) => screen.getByRole('button', { name });
async function openRates() {
	await show();
	await fireEvent.click(button('Оплата мастеру'));
	return within(await screen.findByRole('dialog', { name: 'Оплата мастеру' }));
}
it('без права настроек история недоступна даже при праве управления пользователями', async () => {
	context.can.mockImplementation((p: string) => p === 'users_manage');
	await show();
	expect(screen.queryByRole('button', { name: 'Оплата мастеру' })).toBeNull();
	expect(api.getMasterRates).not.toHaveBeenCalled();
});
it('у отключённого мастера можно отменить исправление и затем изменить точную секунду', async () => {
	const dialog = await openRates();
	expect(await dialog.findByText(/Сейчас · 40 %/)).toBeVisible();
	expect(dialog.getByText(/Общая ставка · 38 %/)).toBeVisible();
	expect(dialog.getByText(/Запланировано/)).toBeVisible();
	await fireEvent.click(button(/Изменить.*11:59:59/));
	const input = dialog.getByRole('textbox', { name: 'Процент' });
	await fireEvent.input(input, { target: { value: '45' } });
	await fireEvent.click(button('Сохранить ставку'));
	const alert = await screen.findByRole('alertdialog');
	expect(alert).toHaveTextContent(/отчёты.*пересчитаются/i);
	await fireEvent.click(within(alert).getByRole('button', { name: 'Отмена' }));
	expect(api.changeMasterRate).not.toHaveBeenCalled();
	expect(input).toHaveValue('45');
	api.changeMasterRate.mockResolvedValue({
		...history,
		current_percent: 45,
		version: 4,
		rates: [{ effective_at: at, percent: 45 }]
	});
	await fireEvent.click(button('Сохранить ставку'));
	await fireEvent.click(button('Подтвердить'));
	expect(await dialog.findByText(/Сейчас · 45 %/)).toBeVisible();
	expect(api.changeMasterRate).toHaveBeenCalledWith(12, {
		version: 3,
		effective_at: at,
		percent: 45,
		delete: false,
		confirm_past: true
	});
	await fireEvent.click(button(/Удалить.*11:59:59/));
	await fireEvent.click(
		within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Удалить' })
	);
	expect(api.changeMasterRate).toHaveBeenLastCalledWith(12, {
		version: 4,
		effective_at: at,
		percent: null,
		delete: true,
		confirm_past: true
	});
});
it('следит за общей ставкой при пустой личной истории, сохраняя личную версию', async () => {
	const due = '2027-01-01T00:00:00';
	const general = {
		...history,
		master_user_id: null,
		version: 18,
		current_percent: 50,
		general_percent: 50,
		rates: [{ effective_at: due, percent: 33 }]
	};
	let personal = { ...history, current_percent: 50, general_percent: 50, rates: [] };
	api.getMasterRates.mockImplementation(async (id?: number) =>
		id === undefined ? general : personal
	);
	const dialog = await openRates();
	expect(await dialog.findByText('Сейчас · 50 %')).toBeVisible();
	const input = dialog.getByRole('textbox', { name: 'Процент' });
	await fireEvent.input(input, { target: { value: '58' } });
	personal = { ...personal, now: due, current_percent: 33, general_percent: 33, effective_at: due };
	serverClock.sync(due);
	expect(await dialog.findByText('Сейчас · 33 %', {}, { timeout: 3000 })).toBeVisible();
	expect(input).toHaveValue('58');
	api.changeMasterRate.mockResolvedValue({ ...personal, current_percent: 58 });
	await fireEvent.click(button('Сохранить ставку'));
	expect(api.changeMasterRate).toHaveBeenCalledWith(
		12,
		expect.objectContaining({ version: 3, percent: 58 })
	);
});

it('при сбое чтения общей истории личная остаётся доступна', async () => {
	api.getMasterRates.mockImplementation(async (id?: number) => {
		if (id === undefined) throw new ApiError(503, 'network', 'Сбой сети', null);
		return history;
	});
	const dialog = await openRates();
	expect(await dialog.findByText('Сейчас · 40 %')).toBeVisible();
	expect(
		await dialog.findByText(/Не удалось проверить будущие изменения общей ставки/)
	).toBeVisible();
	expect(button(/Изменить.*11:59:59/)).toBeEnabled();
});

it.each([3, 4])(
	'смена зоны в личной истории учитывает версию %i и сохраняет черновик',
	async (version) => {
		const previous = { ...history, now: '2026-12-01T16:20:30' };
		serverClock.sync(previous.now, 'Asia/Vladivostok');
		api.getMasterRates.mockResolvedValue(previous);
		const dialog = await openRates();
		const input = await dialog.findByRole('textbox', { name: 'Процент' });
		await fireEvent.input(input, { target: { value: '58' } });
		const earlier = {
			...history,
			version,
			now: '2026-12-01T10:20:30',
			current_percent: 38,
			effective_at: null
		};
		api.getMasterRates.mockResolvedValue(earlier);
		serverClock.sync(earlier.now, 'Europe/Samara');
		settings.set('timezone', 'Europe/Samara');
		if (version === history.version) {
			expect(await dialog.findByText('Сейчас · 38 %')).toBeVisible();
			expect(button('Сохранить ставку')).toBeEnabled();
		} else {
			expect(await dialog.findByRole('alert')).toHaveTextContent(/ставк.*измен/i);
			expect(button('Сохранить ставку')).toBeDisabled();
		}
		expect(input).toHaveValue('58');
		expect(api.changeMasterRate).not.toHaveBeenCalled();
	}
);
it.each([3, 4])('при наступлении даты сверяет версию %i и сохраняет черновик', async (version) => {
	const dialog = await openRates();
	const input = await dialog.findByRole('textbox', { name: 'Процент' });
	await fireEvent.input(input, { target: { value: '19' } });
	const due = '2027-01-01T00:00:00';
	api.getMasterRates.mockResolvedValue({
		...history,
		version,
		now: due,
		current_percent: 50,
		effective_at: due
	});
	serverClock.sync(due);
	if (version === history.version) {
		expect(await dialog.findByText('Сейчас · 50 %', {}, { timeout: 3000 })).toBeVisible();
		expect(dialog.queryByText('Запланировано')).toBeNull();
		expect(button('Сохранить ставку')).toBeEnabled();
	} else {
		expect(await dialog.findByRole('alert', {}, { timeout: 3000 })).toHaveTextContent(
			/ставк.*измен/i
		);
		expect(button('Сохранить ставку')).toBeDisabled();
	}
	expect(input).toHaveValue('19');
	expect(api.changeMasterRate).not.toHaveBeenCalled();
});
it('при конфликте сохраняет черновик и ждёт явного обновления истории', async () => {
	api.changeMasterRate.mockRejectedValue(new ApiError(409, 'conflict', 'Конфликт', null));
	const dialog = await openRates();
	const input = await dialog.findByRole('textbox', { name: 'Процент' });
	await fireEvent.input(input, { target: { value: '101' } });
	expect(button('Сохранить ставку')).toBeDisabled();
	await fireEvent.input(input, { target: { value: '0' } });
	await fireEvent.click(button('Сохранить ставку'));
	expect(await dialog.findByRole('alert')).toHaveTextContent(/ставк.*измен/i);
	expect(input).toHaveValue('0');
	expect(button('Сохранить ставку')).toBeDisabled();
	api.getMasterRates.mockResolvedValue({ ...history, version: 4, current_percent: 47 });
	await fireEvent.click(button('Обновить историю'));
	expect(await dialog.findByText('Сейчас · 47 %')).toBeVisible();
	expect(api.changeMasterRate).toHaveBeenCalledOnce();
});

afterEach(() => {
	vi.useRealTimers();
});

function clockAt(instant: string) {
	vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] });
	vi.setSystemTime(new Date(instant));
}

async function openGeneral() {
	render(General);
	await fireEvent.click(button('История ставок'));
	return within(await screen.findByRole('dialog', { name: 'Общая ставка' }));
}

function schedule(
	now: string,
	start: string,
	percent: number,
	personal = false
): MasterRateHistory {
	const active = now >= start;
	return {
		master_user_id: personal ? 12 : null,
		version: 3,
		now,
		initial_percent: 50,
		general_percent: active && !personal ? percent : 50,
		current_percent: active ? percent : 50,
		effective_at: active ? start : null,
		rates: [{ effective_at: start, percent }]
	};
}

it.each([false, true])(
	'учитывает перевод часов с другого компьютера при том же проценте, личная история %s',
	async (personal) => {
		clockAt('2026-12-01T04:00:00Z');
		settings.set('timezone', 'Europe/Samara');
		serverClock.sync('2026-12-01T08:00:00', 'Europe/Samara');
		const now = '2026-12-01T14:00:00';
		const start = '2026-12-01T14:00:02';
		const percent = personal ? 43 : 33;
		let snapshot = schedule(now, start, percent, personal);
		context.refreshCatalogs.mockImplementation(async () => {
			settings.set('timezone', 'Asia/Vladivostok');
			settings.set('percent', String(snapshot.general_percent));
			serverClock.sync(snapshot.now, 'Asia/Vladivostok');
		});
		api.getMasterRates.mockImplementation(async (id?: number) =>
			personal && !id ? { ...snapshot, master_user_id: null, rates: [] } : snapshot
		);
		const dialog = personal ? await openRates() : await openGeneral();
		expect(await dialog.findByText('Сейчас · 50 %')).toBeVisible();
		const input = dialog.getByRole('textbox', { name: 'Процент' });
		await fireEvent.input(input, { target: { value: '58' } });
		snapshot = schedule(start, start, percent, personal);
		await vi.advanceTimersByTimeAsync(2000);
		expect(dialog.getByText('Сейчас · ' + percent + ' %')).toBeVisible();
		expect(input).toHaveValue('58');
		expect(serverClock.now().hour).toBe(14);
	}
);

it.each([false, true])(
	'при отстающих часах сервера нет ежесекундных запросов, личная история %s',
	async (personal) => {
		clockAt('2026-12-01T04:00:00Z');
		serverClock.sync('2026-12-01T14:00:00', 'Asia/Vladivostok');
		const snapshot = schedule('2026-12-01T08:00:00', '2026-12-01T09:00:00', 33, personal);
		api.getMasterRates.mockImplementation(async () => ({ ...snapshot }));
		const dialog = personal ? await openRates() : await openGeneral();
		expect(await dialog.findByText('Сейчас · 50 %')).toBeVisible();
		const initial = api.getMasterRates.mock.calls.length;
		await vi.advanceTimersByTimeAsync(5500);
		expect(api.getMasterRates.mock.calls.length - initial).toBeLessThanOrEqual(1);
	}
);

it.each(['GET', 'PUT'])(
	'смена зоны до ответа %s не оставляет прежнюю ставку в окне',
	async (method) => {
		clockAt('2026-12-01T04:00:00Z');
		const start = '2026-12-01T14:00:00';
		const previous = schedule('2026-12-01T14:00:00', start, 42, true);
		const current = schedule('2026-12-01T08:00:00', start, 42, true);
		serverClock.sync(previous.now, 'Asia/Vladivostok');
		const delayed = Promise.withResolvers<MasterRateHistory>();
		let first = true;
		api.getMasterRates.mockImplementation(async (id?: number) => {
			if (!id)
				return {
					...previous,
					master_user_id: null,
					rates: [],
					effective_at: null,
					current_percent: 50
				};
			if (!first) return current;
			first = false;
			return method === 'GET'
				? delayed.promise
				: { ...previous, version: 2, rates: [], effective_at: null, current_percent: 50 };
		});
		const dialog = await openRates();
		if (method === 'PUT') {
			api.changeMasterRate.mockReturnValue(delayed.promise);
			const input = await dialog.findByRole('textbox', { name: 'Процент' });
			await fireEvent.input(input, { target: { value: '42' } });
			await fireEvent.click(button('Сохранить ставку'));
			expect(input).toBeDisabled();
		}
		serverClock.sync(current.now, 'Europe/Samara');
		settings.set('timezone', 'Europe/Samara');
		delayed.resolve(previous);
		await vi.advanceTimersByTimeAsync(0);
		expect(dialog.getByText('Сейчас · 50 %')).toBeVisible();
		expect(dialog.getByText('Запланировано')).toBeVisible();
		expect(button('Сохранить ставку')).toBeDisabled();
	}
);

it('не принимает постоянное расхождение часов за повторный осенний перевод', async () => {
	clockAt('2026-12-01T04:00:00Z');
	serverClock.sync('2026-12-01T08:00:00', 'Europe/Samara');
	const snapshot = schedule('2026-12-01T14:00:00', '2026-12-01T13:00:00', 42);
	api.getMasterRates.mockImplementation(async () => ({ ...snapshot }));
	const dialog = await openGeneral();
	expect(await dialog.findByText('Сейчас · 42 %')).toBeVisible();
	const initial = api.getMasterRates.mock.calls.length;
	await vi.advanceTimersByTimeAsync(5500);
	expect(api.getMasterRates.mock.calls.length - initial).toBeLessThanOrEqual(1);
});

it('ставка временно отменяется и возвращается при осеннем переводе часов в Берлине', async () => {
	clockAt('2026-10-25T00:59:59Z');
	const start = '2026-10-25T02:30:00';
	let snapshot = schedule('2026-10-25T02:59:59', start, 42);
	settings.set('timezone', 'Europe/Berlin');
	settings.set('percent', '42');
	serverClock.sync(snapshot.now, 'Europe/Berlin');
	context.refreshCatalogs.mockImplementation(async () => {
		settings.set('percent', String(snapshot.current_percent));
	});
	api.getMasterRates.mockImplementation(async () => snapshot);
	const dialog = await openGeneral();
	expect(await dialog.findByText('Сейчас · 42 %')).toBeVisible();
	const input = dialog.getByRole('textbox', { name: 'Процент' });
	await fireEvent.input(input, { target: { value: '58' } });
	snapshot = schedule('2026-10-25T02:00:00', start, 42);
	await vi.advanceTimersByTimeAsync(1000);
	expect(dialog.getByText('Сейчас · 50 %')).toBeVisible();
	expect(dialog.getByText('Запланировано')).toBeVisible();
	vi.setSystemTime(new Date('2026-10-25T01:29:59Z'));
	snapshot = schedule(start, start, 42);
	await vi.advanceTimersByTimeAsync(1000);
	expect(dialog.getByText('Сейчас · 42 %')).toBeVisible();
	expect(input).toHaveValue('58');
});

it.each(['кнопка', 'сеть', 'вкладка'])(
	'после 503 при смене ставки помогает повтор (%s) без потери черновика',
	async (mode) => {
		clockAt('2026-12-01T04:00:00Z');
		const start = '2026-12-01T14:00:01';
		const before = schedule('2026-12-01T14:00:00', start, 39, true);
		serverClock.sync(before.now, 'Asia/Vladivostok');
		api.getMasterRates.mockResolvedValue(before);
		const dialog = await openRates();
		const input = await dialog.findByRole('textbox', { name: 'Процент' });
		await fireEvent.input(input, { target: { value: '58' } });
		api.getMasterRates
			.mockRejectedValueOnce(new ApiError(503, 'network', 'Сбой сети', null))
			.mockResolvedValueOnce(schedule(start, start, 39, true))
			.mockRejectedValue(new Error('Лишний повтор'));
		await vi.advanceTimersByTimeAsync(1000);
		expect(dialog.getByRole('alert')).toHaveTextContent('Сбой сети');
		const count = api.getMasterRates.mock.calls.length;
		await vi.advanceTimersByTimeAsync(5000);
		expect(api.getMasterRates).toHaveBeenCalledTimes(count);
		if (mode === 'кнопка') await fireEvent.click(button('Повторить'));
		else if (mode === 'сеть') window.dispatchEvent(new Event('online'));
		else document.dispatchEvent(new Event('visibilitychange'));
		await vi.advanceTimersByTimeAsync(0);
		expect(dialog.getByText('Сейчас · 39 %')).toBeVisible();
		expect(dialog.queryByRole('alert')).toBeNull();
		expect(api.getMasterRates).toHaveBeenCalledTimes(count + 1);
		expect(input).toHaveValue('58');
	}
);

it('при повторном входе в режиме чтения обновляет процент без запроса закрытой истории', async () => {
	let percent = '50';
	context.refreshCatalogs.mockImplementation(async () => settings.set('percent', percent));
	const { unmount } = render(General, { disabled: true });
	const field = () => screen.getByRole('textbox', { name: 'Процент мастера' });
	expect(field()).toHaveValue('50');
	await unmount();
	percent = '33';
	render(General, { disabled: true });
	await waitFor(() => expect(field()).toHaveValue('33'));
	expect(field()).toBeDisabled();
	expect(api.getMasterRates).not.toHaveBeenCalled();
});

it('блокирует дату и время до ответа и после конфликта, при закрытии показывает новую ставку', async () => {
	const saved = Promise.withResolvers<MasterRateHistory>();
	api.changeMasterRate.mockReturnValue(saved.promise);
	let snapshot = schedule(history.now, at, 50);
	api.getMasterRates.mockImplementation(async () => snapshot);
	context.refreshCatalogs.mockImplementation(async () => {
		settings.set('percent', String(snapshot.current_percent));
	});
	const dialog = await openGeneral();
	const input = await dialog.findByRole('textbox', { name: 'Процент' });
	await fireEvent.input(input, { target: { value: '61' } });
	await fireEvent.click(dialog.getByRole('radio', { name: 'С даты' }));
	const date = dialog.getByRole('textbox', { name: 'Дата начала' });
	const time = dialog.getByRole('textbox', { name: 'Время' });
	await fireEvent.input(date, { target: { value: '01.02.2029' } });
	await fireEvent.blur(date);
	await fireEvent.input(time, { target: { value: '13:29' } });
	await fireEvent.click(button('Сохранить ставку'));
	const locked = () => {
		expect(input).toBeDisabled();
		expect(date).toBeDisabled();
		expect(time).toBeDisabled();
	};
	locked();
	snapshot = { ...schedule(history.now, at, 37), version: 4 };
	saved.reject(new ApiError(409, 'conflict', 'Конфликт', null));
	expect(await dialog.findByRole('alert')).toHaveTextContent(/ставк.*измен/i);
	locked();
	expect(input).toHaveValue('61');
	expect(date).toHaveValue('01.02.2029');
	expect(time).toHaveValue('13:29');
	await fireEvent.click(dialog.getByRole('button', { name: 'Закрыть' }));
	await waitFor(() =>
		expect(screen.getByRole('textbox', { name: 'Процент мастера' })).toHaveValue('37')
	);
});

it.each(['в окне', 'после закрытия'])(
	'после отказа повторной записи нет прежнего подтверждения, повторяется только чтение %s',
	async (where) => {
		const initial = schedule(history.now, at, 50);
		const saved = { ...schedule(history.now, history.now, 43), version: 4 };
		api.getMasterRates.mockResolvedValue(initial);
		api.changeMasterRate
			.mockResolvedValueOnce(saved)
			.mockRejectedValueOnce(new ApiError(500, 'internal', 'Запись ставки отклонена', null));
		context.refreshCatalogs
			.mockRejectedValueOnce(new ApiError(503, 'network', 'Сбой сети', null))
			.mockImplementation(async () => settings.set('percent', '43'));
		const { container } = render(General);
		await fireEvent.click(button('История ставок'));
		const dialog = within(await screen.findByRole('dialog', { name: 'Общая ставка' }));
		const input = await dialog.findByRole('textbox', { name: 'Процент' });
		const save = button('Сохранить ставку');
		await fireEvent.input(input, { target: { value: '43' } });
		await fireEvent.click(save);
		expect(await dialog.findByRole('alert')).toHaveTextContent('Ставка сохранена');
		expect(input).toHaveValue('');
		api.getMasterRates.mockResolvedValue(saved);
		await fireEvent.input(input, { target: { value: '69' } });
		await fireEvent.click(save);
		expect(input).toHaveValue('69');
		if (where === 'после закрытия') {
			await fireEvent.click(dialog.getByRole('button', { name: 'Закрыть' }));
		} else {
			expect(dialog.getByRole('alert')).toHaveTextContent('Запись ставки отклонена');
		}
		const view = where === 'после закрытия' ? within(container) : dialog;
		expect(view.getByRole('alert')).not.toHaveTextContent('Ставка сохранена');
		const reads = api.getMasterRates.mock.calls.length;
		await fireEvent.click(view.getByRole('button', { name: 'Повторить' }));
		await waitFor(() => expect(view.queryByRole('button', { name: 'Повторить' })).toBeNull());
		expect(api.getMasterRates).toHaveBeenCalledTimes(reads + 1);
		expect(api.changeMasterRate).toHaveBeenCalledTimes(2);
		if (where === 'после закрытия') {
			expect(screen.getByRole('textbox', { name: 'Процент мастера' })).toHaveValue('43');
		} else {
			expect(dialog.getByRole('alert')).toHaveTextContent('Запись ставки отклонена');
			expect(input).toHaveValue('69');
		}
	}
);

it.each(['GET', 'PUT'])(
	'перепроверяет снимок, если осенний перевод случился во время %s',
	async (method) => {
		clockAt('2026-10-25T00:59:59Z');
		const start = '2026-10-25T02:30:00';
		const before = schedule('2026-10-25T02:59:59', start, 42);
		let current = method === 'GET' ? before : { ...schedule(before.now, start, 41), version: 2 };
		settings.set('timezone', 'Europe/Berlin');
		settings.set('percent', String(current.current_percent));
		serverClock.sync(before.now, 'Europe/Berlin');
		context.refreshCatalogs.mockImplementation(async () => {
			settings.set('percent', String(current.current_percent));
		});
		const delayed = Promise.withResolvers<MasterRateHistory>();
		api.getMasterRates.mockImplementation(async () => ({ ...current }));
		render(General);
		await vi.advanceTimersByTimeAsync(0);
		if (method === 'GET') api.getMasterRates.mockReturnValueOnce(delayed.promise);
		await fireEvent.click(button('История ставок'));
		const dialog = within(await screen.findByRole('dialog', { name: 'Общая ставка' }));
		if (method === 'PUT') {
			api.changeMasterRate.mockReturnValue(delayed.promise);
			await fireEvent.click(button(/Изменить.*02:30/));
			const input = dialog.getByRole('textbox', { name: 'Процент' });
			await fireEvent.input(input, { target: { value: '42' } });
			await fireEvent.click(button('Сохранить ставку'));
			await fireEvent.click(button('Подтвердить'));
			expect(api.changeMasterRate).toHaveBeenCalledOnce();
		}
		vi.setSystemTime(new Date('2026-10-25T01:00:00Z'));
		current = schedule('2026-10-25T02:00:00', start, 42);
		const reads = api.getMasterRates.mock.calls.length;
		delayed.resolve(before);
		await vi.advanceTimersByTimeAsync(0);
		const draft = await dialog.findByRole('textbox', { name: 'Процент' });
		await fireEvent.input(draft, { target: { value: '61' } });
		await vi.advanceTimersByTimeAsync(5000);
		expect(dialog.getByText('Сейчас · 50 %')).toBeVisible();
		expect(dialog.getByText('Запланировано')).toBeVisible();
		expect(api.getMasterRates).toHaveBeenCalledTimes(reads + 1);
		expect(draft).toHaveValue('61');
		vi.setSystemTime(new Date('2026-10-25T01:29:59Z'));
		current = schedule(start, start, 42);
		await vi.advanceTimersByTimeAsync(1000);
		expect(dialog.getByText('Сейчас · 42 %')).toBeVisible();
		expect(api.getMasterRates).toHaveBeenCalledTimes(reads + 2);
		expect(draft).toHaveValue('61');
	}
);
