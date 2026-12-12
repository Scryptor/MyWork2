import { render, screen } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { expect, it, vi } from 'vitest';
import ListCard from './ListCard.svelte';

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
