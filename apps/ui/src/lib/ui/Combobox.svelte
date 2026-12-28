<script lang="ts">
	import { Combobox } from 'bits-ui';
	import { untrack } from 'svelte';
	import { layers } from '#lib/design/layers.svelte.js';
	import { exactFirst, normalizeSearch } from '#lib/format/search.js';
	import { ru } from '#lib/i18n/ru.js';
	import Field from './Field.svelte';
	import './popup.css';

	const MAX_ITEMS = 50;

	let {
		value = $bindable(''),
		items,
		allowCustom = true,
		placeholder,
		emptyText = ru.common.nothingFound,
		filter = true,
		onselect,
		onenter,
		onblur,
		label,
		hint,
		help,
		error,
		missing = false,
		required = false,
		disabled = false,
		id
	}: {
		value: string;
		items: { value: string; hint?: string }[];
		allowCustom?: boolean;
		placeholder?: string;
		emptyText?: string;
		/** false: the items are shown as given (the caller already filtered them, e.g. the server). */
		filter?: boolean;
		onselect?: (v: string) => void;
		/** Enter in the field with nothing to pick: the text typed is final. */
		onenter?: () => void;
		/** The field is left. */
		onblur?: () => void;
		label?: string;
		hint?: string;
		/** «Что это?»: an icon right of the label with an explanation. */
		help?: string | readonly string[];
		error?: string;
		missing?: boolean;
		required?: boolean;
		disabled?: boolean;
		id?: string;
	} = $props();

	const uid = $props.id();
	const fid = $derived(id ?? uid);
	let open = $state(false);
	let text = $derived(value);
	let moved = false;

	$effect(() => {
		if (open) return untrack(() => layers.open('popup', () => (open = false)));
	});

	const filtered = $derived.by(() => {
		const q = normalizeSearch(text);
		const matches = filter && q ? items.filter((i) => normalizeSearch(i.value).includes(q)) : items;
		return exactFirst(matches, text, (item) => item.value).slice(0, MAX_ITEMS);
	});

	function pick(v: string) {
		value = v;
		text = v;
		open = false;
		onselect?.(v);
	}

	function onInput(e: Event & { currentTarget: HTMLInputElement }) {
		moved = false;
		text = e.currentTarget.value;
		open = true;
		if (allowCustom) value = text;
	}

	function onKeydown(e: KeyboardEvent & { currentTarget: HTMLInputElement }) {
		if (e.isComposing) return;
		if (e.key === 'ArrowUp' || e.key === 'ArrowDown') moved = true;
		if (e.key !== 'Enter') return;
		const q = normalizeSearch(text);
		const first = filtered[0];
		const exact = q && first && normalizeSearch(first.value) === q ? first : null;
		if (e.ctrlKey || e.metaKey) {
			// submitShortcut на window отправит форму с тем значением, которое видно в поле.
			e.preventDefault();
			if (allowCustom || normalizeSearch(value) === q) return;
			if (exact) pick(exact.value);
			else {
				e.stopPropagation();
				open = true;
			}
			return;
		}
		if (!open) {
			onenter?.();
			return;
		}
		const id = e.currentTarget.getAttribute('aria-activedescendant');
		const highlighted = id ? document.getElementById(id) : null;
		// После ответа сервера bits-ui может по-прежнему выделять прежнюю первую строку.
		if (exact && (!moved || highlighted?.dataset.value === exact.value)) {
			e.preventDefault();
			pick(exact.value);
			return;
		}
		if (highlighted) return;
		if (first && q) {
			e.preventDefault();
			pick(first.value);
		} else onenter?.();
	}

	function onBlur() {
		if (!allowCustom) text = value;
		onblur?.();
	}
</script>

<Field {label} {hint} {help} {error} {required} id={fid}>
	{#snippet children(f)}
		<Combobox.Root
			type="single"
			{disabled}
			bind:open
			{value}
			onValueChange={(v) => {
				if (v) pick(v);
			}}
			inputValue={text}
		>
			<div class="mw-box" class:missing class:invalid={f.invalid} class:disabled>
				<Combobox.Input
					id={f.id}
					class="mw-input"
					{placeholder}
					autocomplete="off"
					aria-describedby={f.describedBy}
					aria-invalid={f.invalid ? 'true' : undefined}
					aria-required={required ? 'true' : undefined}
					onclick={() => (open = true)}
					oninput={onInput}
					onkeydown={onKeydown}
					onblur={onBlur}
				/>
			</div>
			<Combobox.Portal>
				<Combobox.Content class="mw-popup" sideOffset={4}>
					{#each filtered as i (i.value)}
						<Combobox.Item class="mw-option" value={i.value} label={i.value}>
							<span>{i.value}</span>
							{#if i.hint}<span class="mw-hint">{i.hint}</span>{/if}
						</Combobox.Item>
					{:else}
						<div class="mw-empty">{emptyText}</div>
					{/each}
				</Combobox.Content>
			</Combobox.Portal>
		</Combobox.Root>
	{/snippet}
</Field>
