import { render, screen } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { expect, it, vi } from 'vitest';
import ListCard from './ListCard.svelte';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';

const card = { number: '№ 8', title: 'Телефон', subtitle: 'Иван', meta: 'Сегодня' };

it('показывает подписи внутри кнопки карточки', () => {
	const details = createRawSnippet(() => ({
		render: () => '<span>Приёмщик: Анна · Выдал: Игорь</span>'
	}));
	render(ListCard, { ...card, details, onclick: vi.fn() });
	expect(screen.getByRole('button')).toHaveAccessibleName(
		'№ 8 Телефон Иван · Сегодня Приёмщик: Анна · Выдал: Игорь'
	);
});

it('без дополнительных подписей остаётся прежнее описание', () => {
	render(ListCard, { ...card, onclick: vi.fn() });
	expect(screen.getByRole('button')).toHaveAccessibleName('№ 8 Телефон Иван · Сегодня');
});

it('показывает меню с клавиатуры только для поддерживаемой карточки и не открывает саму карточку', async () => {
	const onclick = vi.fn();
	const component = render(ListCard, { ...card, onclick });
	const button = screen.getByRole('button');
	const trigger = () =>
		button.dispatchEvent(
			new KeyboardEvent('keydown', { key: 'F10', shiftKey: true, bubbles: true, cancelable: true })
		);
	expect(trigger()).toBe(true);
	await component.rerender({
		contextMenu: () => ({ section: 'orders', commands: { open: { run: onclick } }, fields: {} })
	});
	try {
		expect(trigger()).toBe(false);
		expect(menuRuntime.current?.section).toBe('orders');
		expect(onclick).not.toHaveBeenCalled();
	} finally {
		menuRuntime.reset();
	}
});
