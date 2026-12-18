import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { request } from '#lib/api/client.js';
import { resetSession } from '#lib/app/session-reset.js';
import { recordSupport } from '#lib/support/journal.js';
import ErrorPage from './+error.svelte';

vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));
vi.mock('$app/state', () => ({
	page: { status: 503, error: { message: 'Не загрузились заказы secret', offline: true } }
}));

afterEach(() => {
	resetSession();
	vi.unstubAllGlobals();
});

it('при сбое загрузки заказов после входа по QR журнал открывается до перезагрузки', async () => {
	const fetch = vi.fn().mockRejectedValue(new Error('password=secret'));
	vi.stubGlobal('fetch', fetch);
	recordSupport('signedIn');
	await expect(request('GET', '/orders')).rejects.toMatchObject({ status: 0 });
	render(ErrorPage);
	await userEvent.click(screen.getByRole('button', { name: 'Журнал для поддержки' }));
	const preview = screen.getByRole('textbox', { name: 'Содержимое файла' }) as HTMLTextAreaElement;
	expect(preview.value).toContain('Последняя проблема');
	expect(preview.value).toContain('Нет ответа');
	expect(preview.value).toContain('Error: password=secret');
	expect(preview.value).toMatch(/личные данные.*Не пересылайте/);
	expect(fetch).toHaveBeenCalledTimes(2);
});
