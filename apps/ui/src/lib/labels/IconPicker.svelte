<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import { labelIcons } from '#lib/api/labels.js';
	import type { LabelIcon } from '$api/LabelIcon';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Raster from './Raster.svelte';
	import { failure } from './printers.svelte.js';
	let {
		value,
		onpick,
		optional = false
	}: { value: string; onpick: (icon: string) => void; optional?: boolean } = $props();
	let open = $state(false),
		query = $state(''),
		offset = $state(0),
		error = $state(''),
		busy = $state(false);
	let icons = $state.raw<LabelIcon[]>([]);
	let chosen = $state.raw<LabelIcon | null>(null);
	$effect(() => {
		const id = value;
		chosen = null;
		if (!id) return;
		const c = new AbortController();
		void labelIcons(id, 0, c.signal)
			.then((list) => {
				if (!c.signal.aborted) chosen = list.find((i) => i.id === id) ?? null;
			})
			.catch(() => {});
		return () => c.abort();
	});
	$effect(() => {
		if (!open) return;
		const q = query.trim(),
			start = offset;
		const c = new AbortController();
		busy = true;
		error = '';
		const timer = setTimeout(
			() =>
				void labelIcons(q, start, c.signal)
					.then((list) => {
						if (!c.signal.aborted) icons = list;
					})
					.catch((e) => {
						if (!c.signal.aborted) error = failure(e);
					})
					.finally(() => {
						if (!c.signal.aborted) busy = false;
					}),
			120
		);
		return () => {
			clearTimeout(timer);
			c.abort();
		};
	});
</script>

<div class="line">
	{#if chosen}<div class="sample"><Raster png={chosen.png} alt={chosen.title} /></div>{/if}
	<Button
		icon={Search}
		onclick={() => {
			open = true;
			query = '';
			offset = 0;
		}}>{value ? 'Сменить значок' : 'Выбрать значок'}</Button
	>
	{#if value && optional}<Button variant="ghost" onclick={() => onpick('')}>Убрать</Button>{/if}
</div>
<Dialog bind:open title="Значок" size="lg">
	<TextInput
		label="Поиск значков"
		placeholder="Микросхема, плата, USB…"
		type="search"
		maxlength={100}
		bind:value={
			() => query,
			(v) => {
				query = v;
				offset = 0;
			}
		}
	/>
	<div class="line shortcuts">
		{#each ['электроника', 'микросхема', 'плата', 'разъём', 'инструмент'] as text (text)}
			<Button
				variant="ghost"
				size="sm"
				onclick={() => {
					query = text;
					offset = 0;
				}}>{text}</Button
			>
		{/each}
	</div>
	{#if error}<p role="alert">{error}</p>{:else if !icons.length && !busy}<p>
			Нет значков. Попробуйте другое слово.
		</p>{/if}
	<div class="icons" aria-busy={busy}>
		{#each icons as icon (icon.id)}
			<button
				type="button"
				disabled={busy}
				aria-pressed={value === icon.id}
				title={icon.title}
				onclick={() => {
					onpick(icon.id);
					open = false;
				}}
			>
				<div class="sample"><Raster png={icon.png} alt="" /></div>
				<span>{icon.title}</span>
			</button>
		{/each}
	</div>
	{#snippet footer()}
		<Button disabled={busy || offset === 0} onclick={() => (offset -= 48)}>Назад</Button>
		<Button disabled={busy || icons.length < 48} onclick={() => (offset += 48)}>Далее</Button>
	{/snippet}
</Dialog>

<style>
	.line {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.shortcuts {
		margin-block: var(--space-2);
	}
	.icons {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(5.8rem, 1fr));
		gap: var(--space-1);
	}
	.sample {
		background: var(--qr-background);
		padding: var(--space-1);
		border-radius: var(--radius-sm);
		width: 2.6rem;
		height: 2.6rem;
	}
	button {
		padding: var(--space-2);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		color: var(--text);
		font-size: var(--text-sm);
		display: grid;
		place-items: center;
		gap: var(--space-1);
		cursor: pointer;
	}
	button:hover,
	button[aria-pressed='true'] {
		background: var(--accent-soft);
		border-color: var(--accent);
	}
	span {
		display: block;
		max-width: 100%;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
