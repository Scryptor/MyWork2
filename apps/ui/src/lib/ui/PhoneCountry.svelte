<script lang="ts">
	import { Popover } from 'bits-ui';
	import { tick, untrack } from 'svelte';
	import Check from '@lucide/svelte/icons/check';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Globe from '@lucide/svelte/icons/globe';
	import Search from '@lucide/svelte/icons/search';
	import { display } from '#lib/design/prefs.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { countryLabel, countryOptions } from '#lib/settings/phone-countries.js';
	import { ru } from '#lib/i18n/ru.js';
	import './field.css';
	import './popup.css';

	let {
		id,
		country,
		code,
		disabled = false,
		onselect,
		onopen,
		onclose,
		onblur,
		input,
		describedBy,
		invalid
	}: {
		id?: string;
		country: string;
		/** Задан внутри номера, в том числе пустой в режиме без префикса. */
		code?: string;
		disabled?: boolean;
		onselect: (country: string) => void;
		onopen?: () => void;
		onclose?: (resume: boolean) => void;
		onblur?: (event: FocusEvent) => void;
		input?: HTMLInputElement | null;
		describedBy?: string;
		invalid?: boolean;
	} = $props();

	const uid = $props.id();
	const t = ru.phoneCountry;
	const inline = $derived(code !== undefined);
	// Узкая форма на телефоне и две колонки в боковой панели.
	const compact = $derived(display.phone ? display.value.layoutWidth < 320 : !display.cardColumns);
	const label = $derived(countryLabel(country, code));
	let open = $state(false);
	let query = $state('');
	let search: HTMLInputElement;
	let active = $state(0);
	let restore = false;
	const items = $derived(countryOptions(query, country));
	const optionId = (index: number) => uid + '-country-' + index;

	$effect(() => {
		if (open) return untrack(() => layers.open('popup', () => (open = false)));
	});

	function select(next: string) {
		restore = true;
		onselect(next);
		open = false;
	}

	function keydown(event: KeyboardEvent) {
		if (event.isComposing) return;
		if (event.key === 'Enter') {
			event.preventDefault();
			event.stopPropagation();
			const next = items[active];
			if (next) select(next.id);
		}
		if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			event.preventDefault();
			if (!items.length) return;
			active = (active + (event.key === 'ArrowUp' ? -1 : 1) + items.length) % items.length;
			document.getElementById(optionId(active))?.scrollIntoView?.({ block: 'nearest' });
		}
	}
</script>

<Popover.Root
	bind:open
	onOpenChange={(next) => {
		if (next) {
			query = '';
			active = 0;
			restore = false;
			onopen?.();
		}
	}}
>
	<Popover.Trigger
		{id}
		type="button"
		data-phone-country=""
		{onblur}
		class={inline
			? 'prefix num' + (compact ? ' compact-prefix' : '')
			: 'mw-box select country-setting' +
				(disabled ? ' disabled' : '') +
				(invalid ? ' invalid' : '')}
		{disabled}
		aria-label={inline ? t.select + ' · ' + label : undefined}
		aria-describedby={describedBy}
		aria-invalid={invalid || undefined}
		title={inline ? label : undefined}
		onpointerdown={(event) => {
			if (inline && event.button === 0) event.preventDefault();
		}}
	>
		{#if inline}
			{#if code}+{code}{:else}<Globe size={16} aria-hidden="true" />{/if}
		{:else}
			<span>{label}</span>
		{/if}
		<ChevronDown size={inline ? 14 : 16} aria-hidden="true" />
	</Popover.Trigger>
	<Popover.Portal>
		<Popover.Content
			class="mw-popover country-menu"
			role="dialog"
			aria-label={t.select}
			align="start"
			sideOffset={5}
			collisionPadding={8}
			onOpenAutoFocus={(event) => {
				event.preventDefault();
				void tick().then(() => search?.focus({ preventScroll: true }));
			}}
			onEscapeKeydown={() => {
				restore = true;
			}}
			onCloseAutoFocus={(event) => {
				onclose?.(restore);
				if (input && restore) {
					event.preventDefault();
					input.focus({ preventScroll: true });
				}
			}}
		>
			<div class="mw-box search">
				<Search size={16} aria-hidden="true" />
				<input
					class="mw-input"
					role="combobox"
					autocomplete="off"
					type="text"
					bind:this={search}
					bind:value={query}
					aria-label={t.search}
					placeholder={t.search}
					aria-expanded="true"
					aria-autocomplete="list"
					aria-controls={uid}
					aria-activedescendant={items[active] ? optionId(active) : undefined}
					oninput={() => {
						active = 0;
						document.getElementById(uid)?.scrollTo?.(0, 0);
					}}
					onkeydown={keydown}
				/>
			</div>
			<div class="countries" id={uid} role="listbox" aria-label={t.list}>
				{#each items as item, i (item.id)}
					<button
						type="button"
						class="mw-option"
						role="option"
						tabindex="-1"
						id={optionId(i)}
						data-selected={item.id === country ? '' : undefined}
						data-highlighted={i === active ? '' : undefined}
						aria-selected={item.id === country}
						onpointermove={() => (active = i)}
						onclick={() => select(item.id)}
					>
						{#if item.flag}<span aria-hidden="true">{item.flag}</span>{:else}<Globe
								size={16}
								aria-hidden="true"
							/>{/if}
						<span class="name">{item.name}</span>
						{#if item.id === country}<Check size={16} aria-hidden="true" />{/if}
						{#if item.code}<span class="num">+{item.code}</span>{/if}
					</button>
				{:else}
					<div class="empty" role="status">{ru.common.nothingFound}</div>
				{/each}
			</div>
		</Popover.Content>
	</Popover.Portal>
</Popover.Root>

<style>
	:global(button[data-phone-country].prefix) {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		height: 100%;
		margin-left: calc(-1 * var(--space-3));
		padding: 0 0 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		font: inherit;
		color: var(--text-2);
		cursor: pointer;
		flex: none;
	}
	:global(.mw-box:has(> button[data-phone-country].prefix.compact-prefix)) {
		gap: var(--space-1);
		padding-inline: var(--space-1);
	}
	@media (pointer: coarse) {
		:global(.mw-box:has(> button[data-phone-country].prefix.compact-prefix)) {
			font-size: max(16px, var(--text-md));
		}
	}
	:global(button[data-phone-country].prefix.compact-prefix) {
		margin-left: calc(-1 * var(--space-1));
		padding-left: var(--space-1);
		gap: var(--space-0-5);
	}
	:global(button[data-phone-country].prefix)::after {
		content: '';
		height: 55%;
		width: 1px;
		background: var(--border-strong);
		margin-left: var(--space-1);
	}
	:global(button[data-phone-country].prefix:is(:hover, [aria-expanded='true']):enabled) {
		color: var(--accent-text);
	}
	:global(button[data-phone-country].prefix:disabled) {
		color: inherit;
		cursor: not-allowed;
	}
	:global(button.country-setting) {
		justify-content: space-between;
		text-align: left;
	}
	:global(button.country-setting span) {
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	:global(.country-menu.mw-popover) {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		width: max(20rem, var(--bits-popover-anchor-width, 0px));
		max-width: calc(100vw - var(--space-4));
		max-height: min(23rem, var(--bits-popover-content-available-height, 85dvh));
		padding: var(--space-2);
	}
	.search {
		flex: none;
	}
	.countries {
		overflow-y: auto;
		overscroll-behavior: contain;
		min-height: 0;
	}
	.countries .mw-option {
		width: 100%;
		min-height: var(--control-md);
		padding-block: var(--space-1);
		border: 0;
		background-color: transparent;
		color: inherit;
		font: inherit;
		text-align: left;
		gap: var(--space-2);
	}
	.countries .mw-option[data-highlighted] {
		background-color: var(--surface-3);
	}
	.countries .mw-option[data-selected] {
		color: var(--accent-text);
		font-weight: 500;
	}
	.name {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.empty {
		padding: var(--space-3);
		color: var(--text-2);
	}
</style>
