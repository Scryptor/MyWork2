import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import { order } from '#lib/app/fixtures.test-helper.js';
import WarrantyDecision from './WarrantyDecision.svelte';

const { preview, postCash, access } = vi.hoisted(() => ({
	preview: vi.fn(),
	postCash: vi.fn(),
	access: { enabled: true, missing: '' }
}));
vi.mock('#lib/api/cash.js', () => ({ warrantyRefund: preview, postCash }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: (p: string) => access.missing !== p,
		activePoints: [],
		points: [],
		get warrantyRefundSupported() {
			return access.enabled;
		},
		statusById: () => ({ kind: 'issued' })
	}
}));

const title = 'Вернуть деньги за предыдущий ремонт';
const summary = {
	warranty_id: 7,
	warranty_version: 1,
	order_id: 5,
	order_version: 3,
	paid: 500000,
	payments: [
		{ entry_id: 2, day: '2026-12-20', point_id: 0, method: 'cash', available: 400000 },
		{ entry_id: 1, day: '2026-12-19', point_id: 0, method: 'card', available: 100000 }
	]
};
function show(pending = false) {
	const initial = order(7, {
		version: 1,
		device: {
			device_id: 'd1',
			device_version: 1,
			related_order_id: 5,
			warranty_state: pending ? 'pending' : 'covered',
			conclusion: 'Проблема повторилась'
		}
	});
	render(WarrantyDecision, { order: initial, readonly: false }, { wrapper: Tooltip.Provider });
}
afterEach(() => {
	access.enabled = true;
	access.missing = '';
	vi.resetAllMocks();
});
it.each(['cash_view', 'cash_manage', 'cash', 'orders_edit', 'old', 'pending'])(
	'возврат скрыт при %s',
	(missing) => {
		access.missing = missing;
		access.enabled = missing !== 'old';
		show(missing === 'pending');
		expect(screen.queryByRole('button', { name: title })).toBeNull();
	}
);
it('не открывает форму для изменившегося решения или другого заказа', async () => {
	preview
		.mockResolvedValueOnce({ ...summary, warranty_version: 2 })
		.mockResolvedValueOnce({ ...summary, order_id: 77 });
	show();
	for (let i = 0; i < 2; i++) {
		await userEvent.click(screen.getByRole('button', { name: title }));
		expect(await screen.findByText(/Обновите карточку/)).toBeVisible();
		expect(screen.queryByRole('dialog', { name: title })).toBeNull();
	}
	expect(postCash).not.toHaveBeenCalled();
});
it('после выдачи показывает все оплаты, пересчитывает выручку и повторяет тот же запрос', async () => {
	preview.mockResolvedValue(summary);
	postCash.mockRejectedValueOnce(new Error('Обрыв')).mockResolvedValueOnce({ id: 9 });
	show();
	await userEvent.click(screen.getByRole('button', { name: title }));
	const dialog = within(await screen.findByRole('dialog', { name: title }));
	expect(preview).toHaveBeenCalledOnce();
	expect(dialog.getByText(/4 000 ₽/)).toBeVisible();
	expect(dialog.getByText(/1 000 ₽/)).toBeVisible();
	const amount = dialog.getByRole('textbox', { name: /Сумма/ });
	await userEvent.clear(amount);
	await userEvent.type(amount, '2000');
	expect(dialog.getByText(/выручка.*3 000 ₽/i)).toBeVisible();
	await userEvent.type(dialog.getByRole('textbox', { name: /Причина/ }), 'Повторная неисправность');
	await userEvent.click(dialog.getByRole('button', { name: 'Вернуть деньги' }));
	const retry = await dialog.findByRole('button', { name: 'Повторить запрос' });
	expect(amount).toBeDisabled();
	await userEvent.click(retry);
	expect(postCash).toHaveBeenCalledTimes(2);
	expect(postCash.mock.calls[0]).toEqual(postCash.mock.calls[1]);
	expect(postCash.mock.calls[0]?.[0].operation).toMatchObject({
		kind: 'warranty_refund',
		amount: 200000,
		expected: summary
	});
	expect(screen.queryByRole('dialog', { name: title })).toBeNull();
});
