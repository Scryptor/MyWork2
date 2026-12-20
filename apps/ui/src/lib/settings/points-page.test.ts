import { render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import Page from '../../routes/(app)/settings/points/+page.svelte';

const api = vi.hoisted(() => ({
	listServicePoints: vi.fn(),
	servicePointUsage: async () => [],
	createServicePoint: vi.fn(),
	updateServicePoint: vi.fn(),
	reorderServicePoints: vi.fn()
}));
vi.mock('#lib/api/catalogs.js', async (original) => ({ ...(await original<object>()), ...api }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: () => true, refreshCatalogs: async () => {} }
}));

it('не отправляет повторный Enter и не сбрасывает следующее название после добавления точки', async () => {
	const pending = Promise.withResolvers<unknown>();
	api.listServicePoints.mockResolvedValue([]);
	api.createServicePoint.mockReturnValue(pending.promise);
	render(Page, {}, { wrapper: Tooltip.Provider });
	const input = await screen.findByRole('textbox', { name: 'Название новой точки' });
	await userEvent.type(input, 'Центр{Enter}{Enter}');
	expect.soft(api.createServicePoint).toHaveBeenCalledOnce();
	await userEvent.clear(input);
	await userEvent.type(input, 'Запад');
	const added = { id: 1, name: 'Центр', sort_order: 1, archived: false };
	api.listServicePoints.mockResolvedValue([added]);
	pending.resolve(added);
	await screen.findByRole('button', { name: 'Центр' });
	await tick();
	expect(input).toHaveValue('Запад');
});
