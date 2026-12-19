<script lang="ts" generics="T extends { id: number }">
	import { Combobox } from 'bits-ui';
	import { untrack, type Snippet } from 'svelte';
	import { layers } from '#lib/design/layers.svelte.js';
	import { formatPhone, phoneDigits } from '#lib/format/phone.js';
	import Field from './Field.svelte';
	import './popup.css';

	let {
		value = $bindable(''),
		id,
		label,
		labelAction,
		hint,
		placeholder,
		ref = $bindable(null),
		disabled = false,
		searchOnFocus = true,
		heading,
		optionDisabled,
		listLabel,
		help,
		error,
		phone = false,
		lookup,
		option,
		suffix,
		onpick,
		manualLabel,
		manual = $bindable(false),
		onmanual
	}: {
		value: string;
		id?: string;
		label: string;
		labelAction?: Snippet;
		hint?: string;
		placeholder?: string;
		ref?: HTMLInputElement | null;
		disabled?: boolean;
		/** При автоматической подстановке можно искать только после ввода или нажатия стрелки. */
		searchOnFocus?: boolean;
		heading?: Snippet;
		optionDisabled?: (item: T) => boolean;
		listLabel: string;
		help?: string | readonly string[];
		error?: string;
		phone?: boolean;
		lookup: (query: string, signal: AbortSignal) => Promise<T[]>;
		option: Snippet<[T, string]>;
		suffix?: Snippet;
		onpick: (item: T) => void;
		manualLabel: string;
		manual?: boolean;
		onmanual?: () => void;
	} = $props();

	const uid = $props.id();
	let editing = $state<string | null>(null);
	// В заказе хранятся цифры. Знак «+» относится к запросу именно для введённого номера.
	let explicitNumber = $state<string | null>(null);
	let searching = $state(false);
	let open = $state(false);
	let items = $state.raw<T[]>([]);
	const withPlus = $derived(phone && explicitNumber === value);
	const query = $derived(withPlus && value ? '+' + value : value.trim());
	const shown = $derived.by(() => {
		if (editing !== null) return editing;
		if (!phone) return value;
		if (withPlus && !/^7\d{10}$/.test(value)) return '+' + value;
		return formatPhone(value);
	});

	function close() {
		open = false;
		searching = false;
	}

	$effect(() => {
		const q = query;
		items = [];
		open = false;
		if (disabled || !searching || !q || (phone && /^(?:\+?7|8)$/.test(q))) return;
		const controller = new AbortController();
		const timer = setTimeout(async () => {
			try {
				const result = await lookup(q, controller.signal);
				if (!controller.signal.aborted) {
					items = result;
					open = result.length > 0;
				}
			} catch {
				// Ошибка поиска не мешает ввести данные вручную.
			}
		}, 200);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	$effect(() => {
		if (open) return untrack(() => layers.open('popup', close));
	});

	function select(key: string) {
		const item = items.find((row) => String(row.id) === key);
		close();
		if (disabled) return;
		if (item && !optionDisabled?.(item)) onpick(item);
		else if (key === 'manual') {
			manual = true;
			onmanual?.();
		}
	}

	function onInput(e: Event & { currentTarget: HTMLInputElement }) {
		const input = e.currentTarget;
		const typed = input.value;
		editing = phone ? typed : null;
		value = phone ? phoneDigits(typed) : typed;
		explicitNumber = phone && typed.trimStart().startsWith('+') ? value : null;
		// Смена регистра в привязанном значении не должна отправлять курсор в конец.
		if (!phone && value !== typed && typed.length === value.length) {
			const start = input.selectionStart;
			const end = input.selectionEnd;
			input.value = value;
			input.setSelectionRange(start, end);
		}
		startSearch();
	}

	function startSearch() {
		manual = false;
		searching = true;
	}
</script>

{#snippet rows()}
	{#each items as item (item.id)}
		<Combobox.Item
			class="mw-option"
			value={String(item.id)}
			disabled={optionDisabled?.(item) ?? false}
		>
			<span>{@render option(item, query)}</span>
		</Combobox.Item>
	{/each}
	{#if items.length}<Combobox.Item class="mw-option" value="manual">{manualLabel}</Combobox.Item
		>{/if}
{/snippet}

<Field id={id ?? uid} {label} {labelAction} {hint} {help} {error}>
	{#snippet children(f)}
		<Combobox.Root
			type="single"
			{disabled}
			bind:value={() => '', select}
			bind:open={
				() => open,
				(next) => {
					if (!next) close();
					else if (items.length) open = true;
				}
			}
			inputValue={shown}
		>
			<div class="mw-box" class:disabled class:invalid={f.invalid}>
				<Combobox.Input
					id={f.id}
					{placeholder}
					class={phone ? 'mw-input num' : 'mw-input'}
					type={phone ? 'tel' : 'text'}
					inputmode={phone ? 'tel' : 'text'}
					autocomplete="off"
					aria-describedby={f.describedBy}
					aria-invalid={f.invalid ? 'true' : undefined}
					onfocus={() => (searching = searchOnFocus && !manual)}
					onclick={() => {
						if (searchOnFocus) searching = !manual;
					}}
					oninput={onInput}
					onkeydown={(e) => {
						if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) e.preventDefault();
						if (e.key === 'ArrowDown' || e.key === 'ArrowUp') startSearch();
					}}
					onblur={() => {
						editing = null;
						close();
					}}
				>
					{#snippet child({ props })}
						<input {...props} bind:this={ref} value={shown} />
					{/snippet}
				</Combobox.Input>
				{#if suffix}<span class="mw-affix">{@render suffix()}</span>{/if}
			</div>
			<Combobox.Portal>
				<Combobox.Content class="mw-popup lookup-list" aria-label={listLabel} sideOffset={4}>
					{#if heading}
						<!-- В длинном списке bits-ui прокручивает к выбранной строке только Viewport.
							Заголовок тоже уходит вверх при нехватке места. -->
						<Combobox.Viewport>
							{@render heading()}
							{@render rows()}
						</Combobox.Viewport>
					{:else}
						{@render rows()}
					{/if}
				</Combobox.Content>
			</Combobox.Portal>
		</Combobox.Root>
	{/snippet}
</Field>

<style>
	:global(.lookup-list) {
		min-width: var(--bits-combobox-anchor-width);
		max-width: calc(100vw - var(--space-4));
	}
</style>
