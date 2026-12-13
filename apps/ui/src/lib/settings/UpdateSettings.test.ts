import { mockIPC } from '@tauri-apps/api/mocks';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { createUpdates } from './updates.svelte.js';
import UpdateSettings from './UpdateSettings.svelte';

afterEach(() => {
	leaveDesktop();
	localStorage.clear();
});

function desktop(
	mode: string,
	manual: string | null = null,
	platform = 'macos',
	notes = '## Изменения'
) {
	const install = vi.fn();
	mockIPC((cmd) => {
		if (cmd === 'update_status')
			return { mode, manual, platform, current: '0.1.0', installed: null, interrupted: null };
		if (cmd === 'check_update')
			return {
				version: '0.1.1',
				notes,
				size: 2048,
				url: 'https://github.com/Scryptor/MyWork2/releases/tag/v0.1.1'
			};
		if (cmd === 'download_update') return;
		if (cmd === 'prepare_manual_update') return '/backups/auto';
		if (cmd === 'install_update') return install();
		throw new Error(cmd);
	});
	return install;
}

it('в браузере объясняет обновление сервера', () => {
	render(UpdateSettings, { manage: true, model: createUpdates() });
	expect(screen.getByText(/В браузере.*обновляется вместе с сервером/)).toBeVisible();
	expect(screen.queryByRole('button')).toBeNull();
});

it('доступна история прошлых выпусков, даже если проверка обновлений не удалась', async () => {
	mockIPC((cmd) => {
		if (cmd === 'update_status')
			return {
				mode: 'client',
				manual: null,
				platform: 'macos',
				current: '0.1.2',
				installed: null,
				interrupted: null,
				history: [
					{ version: '0.1.2', notes: '# MyWork 0.1.2\nПапки заказов.' },
					{
						version: '0.1.1',
						notes: '# MyWork 0.1.1\nПриём и выдача.\n## Отчёты\nВыберите период.'
					}
				]
			};
		throw new Error('Нет сети');
	});
	render(UpdateSettings, { manage: false, model: createUpdates() });
	await screen.findByText('Нет сети');
	expect(screen.queryByText('Выберите период.')).toBeNull();
	await userEvent.click(screen.getByText('История обновлений'));
	expect(screen.getByText('MyWork 0.1.2')).toBeVisible();
	await userEvent.click(screen.getByText('MyWork 0.1.1'));
	expect(await screen.findByText('Выберите период.')).toBeVisible();
	expect(screen.queryByText('Папки заказов.')).toBeNull();
	expect(screen.queryByText('Все изменения')).toBeNull();
});

it('для хоста даёт ссылку на настройки сети вместо кнопки установки', async () => {
	desktop('host');
	render(UpdateSettings, { manage: true, model: createUpdates() });
	await screen.findByText(/отключите режим хоста/);
	expect(screen.getByRole('link', { name: 'Открыть настройки сети' })).toHaveAttribute(
		'href',
		'/settings/network'
	);
	expect(screen.queryByRole('button', { name: 'Установить обновление' })).toBeNull();
});

it('при пустом описании хост может открыть страницу выпуска без доступа к установке', async () => {
	desktop('host', null, 'macos', '');
	render(UpdateSettings, { manage: false, model: createUpdates() });
	expect(await screen.findByRole('link', { name: 'Открыть страницу выпуска' })).toHaveAttribute(
		'href',
		'https://github.com/Scryptor/MyWork2/releases/tag/v0.1.1'
	);
});

it('для локальной базы без права на настройки предлагает обратиться к сотруднику с правом', async () => {
	desktop('local');
	render(UpdateSettings, { manage: false, model: createUpdates() });
	await screen.findByText(/правом управления настройками/);
	expect(screen.queryByRole('button', { name: 'Установить обновление' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Подготовить к обновлению' })).toBeNull();
});

it('объясняет ручную установку на Mac и показывает путь проверенной копии', async () => {
	desktop('local', 'Запущено из образа диска');
	render(UpdateSettings, { manage: true, model: createUpdates() });
	await screen.findByText('Запущено из образа диска');
	expect(screen.getByText(/Откройте DMG/)).toBeVisible();
	expect(screen.getByRole('list')).toHaveTextContent(
		/Конфиденциальность и безопасность.*Всё равно открыть/
	);
	expect(screen.getByText(/повреждении.*угрозе/)).toBeVisible();
	expect(screen.getByText(/Не отключайте защиту/)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Скачать обновление' })).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Подготовить к обновлению' }));
	await screen.findByText('/backups/auto');
});

it('показывает шаги ручной установки Windows и действия при запрете SmartScreen', async () => {
	desktop('client', 'Переносная версия', 'windows');
	render(UpdateSettings, { manage: false, model: createUpdates() });
	await screen.findByText('Переносная версия');
	expect(screen.getByRole('list')).toHaveTextContent(/\.exe.*SmartScreen.*администратору/);
	expect(screen.getByText(/Не отключайте защиту/)).toBeVisible();
});

it('подтверждение предупреждает о платежах, печати и резервировании. Ошибка не лишает ручного способа', async () => {
	const install = desktop('local');
	install.mockRejectedValueOnce('Не удалось запустить установщик');
	render(UpdateSettings, { manage: true, model: createUpdates() });
	await userEvent.click(await screen.findByRole('button', { name: 'Установить обновление' }));
	const prompt = await screen.findByRole('alertdialog');
	expect(prompt).toHaveTextContent(/приём платежей.*печати.*проверит резервную копию/);
	expect(install).not.toHaveBeenCalled();
	await userEvent.click(screen.getByRole('button', { name: 'Установить и перезапустить' }));
	await screen.findByText('Не удалось запустить установщик');
	expect(screen.getByRole('button', { name: 'Подготовить к обновлению' })).toBeVisible();
});
