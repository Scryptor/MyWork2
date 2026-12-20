import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import Page from './+page.svelte';

const can = vi.hoisted(() => vi.fn());
const getAbout = vi.hoisted(() => vi.fn());
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can, server: { version: '0.1.7' } } }));
vi.mock('#lib/api/catalogs.js', () => ({ getAbout }));

afterEach(() => {
	resetSession();
	vi.resetAllMocks();
});

it('после ошибки чтения повторно загружает сведения о программе', async () => {
	can.mockReturnValue(true);
	getAbout.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce({
		database: 'SQLite',
		version: '0.2.0',
		orders: 3,
		clients: 2,
		data_dir: null
	});
	render(Page, {}, { wrapper: Tooltip.Provider });
	await userEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
	expect(await screen.findByText('SQLite')).toBeVisible();
	expect(screen.queryByRole('alert')).toBeNull();
});

it.each([true, false])(
	'журнал доступен без ответа сервера, право настройки — %s',
	async (manage) => {
		can.mockReturnValue(manage);
		getAbout.mockRejectedValue(new Error('secret'));
		render(Page);
		await userEvent.click(screen.getByRole('button', { name: 'Журнал для поддержки' }));
		const preview = screen.getByRole('textbox', {
			name: 'Содержимое файла'
		}) as HTMLTextAreaElement;
		expect(preview.value).toContain('0.1.7');
		expect(preview.value).not.toContain('secret');
		expect(getAbout).toHaveBeenCalledTimes(manage ? 1 : 0);
	}
);
