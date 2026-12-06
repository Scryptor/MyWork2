import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Chart from './Chart.svelte';

type ChartEvent = { componentType: string; dataIndex: number };
const { events } = vi.hoisted(() => ({ events: new Map<string, (event: ChartEvent) => void>() }));

vi.mock('echarts/core', () => ({
	use: vi.fn(),
	init: () => ({
		on: (name: string, handler: (event: ChartEvent) => void) => events.set(name, handler),
		convertToPixel: (_axis: unknown, index: number) => 40 + index * 30,
		setOption: vi.fn(),
		dispose: vi.fn()
	})
}));

const props = {
	label: 'Динамика по дням',
	categories: ['10.01', '11.01', '12.01'],
	reportTimeline: {
		profit: { name: 'Прибыль', values: [30, 0, 0] },
		costs: { name: 'Затраты', values: [10, 0, 0] },
		revenue: { name: 'Выручка', values: [40, 0, 0] }
	},
	format: String,
	selectablePoints: [true, false, true]
};

describe('report date selection', () => {
	beforeEach(() => {
		vi.stubGlobal(
			'ResizeObserver',
			class {
				observe() {}
				disconnect() {}
			}
		);
	});

	afterEach(() => {
		events.clear();
		vi.unstubAllGlobals();
	});

	it('selects an issued date with a zero amount by keyboard and skips empty dates', async () => {
		const onpointselect = vi.fn();
		render(Chart, { ...props, selectedPoint: 0, onpointselect });
		const first = screen.getByRole('button', { name: /10\.01/, pressed: true });
		const zero = screen.getByRole('button', { name: /12\.01/, pressed: false });
		expect(screen.queryByRole('button', { name: /11\.01/ })).toBeNull();
		first.focus();
		await userEvent.keyboard('{ArrowRight}');
		expect(zero).toHaveFocus();
		await userEvent.keyboard('{Enter}');
		expect(onpointselect).toHaveBeenCalledWith(2);
		await fireEvent.click(first);
		expect(onpointselect).toHaveBeenLastCalledWith(0);
	});

	it('opens a bar or revenue marker on click while hovering only displays the chart tooltip', () => {
		const onpointselect = vi.fn();
		render(Chart, { ...props, onpointselect });
		events.get('mouseover')?.({ componentType: 'series', dataIndex: 0 });
		events.get('click')?.({ componentType: 'series', dataIndex: 1 });
		expect(onpointselect).not.toHaveBeenCalled();
		events.get('click')?.({ componentType: 'series', dataIndex: 0 });
		events.get('click')?.({ componentType: 'series', dataIndex: 2 });
		expect(onpointselect.mock.calls).toEqual([[0], [2]]);
		expect(screen.getByRole('button', { name: /12\.01/ })).toHaveFocus();
	});
});
