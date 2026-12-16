import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import Harness from './PatternInputHarness.test-helper.svelte';

const out = () => screen.getByTestId('out').textContent;
const point = (n: number) => screen.getByRole('button', { name: `Точка ${n}` });

async function press(...points: number[]) {
	for (const n of points) await userEvent.click(point(n));
}

describe('PatternInput', () => {
	it('рисует по сетке 5×5, сохраняет размер после сброса и отменяет целую точку', async () => {
		render(Harness, { value: '5:1,7,13,19,25' });
		expect(point(25)).toHaveTextContent('5');
		await userEvent.click(screen.getByRole('button', { name: 'Отменить шаг' }));
		expect(out()).toBe('5:1,7,13,19');
		await userEvent.click(screen.getByRole('button', { name: 'Сбросить' }));
		expect(out()).toBe('');
		const grid = screen.getByRole('group', { name: 'Точки ключа' });
		vi.spyOn(grid, 'getBoundingClientRect').mockReturnValue(new DOMRect(10, 20, 250, 250));
		const start = { pointerType: 'touch', pointerId: 6, button: 0, clientX: 35, clientY: 45 };
		await fireEvent.pointerDown(point(1), start);
		await fireEvent.pointerUp(grid, { ...start, clientX: 235, clientY: 245 });
		expect(out()).toBe('5:1,7,13,19,25');
		expect(point(13)).toHaveTextContent('3');
	});
	it('nine points; clicks make the pattern, a step over a point takes it too', async () => {
		render(Harness);
		expect(screen.getAllByRole('button', { name: /^Точка \d$/ })).toHaveLength(9);
		await press(1, 3, 6, 9);
		expect(out()).toBe('12369');
		expect(screen.getByText('1 · 2 · 3 · 6 · 9')).toBeInTheDocument();
		expect(screen.getByText('Ключ готов')).toBeInTheDocument();
	});

	it.each(['mouse', 'touch'])(
		'draws with a single %s pointer until release',
		async (pointerType) => {
			render(Harness);
			const first = point(1);
			const grid = screen.getByRole('group', { name: 'Точки ключа' });
			vi.spyOn(grid, 'getBoundingClientRect').mockReturnValue(new DOMRect(10, 20, 150, 150));
			const start = { pointerType, pointerId: 7, button: 0, clientX: 35, clientY: 45 };
			await fireEvent.pointerDown(first, start);
			await fireEvent.pointerMove(grid, { ...start, pointerId: 8, clientX: 85, clientY: 95 });
			await fireEvent.pointerMove(grid, { ...start, clientX: 135 });
			await fireEvent.pointerMove(grid, { ...start, clientX: 135, clientY: 145 });
			await fireEvent.pointerUp(grid, { ...start, clientX: 85, clientY: 145 });
			await fireEvent.pointerMove(grid, { ...start, clientX: 35, clientY: 145 });
			expect(out()).toBe('123698');
		}
	);

	it('отмена жеста убирает только его точки и позволяет продолжить ввод', async () => {
		render(Harness);
		await press(1, 2);
		const grid = screen.getByRole('group', { name: 'Точки ключа' });
		vi.spyOn(grid, 'getBoundingClientRect').mockReturnValue(new DOMRect(10, 20, 150, 150));
		const start = { pointerType: 'touch', pointerId: 7, button: 0, clientX: 135, clientY: 45 };
		await fireEvent.pointerDown(point(3), start);
		await fireEvent.pointerMove(grid, { ...start, clientY: 145 });
		expect(out()).toBe('12369');
		await fireEvent.pointerCancel(grid, start);
		expect(out()).toBe('12');
		await press(5, 6);
		expect(out()).toBe('1256');
	});

	it('the chosen points are pressed and show their place in the pattern', async () => {
		render(Harness);
		await press(5, 1);
		expect(point(5)).toHaveAttribute('aria-pressed', 'true');
		expect(point(1)).toHaveAttribute('aria-pressed', 'true');
		expect(point(9)).toHaveAttribute('aria-pressed', 'false');
		expect(point(5)).toHaveTextContent('1');
		expect(point(1)).toHaveTextContent('2');
		expect(point(9)).toHaveTextContent('');
	});

	it('until four points it says how many are left', async () => {
		render(Harness);
		await press(1);
		expect(screen.getByText('Ещё 3 точки')).toBeInTheDocument();
		await press(5, 9);
		expect(screen.getByText('Ещё 1 точка')).toBeInTheDocument();
		expect(screen.queryByText('Ключ готов')).toBeNull();
	});

	it('«Отменить шаг» takes the last point back, «Сбросить» empties the pattern', async () => {
		render(Harness);
		await press(1, 3, 6, 9);
		await userEvent.click(screen.getByRole('button', { name: 'Отменить шаг' }));
		expect(out()).toBe('1236');
		expect(point(9)).toHaveAttribute('aria-pressed', 'false');
		await userEvent.click(screen.getByRole('button', { name: 'Сбросить' }));
		expect(out()).toBe('');
		expect(screen.getByRole('button', { name: 'Отменить шаг' })).toBeDisabled();
		expect(screen.getByRole('button', { name: 'Сбросить' })).toBeDisabled();
	});

	it('shows a pattern it is given', () => {
		render(Harness, { value: '1596' });
		expect(screen.getByText('1 · 5 · 9 · 6')).toBeInTheDocument();
		expect(point(6)).toHaveTextContent('4');
	});

	it('disabled: nothing can be pressed', async () => {
		render(Harness, { value: '1596', disabled: true });
		expect(point(2)).toBeDisabled();
		expect(screen.getByRole('button', { name: 'Сбросить' })).toBeDisabled();
		expect(out()).toBe('1596');
	});
});
