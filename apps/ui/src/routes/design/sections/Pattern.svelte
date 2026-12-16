<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import { patternText } from '#lib/orders/pattern.js';
	import { PatternField, PatternInput } from '#lib/ui/index.js';

	let grid = $state('');
	let empty = $state('');
	let given = $state('5:1,7,13,19,25');
</script>

<h3>Сетка</h3>
<p class="muted">
	Соедините не меньше четырёх точек. При движении от 1 к 3 программа добавит точку 2.
</p>
<PatternInput bind:value={grid} />
<p class="muted">Значение: {grid || 'пусто'}</p>

<h3>Поле</h3>
<p class="muted">
	У сеток 3×3, 4×4 и 5×5 отдельные рисунки. «Готово» сохраняет выбранный рисунок, «Отмена» оставляет
	прежний ключ.
</p>
<div class="grid">
	<PatternField
		label="Графический ключ"
		help={ru.help.intake.pattern}
		value={empty}
		onchange={(v) => (empty = v)}
	/>
	<PatternField label="Ключ задан" value={given} onchange={(v) => (given = v)} />
	<PatternField label="Ключ отключённый" value="1596" disabled onchange={() => {}} />
</div>
<p class="muted">Ключ задан: {patternText(given) || 'нет'}</p>

<style>
	.grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(16rem, 1fr));
		gap: var(--space-4);
		align-items: start;
		margin-bottom: var(--space-4);
	}
	.muted {
		color: var(--text-3);
	}
</style>
