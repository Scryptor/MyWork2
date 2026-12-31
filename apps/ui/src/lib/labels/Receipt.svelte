<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import type { LabelJob } from '$api/LabelJob';
	import { labelHistory } from '#lib/api/labels.js';
	import Callout from '#lib/ui/Callout.svelte';
	import { stage, active } from './printers.svelte.js';
	let { job }: { job: LabelJob } = $props();
	let current = $state.raw(untrack(() => job));
	let lost = $state(false);
	onMount(() => {
		const controller = new AbortController();
		let tick: ReturnType<typeof setTimeout>;
		async function check() {
			if (controller.signal.aborted || !active(current)) return;
			try {
				const rows = await labelHistory(controller.signal);
				const updated = rows.find((row) => row.id === current.id);
				if (!updated) return;
				current = updated;
				lost = false;
			} catch {
				lost = true;
			}
			if (!controller.signal.aborted && active(current))
				tick = setTimeout(check, lost ? 4000 : 1600);
		}
		if (active(current)) tick = setTimeout(check, 700);
		return () => {
			controller.abort();
			clearTimeout(tick);
		};
	});
</script>

<Callout
	tone={lost || current.status === 'blocked'
		? 'warning'
		: active(current) || current.status === 'spooled'
			? 'info'
			: current.status === 'complete'
				? 'success'
				: 'danger'}
	title={stage(current)}
>
	{current.printer_name} · № {current.id} · {current.count} шт.
	{#if lost}Связь прервана. Проверьте историю перед повторной отправкой.
	{:else if current.status !== 'unknown' && current.reason && current.status !== 'complete'}{current.reason}{/if}
	{#if current.status === 'blocked'}После устранения причины продолжите задание в истории.{/if}
</Callout>
