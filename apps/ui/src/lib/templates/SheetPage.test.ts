import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import SheetPage from './SheetPage.svelte';

const service: EditorRegion = {
	role: 'service',
	path: [1, 0, 3],
	part: 'label',
	row: 2,
	rect_mm: { x: 10, y: 15, width: 20, height: 6 }
};
const client: EditorRegion = {
	...service,
	role: 'client',
	rect_mm: { ...service.rect_mm, x: 110 }
};
const value: EditorRegion = { ...service, part: 'value', rect_mm: { ...service.rect_mm, x: 30 } };
const page: EditorPage = {
	width_mm: 200,
	height_mm: 100,
	issues: [],
	regions: [service, value, client]
};
const props = () => ({ src: 'blob:act', page, revision: 5, enabled: true, onselect: vi.fn() });

it('кнопки лежат на изображении, выделение связано с частью обеих копий', async () => {
	const p = props();
	const { container, rerender } = render(SheetPage, p);
	const left = screen.getByRole('button', { name: /Название.*Строка 3.*сервиса/ });
	const right = screen.getByRole('button', { name: /Название.*Строка 3.*клиента/ });
	expect(left).toHaveStyle({ left: '5%', top: '15%', width: '10%', height: '6%' });
	expect(right).toHaveStyle({ left: '55%' });
	expect(screen.queryAllByRole('button', { pressed: true })).toHaveLength(0);
	right.focus();
	expect(right).toHaveFocus();
	await fireEvent.click(right);
	expect(p.onselect).toHaveBeenCalledWith(client);
	await rerender({ selected: client });
	expect(screen.getAllByRole('button', { pressed: true })).toEqual([left, right]);
	expect(screen.getByRole('button', { name: /Значение/ })).toHaveAttribute('aria-pressed', 'false');
	expect(container.querySelectorAll('svg[aria-hidden="true"] rect')).toHaveLength(2);
	await rerender({ enabled: false });
	expect(screen.queryAllByRole('button')).toHaveLength(0);
	expect(container.querySelector('svg rect')).toBeNull();
	expect(screen.getByRole('img')).toHaveAttribute('src', 'blob:act');
});

it('клик при наложении попадает в самую конкретную часть по границам PNG, даже после прокрутки', async () => {
	const p = props();
	const parent: EditorRegion = {
		...service,
		part: 'block',
		path: [1],
		row: null,
		rect_mm: { x: 0, y: 0, width: 95, height: 70 }
	};
	render(SheetPage, { ...p, page: { ...page, regions: [service, parent, value] } });
	const image = screen.getByRole('img');
	vi.spyOn(image, 'getBoundingClientRect').mockReturnValue(new DOMRect(-20, -40, 800, 400));
	await fireEvent.click(screen.getByRole('button', { name: /Название/ }), {
		clientX: 60,
		clientY: 32,
		detail: 1
	});
	expect(p.onselect).toHaveBeenCalledWith(service);
	expect(screen.queryByRole('button', { name: /Блок/ })).toBeNull();
});
