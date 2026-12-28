import { fireEvent, render, screen } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import type { Template } from '$api/Template';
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

it('захват блокирует стрелки уже при нажатии и заканчивается только своим указателем', async () => {
	const holding = vi.fn(),
		ondrag = vi.fn(),
		oncancel = vi.fn();
	const sign = { ...service, row: null, path: [0], part: 'signature_left' as const };
	render(SheetPage, {
		...props(),
		page: { ...page, regions: [sign] },
		template: {
			kind: 'intake_act',
			layout: 'sheet_per_copy',
			font_size_pt: 9,
			page: { size: 'a4', landscape: false, margins_mm: { top: 1, left: 1, bottom: 1, right: 1 } },
			blocks: [{ body: { type: 'signatures', left: 'Заказчик', right: 'Мастер' }, copies: 'both' }]
		},
		ondrag,
		oncancel,
		onhold: holding
	});
	vi.spyOn(screen.getByRole('img'), 'getBoundingClientRect').mockReturnValue(
		new DOMRect(0, 0, 200, 100)
	);
	const button = screen.getByRole('button');
	button.setPointerCapture = vi.fn();
	const pointer = { button: 0, pointerId: 9, isPrimary: true, clientX: 12, clientY: 17 };
	await fireEvent.pointerDown(button, pointer);
	expect(button.setPointerCapture).toHaveBeenCalledWith(9);
	expect(holding).toHaveBeenLastCalledWith(true);
	await fireEvent.pointerMove(button, { ...pointer, clientY: 21 });
	await fireEvent.pointerCancel(button, { ...pointer, pointerId: 10 });
	expect(oncancel).not.toHaveBeenCalled();
	await fireEvent.pointerUp(button, { ...pointer, clientY: 22 });
	expect(ondrag).toHaveBeenLastCalledWith(sign, expect.objectContaining({ dx: 0, dy: 5 }), true);
	expect(holding).toHaveBeenLastCalledWith(false);
	await fireEvent.pointerDown(button, pointer);
	await fireEvent.pointerCancel(button, pointer);
	expect(holding.mock.calls.flat()).toEqual([true, false, true, false]);
});

it('перенос показывает границы и знак на двух копиях, после отпускания их убирает', async () => {
	const target: EditorRegion = {
		...service,
		part: 'graphic',
		row: null,
		path: [0, 1, 0],
		rect_mm: { x: 106, y: 6, width: 38.5, height: 16.2 }
	};
	const p = {
		...props(),
		page: {
			...page,
			width_mm: 297,
			height_mm: 210,
			regions: [
				target,
				{ ...target, role: 'client' as const, rect_mm: { ...target.rect_mm, x: 252.5 } }
			]
		},
		template: {
			kind: 'intake_act',
			layout: 'two_across',
			font_size_pt: 9,
			page: { size: 'a4', landscape: true, margins_mm: { top: 6, left: 6, right: 6, bottom: 0 } },
			blocks: [
				{
					copies: 'both',
					body: {
						type: 'columns',
						gap_mm: 6,
						columns: [
							[],
							[
								{
									copies: 'both',
									body: {
										type: 'barcode',
										height_mm: 12,
										align: 'right',
										digits: true,
										fill: false,
										stretch: false
									}
								}
							]
						]
					}
				}
			]
		} satisfies Template
	};
	const guide = {
		target,
		delta: { dx: -50.5, dy: -0.8 },
		destination: { type: 'flow' as const, index: 0, dx: -50.5, dy: -0.8 },
		invalid: true
	};
	const { container, rerender } = render(SheetPage, { ...p, guide });
	expect(screen.getAllByText('×')).toHaveLength(2);
	expect(container.querySelectorAll('svg .copy-boundary')).toHaveLength(2);
	expect(container.querySelectorAll('svg .column-boundary')).toHaveLength(4);
	expect(container.querySelector('svg')?.getAttribute('viewBox')).toBe('0 0 297 210');
	await rerender({ guide: { ...guide, delta: { dx: -1, dy: 0 }, invalid: false } });
	expect(screen.getAllByText('✓')).toHaveLength(2);
	await rerender({ guide: null, selected: target });
	expect(screen.queryByText('✓')).toBeNull();
	expect(container.querySelector('svg .copy-boundary')).toBeNull();
	expect(container.querySelectorAll('svg rect')).toHaveLength(2);
	await rerender({ selected: null, marginTarget: 'page' });
	expect(container.querySelectorAll('svg .copy-boundary')).toHaveLength(2);
	expect(container.querySelectorAll('svg .column-boundary')).toHaveLength(0);
	await rerender({ marginTarget: target.path });
	expect(container.querySelectorAll('svg .column-boundary')).toHaveLength(4);
	expect(container.querySelectorAll('svg .column-boundary.active')).toHaveLength(2);
	expect(screen.queryByText('✓')).toBeNull();
	await rerender({ marginTarget: undefined });
	expect(container.querySelector('svg')).toBeNull();
});
