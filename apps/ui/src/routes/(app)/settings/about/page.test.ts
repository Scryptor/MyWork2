import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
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
