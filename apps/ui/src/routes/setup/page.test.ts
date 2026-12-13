import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import Setup from './SetupHarness.test-helper.svelte';

vi.mock('#lib/api/import.js', () => ({ currentLegacyImport: async () => null }));
afterEach(leaveDesktop);

it('первый запуск в браузере обходится без настройки VPS', () => {
	render(Setup);
	expect(screen.queryByRole('button', { name: 'Начать на VPS' })).toBeNull();
});
it('на компьютере можно начать на VPS без создания местной мастерской', async () => {
	const ipc = vi.fn().mockResolvedValue(null);
	mockIPC(ipc);
	render(Setup);
	const start = 'Начать на VPS';
	await fireEvent.click(await screen.findByRole('button', { name: start }));
	expect(screen.getByRole('heading', { name: start })).toBeVisible();
	expect(screen.getByLabelText('IP сервера')).toBeVisible();
	expect(screen.queryByText('Перенести и подключиться')).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Отмена' }));
	expect(await screen.findByRole('button', { name: start })).toBeVisible();
	expect(ipc.mock.calls.map(([name]) => name)).not.toContain('vps_probe');
});
