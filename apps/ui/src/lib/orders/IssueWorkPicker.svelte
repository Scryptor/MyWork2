<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import ListPlus from '@lucide/svelte/icons/list-plus';
	import Plus from '@lucide/svelte/icons/plus';
	import Search from '@lucide/svelte/icons/search';
	import { display } from '#lib/design/prefs.svelte.js';
	import { countLabel, matchesQuery, normalizeSearch } from '#lib/format/index.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Popover from '#lib/ui/Popover.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';

	let {
		open = $bindable(false),
		value = $bindable(''),
		items,
		disabled
	}: {
		open: boolean;
		value: string;
		items: string[];
		disabled: boolean;
	} = $props();

	const t = ru.order;
	let query = $state('');
	let picker = $state<HTMLDivElement>();
	const matches = $derived(items.filter((item) => matchesQuery(item, query)));
	// Старые справочники содержат названия из нескольких строк. Отмечаем и снимаем
	// их целиком, не принимая отдельную строку такого названия за другую работу.
	const legacy = $derived(
		items
			.filter((item) => /[\r\n]/.test(item.trim()))
			.map((item) => item.split(/\r\n?|\n/).map(normalizeSearch))
			.sort((a, b) => b.length - a.length)
	);
	const works = $derived.by(() => {
		const lines = value.split(/\r\n?|\n/);
		if (!legacy.length) return lines;
		const keys = lines.map(normalizeSearch);
		const groups: string[] = [];
		for (let i = 0; i < lines.length;) {
			const match = legacy.find((parts) => parts.every((part, j) => keys[i + j] === part));
			const size = match?.length ?? 1;
			groups.push(lines.slice(i, i + size).join('\n'));
			i += size;
		}
		return groups;
	});
	const selected = $derived(new Set(works.map(normalizeSearch)));

	function show(next: boolean) {
		if (next) query = '';
		open = next;
	}

	function toggle(item: string) {
		if (disabled) return;
		const key = normalizeSearch(item);
		if (selected.has(key)) {
			value = works.filter((work) => normalizeSearch(work) !== key).join('\n');
		} else {
			value += (value && !value.endsWith('\n') ? '\n' : '') + item;
		}
	}

	function navigate(event: KeyboardEvent) {
		if (
			!open ||
			!picker ||
			event.isComposing ||
			!(event.target instanceof HTMLElement) ||
			!picker.contains(event.target)
		)
			return;
		if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
			event.preventDefault();
			event.stopPropagation();
			return;
		}
		if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
		const choices = Array.from(picker.querySelectorAll<HTMLElement>('input,button[aria-pressed]'));
		const current = choices.indexOf(event.target);
		if (current === -1) return;
		event.preventDefault();
		const step = event.key === 'ArrowDown' ? 1 : -1;
		choices[(current + step + choices.length) % choices.length]?.focus();
	}
</script>

<svelte:window onkeydowncapture={navigate} />

{#snippet results()}
	<div class="picker" bind:this={picker}>
		<TextInput
			type="search"
			ariaLabel={t.findWork}
			placeholder={t.findWork}
			autocomplete="off"
			bind:value={query}
			onenter={() => {
				if (matches[0]) toggle(matches[0]);
			}}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
			{#snippet suffix()}<span class="count">{countLabel(matches.length, t.workCount)}</span
				>{/snippet}
		</TextInput>
		<div class="choices">
			{#each matches as item (item)}
				{@const active = selected.has(normalizeSearch(item))}
				<button type="button" class="mw-option" aria-pressed={active} onclick={() => toggle(item)}>
					<span>{item}</span>
					{#if active}<Check size={16} aria-hidden="true" />{:else}<Plus
							size={16}
							aria-hidden="true"
						/>{/if}
				</button>
			{:else}
				<div class="mw-empty" role="status">{ru.common.nothingFound}</div>
			{/each}
		</div>
		<div class="done">
			<span>{t.chooseMultiple}</span>
			<Button variant="primary" size={display.phone ? 'md' : 'sm'} onclick={() => show(false)}
				>{t.worksDone}</Button
			>
		</div>
	</div>
{/snippet}

<span class="trigger">
	{#if display.phone}
		<Button
			icon={ListPlus}
			size="sm"
			variant="ghost"
			{disabled}
			aria-haspopup="dialog"
			aria-expanded={open}
			onclick={() => show(true)}>{t.workCatalog}</Button
		>
		<Dialog bind:open position="bottom" title={t.typicalWork}>{@render results()}</Dialog>
	{:else}
		<Popover
			bind:open={() => open, show}
			align="end"
			label={t.typicalWork}
			width="calc(var(--panel-width) - var(--space-2))"
		>
			{#snippet trigger(props)}
				<Button
					{...props}
					icon={ListPlus}
					iconEnd={ChevronDown}
					size="sm"
					variant="ghost"
					{disabled}>{t.workCatalog}</Button
				>
			{/snippet}
			{@render results()}
		</Popover>
	{/if}
</span>

<style>
	.trigger :global(button) {
		color: var(--accent-text);
		font-size: var(--text-sm);
	}
	.trigger :global(button[aria-expanded='true']) {
		background: var(--accent-soft);
	}
	.picker {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-height: 0;
		max-height: min(
			var(--bits-popover-content-available-height, 70dvh) - 2 * var(--space-4),
			var(--popup-max-height)
		);
	}
	.count,
	.done {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.count {
		white-space: nowrap;
	}
	.choices {
		overflow-y: auto;
		overscroll-behavior: contain;
		min-height: var(--control-lg);
		max-height: calc(5 * var(--row-height));
	}
	.choices button {
		width: 100%;
		text-align: left;
		min-height: var(--row-height);
		padding-block: var(--space-1);
		color: var(--text);
		background: var(--surface);
		border: none;
		font: inherit;
		overflow-wrap: anywhere;
	}
	.choices :global(svg) {
		flex: none;
		color: var(--text-3);
	}
	.choices button:hover,
	.choices button:focus-visible {
		background: var(--surface-3);
		outline-offset: calc(-1 * var(--space-0-5));
	}
	.choices button[aria-pressed='true'] {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.choices button[aria-pressed='true'] :global(svg) {
		color: var(--accent-text);
	}
	.done {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		border-top: 1px solid var(--border);
		padding-top: var(--space-2);
	}
	:global([data-width='xs']) .choices button {
		min-height: var(--touch-target);
	}
	:global([data-width='xs']) .picker,
	:global([data-width='xs']) .choices {
		max-height: 60dvh;
	}
</style>
