import type { EChartsCoreOption } from 'echarts/core';

export type ChartSeries = {
	name: string;
	values: number[];
	kind: 'bar' | 'line';
	tone: 1 | 2 | 3;
};

type NamedValues = Pick<ChartSeries, 'name' | 'values'>;
export type ReportTimeline = { revenue: NamedValues; profit: NamedValues; costs: NamedValues };

export type ChartInput = {
	categories: string[];
	series?: ChartSeries[];
	reportTimeline?: ReportTimeline;
	selectablePoints?: boolean[];
	horizontal?: boolean;
	format: (value: number) => string;
};

export type ChartColors = Record<1 | 2 | 3, string>;
export type ChartText = { color: string; muted: string; grid: string; surface: string };

function escapeHtml(s: string): string {
	return s
		.replaceAll('&', '&amp;')
		.replaceAll('<', '&lt;')
		.replaceAll('>', '&gt;')
		.replaceAll('"', '&quot;')
		.replaceAll("'", '&#39;');
}

type TooltipItem = {
	axisValueLabel?: string;
	seriesName?: string;
	value?: unknown;
	marker?: string;
};

/**
 * The ECharts option for a bar/line chart. Pure: colours come in as arguments (the caller reads the
 * `--chart-*` tokens), so the option holds no colour literal of its own.
 */
export function chartOption(
	input: ChartInput,
	colors: ChartColors,
	text: ChartText
): EChartsCoreOption {
	const { categories, series = [], reportTimeline, horizontal = false, format } = input;
	const category = {
		type: 'category' as const,
		data: categories,
		axisLine: { lineStyle: { color: text.grid } },
		axisTick: { show: false },
		axisLabel: { color: text.muted },
		...(horizontal ? { inverse: true } : {})
	};
	const value = {
		type: 'value' as const,
		...(reportTimeline ? { minInterval: 1, splitNumber: 4 } : {}),
		axisLabel: { color: text.muted, formatter: (v: number) => format(v) },
		splitLine: { lineStyle: { color: text.grid } }
	};
	return {
		animation: false,
		textStyle: { color: text.color },
		grid: {
			left: 8,
			right: reportTimeline ? 28 : 16,
			top: reportTimeline ? 24 : series.length > 1 ? 40 : 16,
			bottom: 8,
			outerBoundsMode: 'same',
			outerBoundsContain: 'axisLabel'
		},
		legend: {
			show: !reportTimeline && series.length > 1,
			top: 0,
			textStyle: { color: text.color }
		},
		tooltip: {
			trigger: 'axis',
			axisPointer: { type: horizontal ? 'shadow' : 'line' },
			textStyle: { color: text.color },
			formatter: (params: TooltipItem | TooltipItem[]) => {
				const items = Array.isArray(params) ? params : [params];
				if (items.length === 0) return '';
				const head = `<div>${escapeHtml(String(items[0]!.axisValueLabel ?? ''))}</div>`;
				const rows = items.map(
					(p) =>
						`<div>${p.marker ?? ''}${escapeHtml(String(p.seriesName ?? ''))}: <b>${escapeHtml(format(Number(p.value)))}</b></div>`
				);
				return head + rows.join('');
			}
		},
		xAxis: horizontal ? value : category,
		yAxis: horizontal ? category : value,
		series: reportTimeline
			? reportBars(reportTimeline, colors, text.surface, format, input.selectablePoints)
			: series.map((s) => {
					const color = colors[s.tone];
					return s.kind === 'bar'
						? { type: 'bar' as const, name: s.name, data: s.values, itemStyle: { color } }
						: {
								type: 'line' as const,
								name: s.name,
								data: s.values,
								itemStyle: { color },
								lineStyle: { color },
								symbolSize: 6
							};
				})
	};
}

/** При убытке затраты видны над нулём, а прибыль под ним. Метка остаётся на уровне выручки. */
function reportBars(
	timeline: ReportTimeline,
	colors: ChartColors,
	surface: string,
	format: ChartInput['format'],
	selectablePoints?: boolean[]
) {
	const { profit, costs, revenue } = timeline;
	const bar = (metric: NamedValues, color: string) => ({
		type: 'bar' as const,
		name: metric.name,
		data: metric.values,
		stack: 'report',
		barMaxWidth: 96,
		itemStyle: { color }
	});
	const showRevenue = (index: number) =>
		selectablePoints?.[index] || profit.values[index] !== 0 || costs.values[index] !== 0;
	return [
		bar(profit, colors[3]),
		bar(costs, colors[2]),
		{
			type: 'scatter' as const,
			name: revenue.name,
			data: revenue.values,
			z: 4,
			symbol: 'rect',
			symbolSize: (_value: number, p: { dataIndex: number }) =>
				(profit.values[p.dataIndex] ?? 0) < 0 ? [12, 3] : 0,
			itemStyle: { color: colors[1], opacity: 1 },
			label: {
				show: true,
				position: 'top',
				color: colors[1],
				fontWeight: 600,
				textBorderColor: surface,
				textBorderWidth: 3,
				formatter: (p: { dataIndex: number; value: number }) =>
					showRevenue(p.dataIndex) ? format(p.value) : ''
			},
			labelLayout: { hideOverlap: true }
		}
	];
}
