import { mockIPC } from '@tauri-apps/api/mocks';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import type { LabelPrinter } from '$api/LabelPrinter';
import { rememberRoute, preferredThermal } from './routing.svelte.js';
import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import { expect, it, afterEach, vi } from 'vitest';
import { app, type AppData } from '#lib/app/context.svelte.js';
import { user } from '#lib/app/fixtures.test-helper.js';
import * as api from '#lib/api/labels.js';
import LabelSettings from './SettingsHarness.test-helper.svelte';

afterEach(() => {
	app.reset();
	leaveDesktop();
	localStorage.clear();
	vi.restoreAllMocks();
});
it('выключение сначала предупреждает о снятии заданий, без управления переключателя нет', async () => {
	const data = {
		settings: {},
		points: [],
		statuses: [],
		server: { thermal_labels: true },
		me: user({ permissions: ['settings_manage'] })
	} as unknown as AppData;
	app.set(data);
	vi.spyOn(api, 'labelState').mockResolvedValue({ enabled: true, scope: 'one' });
	const change = vi.spyOn(api, 'enableLabels').mockResolvedValue({ enabled: false, scope: 'one' });
	await app.refreshLabels();
	const ui = render(LabelSettings);
	await fireEvent.click(screen.getByRole('switch', { name: 'Раздел «Этикетки»' }));
	expect(change).not.toHaveBeenCalled();
	await fireEvent.click(await screen.findByRole('button', { name: 'Выключить раздел' }));
	expect(change).toHaveBeenCalledWith({ enabled: false });
	app.set({ ...data, me: user({ permissions: ['labels_print'] }) });
	await ui.rerender({});
	expect(screen.queryByRole('switch', { name: 'Раздел «Этикетки»' })).not.toBeInTheDocument();
});

it('настольный переключатель запоминает согласие только для своего сотрудника и проверенной версии рулона', async () => {
	mockIPC(() => []);
	const data = {
		settings: {},
		points: [],
		statuses: [],
		server: { thermal_labels: true },
		me: user({ user_id: 8, permissions: ['labels_print'] })
	} as unknown as AppData;
	const account = { scope: 'case', user: 8 };
	const printer = {
		id: 2,
		shared: true,
		paired: true,
		online: true,
		version: 1,
		status: 'Готов',
		name: 'Печать',
		station: 'Стойка',
		profile: { width_mm: 58, height_mm: 40 }
	} as LabelPrinter;
	vi.spyOn(api, 'labelState').mockResolvedValue({ enabled: true, scope: account.scope });
	const list = vi
		.spyOn(api, 'labelPrinters')
		.mockResolvedValueOnce([
			{ ...printer, system: true, paired: false, online: false, status: 'Требуется подключение' }
		])
		.mockResolvedValue([printer]);
	app.set(data);
	await app.refreshLabels();
	rememberRoute(account, printer, false);
	render(LabelSettings);
	const toggle = { name: 'Автопечать наклейки при приёме' };
	const pending = await screen.findByRole('switch', toggle);
	expect(pending).toBeDisabled();
	await fireEvent.click(pending);
	expect(preferredThermal()?.automatic).toBe(false);
	await fireEvent.click(screen.getByRole('button', { name: 'Обновить принтеры' }));
	await waitFor(() => expect(screen.getByRole('switch', toggle)).toBeEnabled());
	const consent = screen.getByRole('switch', toggle);
	expect(consent).not.toBeChecked();
	await fireEvent.click(consent);
	expect(consent).toBeChecked();
	expect(preferredThermal()).toMatchObject({ user: 8, id: 2, version: 1, automatic: true });
	list.mockResolvedValue([{ ...printer, version: 2 }]);
	await fireEvent.click(screen.getByRole('button', { name: 'Обновить принтеры' }));
	expect(await screen.findByText(/Параметры принтера изменились/)).toBeInTheDocument();
	expect(screen.getByRole('switch', toggle)).not.toBeChecked();
	await fireEvent.click(screen.getByRole('switch', toggle));
	expect(preferredThermal()).toMatchObject({ version: 2, automatic: true });
	app.set({ ...data, me: user({ user_id: 9, permissions: ['labels_print'] }) });
	await app.refreshLabels();
	await waitFor(() => expect(screen.queryByRole('switch', toggle)).not.toBeInTheDocument());
	expect(preferredThermal()).toBeNull();
	app.set(data);
	await app.refreshLabels();
	expect(await screen.findByRole('switch', toggle)).toBeChecked();
});
