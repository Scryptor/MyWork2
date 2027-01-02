import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { menuCommand } from '#lib/reports/menu.test-helper.js';
import Breakdown from './Breakdown.svelte';

it.each(['Скопировать строку', 'Скопировать значение ячейки'])(
	'обновление сводки не даёт скопировать прежний итог — %s',
	async (command) => {
		userEvent.setup();
		const group = (income: number) => ({
			key: 'cash',
			label: 'Наличные',
			totals: { opening: 0, income, expense: 0, transfer: 0, adjustment: 0, closing: income }
		});
		const { rerender } = render(Breakdown, {
			tab: 'by_method',
			rows: [group(10000)],
			onselect: vi.fn()
		});
		const total = () =>
			within(screen.getByRole('row', { name: /Наличные/ }))
				.getAllByRole('cell')
				.at(-1)!;
		const copy = await menuCommand(total(), command);
		await navigator.clipboard.writeText('Исходное значение');
		await rerender({ rows: [group(20000)] });
		await copy();
		expect(await navigator.clipboard.readText()).toBe('Исходное значение');
		const copyCurrent = await menuCommand(total(), command);
		await copyCurrent();
		expect(await navigator.clipboard.readText()).toContain('200 ₽');
	}
);
