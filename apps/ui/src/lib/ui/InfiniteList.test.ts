import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { createRawSnippet } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import InfiniteList from './InfiniteList.svelte';

afterEach(() => vi.unstubAllGlobals());

function list() {
	let showEnd = () => {};
	vi.stubGlobal(
		'IntersectionObserver',
		class {
			constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
			observe() {
				showEnd = () => this.callback([{ isIntersecting: true }]);
			}
			disconnect() {
				showEnd = () => {};
			}
		}
	);
	const onendreached = vi.fn();
	const onretry = vi.fn();
	const view = render(InfiniteList<number>, {
		items: [1],
		key: (id) => id,
		item: createRawSnippet<[number]>((id) => ({ render: () => `<span>${id()}</span>` })),
		onendreached,
		onretry
	});
	return { view, onendreached, onretry, intersect: () => showEnd() };
}

it('после ошибки не повторяет запрос сам', async () => {
	const { view, intersect, onendreached, onretry } = list();
	intersect();
	await view.rerender({ loading: true });
	await view.rerender({ loading: false, loadError: 'Сервер недоступен' });
	intersect();
	expect(onendreached).toHaveBeenCalledOnce();
	expect(screen.getByRole('alert')).toHaveTextContent('Сервер недоступен');
	await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
	expect(onretry).toHaveBeenCalledOnce();
});

it('новая страница разрешает следующий запрос', async () => {
	const { view, intersect, onendreached } = list();
	intersect();
	await view.rerender({ items: [1, 2] });
	intersect();
	expect(onendreached).toHaveBeenCalledTimes(2);
});
