import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { listMasters } from '#lib/api/masters.js';
import FiltersMenu from './FiltersMenu.svelte';
import { handoffPersonLabels } from './view.js';

vi.mock('#lib/api/masters.js', () => ({ listMasters: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { points: [], statuses: [] } }));

async function openFilters() {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
	const trigger = screen.getByRole('button', { name: /Фильтры/ });
	// У JSDOM нет раскладки, для всплывающего меню нужен видимый якорь.
	vi.spyOn(trigger, 'getClientRects').mockReturnValue([
		trigger.getBoundingClientRect()
	] as unknown as DOMRectList);
	await userEvent.click(trigger);
}

it.each([true, false])(
	'после исправления границы фильтра передаёт обе даты, правка начала — %s',
	async (start) => {
		const onapply = vi.fn();
		render(FiltersMenu, {
			open: false,
			filters: {},
			fromReport: false,
			people: new Map(),
			onapply,
			onsaveview: vi.fn()
		});
		await openFilters();
		const period = within(screen.getByRole('group', { name: 'Принят' }));
		const from = period.getByRole('textbox', { name: 'с' });
		const to = period.getByRole('textbox', { name: 'по' });
		const submit = screen.getByRole('button', { name: 'Применить' });
		const put = async (field: HTMLElement, value: string) => {
			await fireEvent.input(field, { target: { value } });
			await fireEvent.blur(field);
		};
		if (start) {
			await put(from, '10.12.2026');
			await put(to, '05.12.2026');
		} else {
			await put(to, '05.12.2026');
			await put(from, '10.12.2026');
		}
		expect(submit).toBeDisabled();
		if (start) await put(from, '01.12.2026');
		else await put(to, '15.12.2026');
		expect(submit).toBeEnabled();
		await userEvent.click(submit);
		expect(onapply).toHaveBeenCalledExactlyOnceWith({
			received: start ? ['2026-12-01', '2026-12-05'] : ['2026-12-10', '2026-12-15']
		});
	}
);

it('выбирает приёмщика и выдающего с одинаковым именем независимо от мастера', async () => {
	const onapply = vi.fn();
	render(FiltersMenu, {
		open: false,
		filters: { masterId: 3 },
		fromReport: false,
		people: handoffPersonLabels([
			{ user_id: 7, name: 'Ирина' },
			{ user_id: 8, name: 'Ирина' }
		]),
		onapply,
		onsaveview: vi.fn()
	});

	await openFilters();
	for (const [label, name] of [
		['Приёмщик', 'Ирина № 7'],
		['Выдал', 'Ирина № 8']
	] as const) {
		const box = screen.getByRole('combobox', { name: label });
		box.focus();
		await userEvent.keyboard('{Enter}');
		await userEvent.click(await screen.findByText(name));
		expect(box).toHaveTextContent(name);
	}
	await userEvent.click(screen.getByRole('button', { name: 'Применить' }));
	expect(onapply).toHaveBeenCalledExactlyOnceWith({ masterId: 3, receiver: '7', issuer: '8' });
});

it.each([{ masterId: 3 }, { master: 'Антон' }])(
	'«Без мастера» убирает прежний выбор и сочетается с другими фильтрами %o',
	async (filters) => {
		const onapply = vi.fn();
		render(FiltersMenu, {
			open: false,
			filters,
			fromReport: false,
			people: new Map(),
			onapply,
			onsaveview: vi.fn()
		});
		await openFilters();
		for (const name of [/^Расходы сервиса 0\s₽$/, 'Без мастера', 'Без выполненных работ']) {
			await userEvent.click(screen.getByRole('checkbox', { name }));
		}
		expect(screen.getByRole('combobox', { name: 'Мастер' })).toHaveTextContent('Любой');
		await userEvent.click(screen.getByRole('button', { name: 'Применить' }));
		expect(onapply).toHaveBeenCalledExactlyOnceWith({
			zeroExpenses: true,
			withoutMaster: true,
			withoutWork: true
		});
	}
);

it('конкретный мастер снимает «Без мастера», остальные фильтры сохраняются в виде', async () => {
	vi.mocked(listMasters).mockResolvedValueOnce([{ id: 3, display_name: 'Антон', active: true }]);
	const onsaveview = vi.fn();
	render(FiltersMenu, {
		open: false,
		filters: { withoutMaster: true, zeroExpenses: true, withoutWork: true },
		fromReport: false,
		people: new Map(),
		onapply: vi.fn(),
		onsaveview
	});
	await openFilters();
	const flag = screen.getByRole('checkbox', { name: 'Без мастера' });
	expect(flag).toBeChecked();
	screen.getByRole('combobox', { name: 'Мастер' }).focus();
	await userEvent.keyboard('{Enter}');
	await userEvent.click(await screen.findByText('Антон'));
	expect(flag).not.toBeChecked();
	await userEvent.click(screen.getByRole('button', { name: 'Сохранить вид…' }));
	await userEvent.type(await screen.findByRole('textbox', { name: /Название/ }), 'Выдачи');
	await userEvent.click(screen.getByRole('button', { name: /^Сохранить(?:\s|$)/ }));
	expect(onsaveview).toHaveBeenCalledExactlyOnceWith('Выдачи', {
		masterId: 3,
		zeroExpenses: true,
		withoutWork: true
	});
});
