<script lang="ts">
	import { onDestroy, onMount, untrack, type Snippet } from 'svelte';
	import Printer from '@lucide/svelte/icons/printer';
	import ChevronLeft from '@lucide/svelte/icons/chevron-left';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import type { LabelSource } from '$api/LabelSource';
	import type { LabelJob } from '$api/LabelJob';
	import type { LabelPreview } from '$api/LabelPreview';
	import type { LabelRequest } from '$api/LabelRequest';
	import { registerHotkey } from '#lib/design/hotkeys.svelte.js';
	import { sessionGuard, uncertainWrite } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import QuantityInput from '#lib/ui/QuantityInput.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Raster from './Raster.svelte';
	import Receipt from './Receipt.svelte';
	import { Preview } from './preview.svelte.js';
	import { paperSize } from './forms.js';
	import { sendSnapshot, failure, type Station } from './printers.svelte.js';
	import { rollDetails } from './rolls.js';

	let {
		station,
		source,
		issue = '',
		disabled = false,
		allowPrint = true,
		zoom = 1,
		dialog = false,
		overlay,
		initialCopies = 1,
		onissues,
		onsent,
		actions
	}: {
		station: Station;
		source: LabelSource;
		issue?: string;
		disabled?: boolean;
		allowPrint?: boolean;
		zoom?: number;
		dialog?: boolean;
		overlay?: Snippet<[LabelPreview | null]>;
		initialCopies?: number;
		onissues?: (issues: string[]) => void;
		onsent?: (job: LabelJob) => void;
		actions?: Snippet;
	} = $props();
	const view = new Preview();
	const same = sessionGuard();
	let copies = $state(untrack(() => (source.kind === 'cells' ? 1 : initialCopies)));
	let invalid = $state(false);
	let sending = $state(false);
	let error = $state('');
	let receipt = $state.raw<LabelJob | null>(null);
	let refresh = $state(0);
	let previewKey = $state('');
	let sentKey = $state('');
	let live = true;
	const probe = $derived(source.kind === 'form' && source.spec.template === 'probe');
	const layoutSize = $derived.by(() => {
		if (source.kind !== 'form') return paperSize(station.paper, source.portrait);
		const orientation = source.spec.values.orientation;
		return orientation === 'landscape' || orientation === 'portrait'
			? paperSize(station.paper, orientation === 'portrait')
			: { width: station.paper.width_mm, height: station.paper.height_mm };
	});
	const key = $derived(
		JSON.stringify({
			source,
			profile: station.paper,
			printer: station.target,
			copies
		} satisfies LabelRequest)
	);
	const aspect = $derived(
		view.page ? view.page.width / view.page.height : layoutSize.width / layoutSize.height
	);
	const current = $derived(previewKey === key && !invalid && !issue && !disabled);
	const canPrint = $derived(
		allowPrint &&
			station.ready &&
			(!probe || station.local) &&
			view.canPrint &&
			current &&
			!sending &&
			sentKey !== key
	);
	const page = $derived(view.page);
	const rejected = $derived(view.error ? [view.error] : (page?.blockers ?? []));
	const total = $derived(page ? page.total * page.copies : 0);
	$effect(() => {
		const reasons = rejected;
		untrack(() => onissues?.(reasons));
	});
	$effect(() => {
		const k = key;
		void refresh;
		const bad = !!issue || invalid;
		untrack(() => {
			view.invalidate(!!overlay && !bad);
			previewKey = '';
			error = '';
			sentKey = '';
		});
		if (bad) return;
		const timer = setTimeout(
			() => {
				previewKey = k;
				void view.load(JSON.parse(k) as LabelRequest);
			},
			overlay ? 80 : 160
		);
		return () => clearTimeout(timer);
	});
	async function print() {
		const p = station.selected;
		if (!canPrint || !p || !page || !same()) return;
		const token = page.token,
			snapshot = key;
		sending = true;
		error = '';
		try {
			const job = await sendSnapshot(
				p,
				token,
				probe,
				() => live && key === snapshot && current && station.ready && view.page?.token === token
			);
			if (!live || !same()) return;
			receipt = job;
			sentKey = snapshot;
			if (key === snapshot) onsent?.(job);
		} catch (e) {
			if (!live || !same()) return;
			error = uncertainWrite(e)
				? failure(e) + ' Проверьте историю перед новой отправкой.'
				: failure(e);
			sentKey = snapshot;
			void station.refresh();
		} finally {
			sending = false;
		}
	}
	onMount(() => {
		if (!dialog)
			return registerHotkey(
				'Mod+Enter',
				(e) => {
					if (!e.repeat) void print();
				},
				{ allowInFields: true, when: () => canPrint }
			);
	});
	onDestroy(() => {
		live = false;
		view.dispose();
	});
</script>

<section class="stage" aria-label="Предпросмотр этикетки">
	<div class="bar">
		<strong>Предпросмотр</strong>
		<span class="num"
			>{rollDetails(station.paper, station.selected?.system)}{page
				? ' · ' + page.width + ' × ' + page.height + ' тч.'
				: ''}</span
		>
	</div>
	<div class="mat" class:editing={!!overlay} aria-busy={view.busy}>
		<div class="zoom" style:width={zoom * 100 + '%'}>
			<div class="paper" style:aspect-ratio={aspect} style:--aspect={aspect} style:--scale={zoom}>
				{#if page}
					<div class="ink" class:faded={!current || view.busy}>
						<Raster png={page.png} alt={page.title} />
					</div>
				{:else if !overlay}
					<div class="empty" aria-hidden="true">
						{issue || (view.busy ? 'Подготовка…' : view.error ? 'Проверьте поля' : '')}
					</div>
				{/if}
				{@render overlay?.(page)}
			</div>
		</div>
	</div>
	{#if page && page.total > 1}
		<div class="pages">
			<Button
				size="sm"
				icon={ChevronLeft}
				aria-label="Предыдущая этикетка"
				disabled={page.index === 0 || view.busy || !current}
				onclick={() => void view.go(page!.index - 1)}>Назад</Button
			>
			<span class="num" aria-live="polite">{page.index + 1} из {page.total}</span>
			<Button
				size="sm"
				iconEnd={ChevronRight}
				aria-label="Следующая этикетка"
				disabled={page.index >= page.total - 1 || view.busy || !current}
				onclick={() => void view.go(page!.index + 1)}>Далее</Button
			>
		</div>
	{/if}
	{#if page?.codes.length}<div class="code">
			Код на этикетке <bdi>{page.codes.join(' · ')}</bdi>
		</div>{/if}
	{#if view.error}<Callout tone="danger">{view.error}</Callout>{/if}
	{#if issue && overlay}<div class="hint">{issue}</div>{/if}
	{#each page?.blockers ?? [] as warning, i (i)}<Callout tone="danger">{warning}</Callout>{/each}
	{#each page?.warnings ?? [] as warning, i (i)}<Callout tone="warning">{warning}</Callout>{/each}
	{#if allowPrint}
		<div class="order" data-label-print tabindex="-1">
			{#if source.kind !== 'cells'}<div class="qty">
					<QuantityInput
						label="Копий"
						min={1}
						max={source.kind === 'orders' ? 99 : 999}
						strict
						bind:invalid
						bind:value={copies}
						disabled={sending}
					/>
				</div>{/if}
			{#if page && current}<span class="count num"
					>{page.total > 1 ? page.total + ' × ' + page.copies + ' = ' : ''}{total} шт.</span
				>{/if}
			<Button
				variant="primary"
				icon={Printer}
				disabled={!canPrint}
				busy={sending}
				onclick={() => void print()}
				>{station.selected?.emulator
					? 'В эмулятор'
					: probe
						? 'Печатать пробу'
						: 'Напечатать'}</Button
			>
		</div>
		{#if probe && !station.local}<div class="hint">
				Пробу можно напечатать на компьютере с принтером.
			</div>{/if}
		{#if station.selected?.emulator}<div class="hint">
				Эмулятор проверит задание без расхода ленты.
			</div>{/if}
	{/if}
	{#if error}<Callout tone="warning">{error}</Callout>{/if}
	{#if receipt}{#key receipt.id}<Receipt job={receipt} />{/key}{/if}
	<div class="extras">
		{@render actions?.()}
		{#if sentKey === key || view.error}<Button
				variant="ghost"
				size="sm"
				onclick={() => {
					refresh++;
					receipt = null;
				}}>{error || view.error ? 'Обновить предпросмотр' : 'Подготовить ещё раз'}</Button
			>{/if}
	</div>
</section>

<style>
	.stage {
		width: 100%;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
		align-self: start;
		overflow-wrap: anywhere;
	}
	.bar,
	.pages,
	.order,
	.extras {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.bar {
		justify-content: space-between;
	}
	.bar span,
	.code,
	.hint {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.mat {
		overflow: auto;
		overscroll-behavior: contain;
		padding: var(--space-6);
		background-color: var(--surface-3);
		background-image: radial-gradient(var(--border-strong) 1px, transparent 1px);
		background-size: var(--space-3) var(--space-3);
		border-radius: var(--radius-md);
		border: 1px solid var(--border);
		max-height: 58dvh;
	}
	.zoom {
		margin-inline: auto;
	}
	.paper {
		position: relative;
		width: 100%;
		margin: auto;
		max-width: calc(42dvh * var(--aspect) * var(--scale));
		background: var(--qr-background);
		box-shadow:
			var(--shadow-md),
			0 0 0 1px var(--border-strong);
		border-radius: var(--radius-sm);
	}
	.paper::before,
	.paper::after {
		position: absolute;
		content: '';
		pointer-events: none;
	}
	.paper::before {
		top: calc(-1 * var(--space-3));
		left: 0;
		right: 0;
		height: var(--space-1);
		background: repeating-linear-gradient(to right, var(--text-3) 0 1px, transparent 1px 5%);
	}
	.paper::after {
		left: calc(-1 * var(--space-3));
		top: 0;
		bottom: 0;
		width: var(--space-1);
		background: repeating-linear-gradient(to bottom, var(--text-3) 0 1px, transparent 1px 10%);
	}
	.ink,
	.empty {
		position: absolute;
		inset: 0;
	}
	.ink {
		overflow: hidden;
		border-radius: inherit;
	}
	.ink.faded {
		opacity: 0.55;
	}
	.empty {
		display: grid;
		place-items: center;
		text-align: center;
		color: var(--qr-ink);
		opacity: 0.65;
		font-size: var(--text-md);
	}
	.pages {
		justify-content: center;
	}
	.order {
		align-items: flex-end;
	}
	.qty {
		width: 7.9rem;
		max-width: 100%;
		margin-inline-end: auto;
	}
	.count {
		align-self: flex-end;
		line-height: var(--control-md);
		font-size: var(--text-sm);
		font-weight: 600;
	}
	.code bdi {
		margin-left: var(--space-1);
		color: var(--text);
		font-family: var(--font-mono);
	}
	.extras:empty {
		display: none;
	}
	:global([data-width='xs']) .mat {
		padding: var(--space-4);
	}
	:global([data-width='xs']) .qty {
		width: 7rem;
	}
	:global([data-width='xs']) .count {
		flex-basis: 100%;
		order: 3;
		line-height: var(--leading-tight);
	}
</style>
