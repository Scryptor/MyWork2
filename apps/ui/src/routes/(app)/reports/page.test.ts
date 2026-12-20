import { fireEvent, render, screen } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import Page from './+page.svelte';

const orderReport = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/reports.js', () => ({ orderReport }));
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/masters.js', () => ({ listMasters: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: () => true, settings: { timezone: 'Europe/Moscow' }, points: [] }
}));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/state', () => ({
	page: { url: new URL('http://localhost/reports?period=all&b=Марка') }
}));

it('после ошибки запрашивает отчёт повторно с теми же фильтрами', async () => {
	orderReport
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
		.mockReturnValueOnce(new Promise(() => {}));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByText('Не удалось построить отчёт');
	await fireEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(orderReport).toHaveBeenCalledTimes(2);
	expect(orderReport.mock.calls[1]?.[0]).toEqual(orderReport.mock.calls[0]?.[0]);
	expect(screen.queryByText('Не удалось построить отчёт')).toBeNull();
});
