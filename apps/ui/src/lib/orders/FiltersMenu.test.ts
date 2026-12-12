import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import FiltersMenu from './FiltersMenu.svelte';
import { handoffPersonLabels } from './view.js';

vi.mock('#lib/api/masters.js', () => ({ listMasters: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn().mockResolvedValue([]) }));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { points: [], statuses: [] } }));

it('выбирает приёмщика и выдающего с одинаковым именем независимо от мастера', async () => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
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

	// У JSDOM нет раскладки, для всплывающего меню нужен видимый якорь.
	const trigger = screen.getByRole('button', { name: /Фильтры/ });
	vi.spyOn(trigger, 'getClientRects').mockReturnValue([
		trigger.getBoundingClientRect()
	] as unknown as DOMRectList);
	await userEvent.click(trigger);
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
