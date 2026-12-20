<script lang="ts">
	import { formatMoney } from '#lib/format/money.js';
	import { Chart, DateRangePicker } from '#lib/ui/index.js';
	import type { PeriodKind } from '#lib/ui/period.js';

	let reportPeriod = $state<{ kind: PeriodKind; from: string | null; to: string | null }>({
		kind: 'month',
		from: null,
		to: null
	});
</script>

<h3>Столбики и линия</h3>
<Chart
	label="Выручка, затраты и прибыль по месяцам"
	categories={['Авг', 'Сен', 'Окт', 'Ноя']}
	series={[
		{
			name: 'Выручка',
			values: [420_000_00, 515_000_00, 480_000_00, 560_000_00],
			kind: 'bar',
			tone: 1
		},
		{
			name: 'Затраты',
			values: [260_000_00, 300_000_00, 290_000_00, 320_000_00],
			kind: 'bar',
			tone: 2
		},
		{
			name: 'Прибыль',
			values: [160_000_00, 215_000_00, 190_000_00, 240_000_00],
			kind: 'line',
			tone: 3
		}
	]}
	format={formatMoney}
/>
<h3>Горизонтальные столбики</h3>
<Chart
	label="Выручка по видам работ"
	categories={['Замена экрана', 'Замена батареи', 'Диагностика', 'Чистка']}
	series={[
		{
			name: 'Выручка',
			values: [210_000_00, 120_000_00, 60_000_00, 35_000_00],
			kind: 'bar',
			tone: 1
		}
	]}
	format={formatMoney}
	horizontal
	height={220}
/>
<h3>Выбор диапазона дат</h3>
<DateRangePicker
	{...reportPeriod}
	today="2026-11-25"
	onchange={(kind, from, to) => (reportPeriod = { kind, from, to })}
/>
