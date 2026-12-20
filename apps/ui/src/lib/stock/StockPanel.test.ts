import { Tooltip } from 'bits-ui';
import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { ru } from '#lib/i18n/ru.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { rack, stockItem } from './places.test-helper.js';
import StockPanel from './StockPanel.svelte';

const api = vi.hoisted(() => ({
	deleteStockItem: vi.fn(),
	watchListChanges: vi.fn(),
	getStockItem: vi.fn(),
	listStockRacks: vi.fn()
}));
vi.mock('#lib/api/stock.js', async (original) => ({
	...(await original<typeof import('#lib/api/stock.js')>()),
	...api,
	stockReturns: vi.fn().mockResolvedValue([]),
	listStockPhotos: vi.fn().mockResolvedValue([]),
	stockItemHistory: vi.fn().mockResolvedValue({ items: [] }),
	stockOriginalText: vi.fn().mockResolvedValue({ name: null, note: null }),
	stockSummary: vi.fn().mockResolvedValue({ restock: 0 }),
	stockDeviceValues: vi.fn().mockResolvedValue([])
}));
vi.mock('#lib/api/catalogs.js', () => ({ listDictionary: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/order-events.js', () => api);
vi.mock('#lib/navigation/leave-guard.svelte.js', () => ({ leaveGuard: vi.fn() }));
vi.mock('#lib/app/context.svelte.js', async () => {
	const { POINTS } = await import('#lib/app/fixtures.test-helper.js');
	return {
		app: {
			can: () => true,
			get activePoints() {
				return this.points.filter((p) => !p.archived);
			},
			points: POINTS,
			point: null,
			stockOperationsSupported: true,
			stockCatalogSupported: false
		}
	};
});

const missing = new ApiError(404, 'not_found', 'Удалили', null);

it('после ошибки загрузки шкафов можно повторить и положить в ячейку', async () => {
	api.listStockRacks.mockRejectedValueOnce(new Error()).mockResolvedValueOnce([rack(1, 'A', 1, 2)]);
	await open();
	expect(await screen.findByText('Не удалось загрузить шкафы')).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: ru.common.retry }));
	expect(await screen.findByRole('button', { name: ru.stock.places.put })).toBeVisible();
	expect(api.getStockItem).toHaveBeenCalledOnce();
});

beforeEach(() => {
	vi.clearAllMocks();
	api.getStockItem.mockResolvedValue(stockItem());
	api.listStockRacks.mockResolvedValue([]);
	api.watchListChanges.mockReturnValue(() => {});
});
afterEach(() => {
	for (const t of toast.items) toast.dismiss(t.id);
});
async function open() {
	const onclose = vi.fn();
	const ondeleted = vi.fn();
	render(StockPanel, { itemId: 7, onclose, ondeleted }, { wrapper: Tooltip.Provider });
	const menu = await screen.findByRole('button', { name: ru.order.moreActions });
	return { menu, onclose, ondeleted };
}
async function deletedElsewhere() {
	api.getStockItem.mockRejectedValueOnce(missing);
	await api.watchListChanges.mock.calls.find(([topic]) => topic === 'stock')![1]();
}
async function remove() {
	const panel = await open();
	panel.menu.focus();
	await userEvent.keyboard('{Enter}');
	const action = await screen.findByRole('menuitem', { hidden: true });
	await waitFor(() => expect(action).toHaveFocus());
	await userEvent.keyboard('{Enter}');
	await userEvent.click(await screen.findByRole('button', { name: ru.stock.deleteItem }));
	await waitFor(() => expect(api.deleteStockItem).toHaveBeenCalledOnce());
	return panel;
}

it('событие удаления закрывает редактор без уведомления об ошибке', async () => {
	await open();
	await deletedElsewhere();
	expect(await screen.findByText(ru.stock.gone)).toBeVisible();
	expect(screen.queryByRole('button', { name: ru.order.moreActions })).toBeNull();
	expect(screen.queryByRole('textbox', { name: 'Модель' })).toBeNull();
	expect(toast.items).toHaveLength(0);
});

it('собственное удаление завершается и при более раннем уведомлении', async () => {
	const reply = Promise.withResolvers<void>();
	api.deleteStockItem.mockReturnValueOnce(reply.promise);
	const { onclose, ondeleted } = await remove();
	await deletedElsewhere();
	expect(screen.queryByText(ru.stock.gone)).toBeNull();
	expect(toast.items).toHaveLength(0);
	reply.resolve();
	await waitFor(() => expect(ondeleted).toHaveBeenCalledOnce());
	expect(onclose).toHaveBeenCalledOnce();
});

it('если к ответу на удаление позиции уже нет, закрывает редактор', async () => {
	api.deleteStockItem.mockRejectedValueOnce(missing);
	await remove();
	expect(await screen.findByText(ru.stock.gone)).toBeVisible();
	expect(toast.items).toHaveLength(0);
});
