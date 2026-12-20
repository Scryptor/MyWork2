<!-- Выбор «По заказу» оставляет решение серверу в момент приёма платежа. -->
<script lang="ts">
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Select from '#lib/ui/Select.svelte';
	let {
		point = $bindable(null),
		fallback,
		disabled = false,
		error
	}: {
		point: number | null;
		fallback: number | null;
		disabled?: boolean;
		error?: string;
	} = $props();
	const original = $derived(
		fallback === null ? undefined : app.points.find((p) => p.id === fallback)
	);
	const automatic = $derived(
		fallback === null ? ru.order.noPoint : (original?.name ?? 'По заказу')
	);
	const archived = $derived(point === null && original?.archived);
	const invalid = $derived(
		point !== null && point !== 0 && !app.activePoints.some((p) => p.id === point)
	);
</script>

{#if app.cashSupported && (app.points.length || point !== null)}
	<Select
		label="Точка оплаты"
		{disabled}
		items={[
			{ value: -1, label: 'По заказу · ' + automatic },
			{ value: 0, label: ru.order.noPoint },
			...app.activePoints.map((p) => ({ value: p.id, label: p.name }))
		]}
		bind:value={() => point ?? -1, (v) => (point = v === -1 ? null : v)}
		error={error ??
			(archived
				? `Точка заказа в архиве. Выберите действующую точку или «${ru.order.noPoint}»`
				: invalid
					? 'Выберите действующую точку'
					: undefined)}
	/>
{/if}
