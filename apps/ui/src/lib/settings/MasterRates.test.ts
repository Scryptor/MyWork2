import { render, screen, fireEvent, within } from '@testing-library/svelte';
import { SvelteMap } from 'svelte/reactivity';
import { beforeEach, expect, it, vi } from 'vitest';
import type { MasterRateHistory } from '$api/MasterRateHistory';
import { ApiError } from '#lib/api/client.js';
import { serverClock } from '#lib/api/server-clock.svelte.js';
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
			return { timezone: settings.get('timezone') };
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
