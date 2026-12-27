<!-- Поле живёт за пределами списка PNG. Новый ответ Typst меняет только
     привязку и пример, не каретку, выделение или прокрутку длинного текста. -->
<script lang="ts">
	import { getContext, onMount, tick } from 'svelte';
	import type { EditorPage } from '$api/EditorPage';
	import type { EditorRegion } from '$api/EditorRegion';
	import { ru } from '#lib/i18n/ru.js';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import type { SheetDraft } from './sheet-draft.svelte.js';
	import { SHEET_TEXT, type SheetText, type TextTarget } from './sheet-text.js';
	import TermsButtons from './TermsButtons.svelte';

	let {
		target,
		draft,
		viewport,
		anchor,
		src
	}: {
		target: TextTarget;
		draft: SheetDraft;
		viewport: HTMLDivElement;
		anchor?: { paper: HTMLDivElement; page: EditorPage; region: EditorRegion };
		src?: string;
	} = $props();
	const tools = getContext<SheetText>(SHEET_TEXT);
	const t = ru.templates;
	const terms = $derived(draft.terms);
	const label = $derived(
		terms
			? terms.group === 'intake'
				? ru.settings.intakeTerms
				: ru.settings.issueTerms
			: target.part === 'text'
				? t.sheetSource
				: target.part === 'label'
					? t.rowLabel
					: target.part === 'value'
						? t.rowValue
						: target.part === 'signature_left'
							? t.sheetPart.signature_left
							: t.sheetPart.signature_right
	);
	const value = $derived(terms?.value.text ?? target.source);
	const multiline = $derived(!!terms || target.part === 'value' || target.part === 'text');
	let panel = $state<HTMLDivElement>();
	let input = $state<HTMLInputElement | null>(null);
	let textarea = $state<HTMLTextAreaElement | null>(null);
	function change(text: string) {
		if (terms) draft.stageTerms({ group: terms.group, value: { ...terms.value, text } });
		else tools.change(target, text);
	}

	// Центрируем по фрагменту в выбранной копии. Края при увеличении
	// вычисляются в координатах прокручиваемого листа, включая другие страницы.
	$effect(() => {
		const box = panel;
		const spot = anchor;
		if (!box) return;
		let frame: number;
		const place = () => {
			// Верхняя панель и число страниц могут поменяться в том же кадре.
			// Если фокус ушёл в свойства, не перехватываем прокрутку у пользователя.
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => {
				const field = textarea ?? input;
				if (field && document.activeElement === field)
					field.scrollIntoView({ block: 'nearest', inline: 'nearest' });
			});
			if (!box.clientWidth || !viewport.clientWidth) return;
			const limit = (v: number, max: number) => Math.max(0, Math.min(v, max));
			if (!spot) {
				box.style.left = viewport.scrollLeft + 'px';
				box.style.top = viewport.scrollTop + 'px';
				return;
			}
			const { paper, page, region } = spot;
			const area = viewport.getBoundingClientRect();
			const image = paper.getBoundingClientRect();
			const r = region.rect_mm;
			const x =
				image.left -
				area.left +
				viewport.scrollLeft +
				((r.x + r.width / 2) * image.width) / page.width_mm;
			const y = image.top - area.top + viewport.scrollTop + (r.y * image.height) / page.height_mm;
			const left = limit(
				x - box.offsetWidth / 2,
				Math.max(image.width, viewport.clientWidth) - box.offsetWidth
			);
			const top = limit(y, paper.offsetTop + image.height - box.offsetHeight);
			box.style.left = left + 'px';
			box.style.top = top + 'px';
		};
		place();
		const resize = new ResizeObserver(place);
		resize.observe(box);
		resize.observe(viewport);
		if (spot) resize.observe(spot.paper);
		return () => {
			cancelAnimationFrame(frame);
			resize.disconnect();
		};
	});
	onMount(() => {
		void tick().then(() => {
			const field = textarea ?? input;
			if (!field?.isConnected || draft.asking) return;
			field.focus({ preventScroll: true });
			field.scrollIntoView({ block: 'nearest', inline: 'nearest' });
		});
	});
</script>

<div class="inline" class:terms={!!terms} bind:this={panel}>
	{#if multiline}
		<Textarea
			{label}
			bind:ref={textarea}
			minRows={terms ? 5 : 2}
			maxRows={terms ? 10 : 5}
			disabled={draft.saving}
			bind:value={() => value, change}
		/>
	{:else}
		<TextInput
			{label}
			bind:ref={input}
			autocomplete="off"
			disabled={draft.saving}
			bind:value={() => value, change}
		/>
	{/if}
	{#if !terms && target.hasFields && src && anchor}
		{@const r = anchor.region.rect_mm}
		<span>{t.sheetResult}</span>
		<svg
			role="img"
			aria-label={t.sheetResult}
			viewBox="{r.x} {r.y} {r.width} {r.height}"
			style:aspect-ratio="{r.width} / {r.height}"
		>
			<image
				href={src}
				width={anchor.page.width_mm}
				height={anchor.page.height_mm}
				preserveAspectRatio="none"
			/>
		</svg>
	{/if}
	{#if !terms && target.groups.length}
		<TermsButtons template={draft.template} part={target.part} row={target.row} />
	{/if}
</div>

<style>
	.inline {
		position: absolute;
		z-index: 1;
		box-sizing: border-box;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		width: min(26rem, calc(100% - var(--space-2)));
		padding: var(--space-2);
		background: var(--surface);
		border: 1px solid var(--accent);
		border-radius: var(--radius-md);
		box-shadow: var(--shadow-md);
		overflow-wrap: anywhere;
	}
	.terms {
		width: min(36rem, calc(100% - var(--space-2)));
	}
	span {
		font-size: var(--text-xs);
		color: var(--text-2);
	}
	svg {
		align-self: flex-start;
		width: auto;
		max-width: 100%;
		height: auto;
		max-height: 5rem;
		overflow: hidden;
	}
</style>
