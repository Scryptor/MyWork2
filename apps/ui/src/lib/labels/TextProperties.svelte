<script lang="ts">
	import Bold from '@lucide/svelte/icons/bold';
	import Italic from '@lucide/svelte/icons/italic';
	import Underline from '@lucide/svelte/icons/underline';
	import AlignLeft from '@lucide/svelte/icons/align-left';
	import AlignCenter from '@lucide/svelte/icons/align-center';
	import AlignRight from '@lucide/svelte/icons/align-right';
	import Select from '#lib/ui/Select.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import { matchShortcut } from '#lib/design/hotkeys.svelte.js';
	import NumberField from './NumberField.svelte';
	import { optionsOf } from './forms.js';
	import { formatRuns, editText, runAt, textOf, type Run, type Layer } from './editor.js';
	import type { LabelDocument } from './document.svelte.js';

	let { doc, fonts, layer }: { doc: LabelDocument; fonts: Record<string, string>; layer: Layer } =
		$props();
	let area = $state<HTMLTextAreaElement | null>(null);
	const runs = $derived(layer.runs ?? []);
	let start = $state(0),
		end = $state(0);
	const run = $derived(runAt(runs, start));
	const keys = [
		{ key: 'bold', name: 'Жирный', icon: Bold, hotkey: 'Mod+B' },
		{ key: 'italic', name: 'Курсив', icon: Italic, hotkey: 'Mod+I' },
		{ key: 'underline', name: 'Подчёркивание', icon: Underline, hotkey: 'Mod+U' }
	] as const;
	const align = [
		{ value: 'left', icon: AlignLeft, title: 'По левому краю' },
		{ value: 'center', icon: AlignCenter, title: 'По центру' },
		{ value: 'right', icon: AlignRight, title: 'По правому краю' }
	];
	function selection() {
		if (!area) return;
		start = area.selectionStart;
		end = area.selectionEnd;
	}
	function format(patch: Partial<Run>) {
		selection();
		doc.update({ runs: formatRuns(runs, start, end, patch) });
	}
	function shortcuts(e: KeyboardEvent) {
		const k = keys.find((k) => matchShortcut(e, k.hotkey));
		if (!k || e.repeat) return;
		e.preventDefault();
		e.stopPropagation();
		format({ [k.key]: !run[k.key] });
	}
	$effect(() => {
		const node = area;
		if (!node) return;
		const events = ['select', 'keyup', 'pointerup', 'input', 'blur'];
		for (const event of events) node.addEventListener(event, selection);
		node.addEventListener('keydown', shortcuts);
		return () => {
			for (const event of events) node.removeEventListener(event, selection);
			node.removeEventListener('keydown', shortcuts);
		};
	});
</script>

<Textarea
	label="Надпись"
	minRows={3}
	bind:ref={area}
	bind:value={() => textOf(runs), (v) => doc.update({ runs: editText(runs, v) }, 'text')}
/>
<div class="lbl-muted">
	{start === end
		? 'Стиль всей надписи. Выделите текст для отдельного оформления.'
		: 'Стиль выделенного текста'}
</div>
<div class="font">
	<Select
		label="Шрифт"
		items={optionsOf(fonts)}
		bind:value={
			() => run.font ?? 'sans',
			(v) => {
				if (v) format({ font: v });
			}
		}
	/>
	<NumberField
		errors={doc.invalidFields}
		label="Кегль, пт"
		min={1}
		max={144}
		value={run.size ?? 9}
		onchange={(v) => {
			if (v !== null) format({ size: v });
		}}
	/>
</div>
<div class="lbl-row lbl-between">
	<div>
		{#each keys as k (k.key)}
			<IconButton
				icon={k.icon}
				label={k.name}
				shortcut={k.hotkey}
				pressed={!!run[k.key]}
				onclick={() => format({ [k.key]: !run[k.key] })}
			/>
		{/each}
	</div>
	<div>
		{#each align as a (a.value)}
			<IconButton
				icon={a.icon}
				label={a.title}
				pressed={(layer.align ?? 'left') === a.value}
				onclick={() => doc.update({ align: a.value })}
			/>
		{/each}
	</div>
</div>
<Checkbox
	label="Авторазмер блока"
	bind:checked={() => !!layer.auto, (v) => doc.update({ auto: v })}
/>
<NumberField
	errors={doc.invalidFields}
	label="Межстрочный интервал"
	value={layer.line ?? 1.15}
	min={0.8}
	max={3}
	onchange={(v) => {
		if (v !== null) doc.update({ line: v }, 'line');
	}}
/>

<style>
	.font {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(4rem, 30%);
		gap: var(--space-2);
		align-items: start;
	}
</style>
