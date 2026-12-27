// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { chartOption } from './chart.js';

const colors = { 1: '#aa0001', 2: '#aa0002', 3: '#aa0003' } as const;
const text = { color: '#bb0001', muted: '#bb0002', grid: '#bb0003', surface: '#bb0004' };
const format = (v: number) => `${v} ₽`;
const input = {
	categories: ['Янв', 'Фев'],
	series: [
		{ name: 'Выручка', values: [10, 20], kind: 'bar' as const, tone: 1 as const },
		{ name: 'Прибыль', values: [3, 5], kind: 'line' as const, tone: 3 as const }
	],
	format
};

type Opt = {
	series: {
		type: string;
		name: string;
		data: number[];
		itemStyle?: { color: string };
		lineStyle?: { color: string };
	}[];
	xAxis: { type: string; data?: string[] };
	yAxis: { type: string; data?: string[] };
	tooltip: { formatter: (p: unknown) => string };
};
const build = (extra: { horizontal?: boolean } = {}) =>
	chartOption({ ...input, ...extra }, colors, text) as unknown as Opt;

describe('chartOption', () => {
	it('bar and line series keep their type and take the tone colour', () => {
		const o = build();
		expect(o.series.map((s) => s.type)).toEqual(['bar', 'line']);
		expect(o.series[0]!.itemStyle?.color).toBe(colors[1]);
		expect(o.series[1]!.itemStyle?.color).toBe(colors[3]);
		expect(o.series[1]!.lineStyle?.color).toBe(colors[3]);
		expect(o.series[0]!.data).toEqual([10, 20]);
	});

	it('horizontal puts categories on the Y axis', () => {
		const v = build();
		expect(v.xAxis.type).toBe('category');
		expect(v.xAxis.data).toEqual(['Янв', 'Фев']);
		const h = build({ horizontal: true });
		expect(h.yAxis.type).toBe('category');
		expect(h.yAxis.data).toEqual(['Янв', 'Фев']);
		expect(h.xAxis.type).toBe('value');
	});

	it('the tooltip shows values through format', () => {
		const html = build().tooltip.formatter([
			{ axisValueLabel: 'Янв', seriesName: 'Выручка', value: 10, marker: '' },
			{ axisValueLabel: 'Янв', seriesName: 'Прибыль', value: 3, marker: '' }
		]);
		expect(html).toContain('10 ₽');
		expect(html).toContain('3 ₽');
		expect(html).toContain('Выручка');
	});

	it('the tooltip escapes names', () => {
		const html = build().tooltip.formatter([
			{ axisValueLabel: '<u>', seriesName: '<i>', value: 1, marker: '' }
		]);
		expect(html).toContain('&lt;u&gt;');
		expect(html).toContain('&lt;i&gt;');
		expect(html).not.toContain('<u>');
		expect(html).not.toContain('<i>');
	});

	it('has no colour literal other than the ones passed in', () => {
		const json = JSON.stringify(chartOption(input, colors, text));
		const found = json.match(/#[0-9a-fA-F]{3,8}\b|rgba?\(|hsla?\(/g) ?? [];
		const allowed = new Set([...Object.values(colors), ...Object.values(text)]);
		for (const f of found) expect(allowed.has(f)).toBe(true);
		expect(json).toContain(colors[1]);
		expect(json).toContain(text.grid);
	});
});

describe('report timeline', () => {
	const reportTimeline = {
		profit: { name: 'Прибыль', values: [70, -20, 0, -30] },
		costs: { name: 'Затраты', values: [30, 60, 0, 30] },
		revenue: { name: 'Выручка', values: [100, 40, 0, 0] }
	};
	const timeline = () =>
		chartOption(
			{ categories: ['01.12', '02.12', '03.12', '04.12'], series: [], reportTimeline, format },
			colors,
			text
		) as unknown as Omit<Opt, 'series'> & {
			series: (Opt['series'][number] & {
				stack?: string;
				data: number[];
				label?: { formatter: (p: { dataIndex: number; value: number }) => string };
				labelLayout?: { hideOverlap: boolean };
			})[];
		};

	it('stacks only profit and costs and preserves losses below zero', () => {
		const bars = timeline().series.filter((s) => s.type === 'bar');
		expect(bars).toHaveLength(2);
		expect(bars[0]).toMatchObject({
			name: 'Прибыль',
			data: [70, -20, 0, -30],
			itemStyle: { color: colors[3] }
		});
		expect(bars[1]).toMatchObject({
			name: 'Затраты',
			data: [30, 60, 0, 30],
			stack: bars[0]!.stack,
			itemStyle: { color: colors[2] }
		});
		expect(bars[0]!.stack).toBeTruthy();
	});

	it('anchors labels at the actual revenue even on loss days and skips empty dates', () => {
		const revenue = timeline().series.find((s) => s.name === 'Выручка');
		expect(revenue).toMatchObject({ type: 'scatter', data: [100, 40, 0, 0] });
		const labels = revenue!.data.map((value, dataIndex) =>
			revenue!.label!.formatter({ value, dataIndex })
		);
		expect(labels).toEqual(['100 ₽', '40 ₽', '', '0 ₽']);
		expect(revenue!.labelLayout?.hideOverlap).toBe(true);
	});

	it('keeps sparse periods legible with broad columns and four target intervals', () => {
		const chart = timeline();
		const bar = chart.series.find((s) => s.type === 'bar');
		expect(bar).toMatchObject({ barMaxWidth: 96 });
		expect(chart.yAxis).toMatchObject({ splitNumber: 4 });
	});

	it('marks issued dates with zero turnover so their orders can be selected', () => {
		const option = chartOption(
			{
				categories: ['01.12', '02.12'],
				reportTimeline: {
					profit: { name: 'Прибыль', values: [0, 0] },
					costs: { name: 'Затраты', values: [0, 0] },
					revenue: { name: 'Выручка', values: [0, 0] }
				},
				selectablePoints: [true, false],
				format
			},
			colors,
			text
		) as unknown as {
			series: { label?: { formatter: (p: { dataIndex: number; value: number }) => string } }[];
		};
		const label = option.series.find((s) => s.label)!.label!;
		expect(label.formatter({ dataIndex: 0, value: 0 })).toBe('0 ₽');
		expect(label.formatter({ dataIndex: 1, value: 0 })).toBe('');
	});

	it('keeps money axis ticks at least one kopeck apart for very small totals', () => {
		expect(timeline().yAxis).toMatchObject({ minInterval: 1 });
	});

	it('shows all original amounts for a loss date in the tooltip', () => {
		const chart = timeline();
		const html = chart.tooltip.formatter(
			chart.series.map((s) => ({
				axisValueLabel: '02.12',
				seriesName: s.name,
				value: s.data[1],
				dataIndex: 1
			}))
		);
		for (const expected of ['02.12', 'Прибыль', '-20 ₽', 'Затраты', '60 ₽', 'Выручка', '40 ₽']) {
			expect(html).toContain(expected);
		}
	});
});
