import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import Setup from './SetupHarness.test-helper.svelte';

vi.mock('#lib/api/import.js', () => ({ currentLegacyImport: async () => null }));
afterEach(leaveDesktop);

it('первый запуск в браузере обходится без настройки VPS', () => {
	render(Setup);
	expect(screen.queryByRole('button', { name: 'Свой сервер' })).toBeNull();
});
it('спрашивает о замене доступа к VPS на пустом компьютере', async () => {
	mockIPC(async (name) =>
		name === 'network_status' ? { mode: 'local', saved_vps: '203.0.113.44' } : null
	);
	render(Setup);
	await fireEvent.click(await screen.findByRole('button', { name: 'Свой сервер' }));
	expect(await screen.findByRole('alertdialog')).toHaveTextContent('203.0.113.44');
	expect(screen.queryByLabelText('IP сервера')).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Продолжить' }));
	expect(await screen.findByLabelText('IP сервера')).toBeVisible();
});

it('на компьютере можно начать на VPS без создания местной мастерской', async () => {
	const ipc = vi.fn(async (name: string) => (name === 'network_status' ? { mode: 'local' } : null));
	mockIPC(ipc);
	render(Setup);
	const start = 'Свой сервер';
	await fireEvent.click(await screen.findByRole('button', { name: start }));
	expect(await screen.findByRole('heading', { name: start })).toBeVisible();
	expect(screen.getByLabelText('IP сервера')).toBeVisible();
	expect(screen.queryByText('Перенести и подключиться')).toBeNull();
	await fireEvent.click(screen.getByRole('button', { name: 'Отмена' }));
	expect(await screen.findByRole('button', { name: start })).toBeVisible();
	expect(ipc.mock.calls.map(([name]) => name)).not.toContain('vps_probe');
});
