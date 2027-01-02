<script lang="ts">
	import { DropdownMenu } from 'bits-ui';
	import Check from '@lucide/svelte/icons/check';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import { tick, untrack } from 'svelte';
	import { menuClipboard } from '#lib/context-menu/clipboard.svelte.js';
	import { menuIcons } from '#lib/context-menu/icons.js';
	import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
	import { sectionNames, type ResolvedItem } from '#lib/context-menu/types.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Button from './Button.svelte';
	import Dialog from './Dialog.svelte';
	import Kbd from './Kbd.svelte';
	import Textarea from './Textarea.svelte';
	import './popup.css';

	const menu = $derived(menuRuntime.current);
	const preview = $derived(menuClipboard.preview);
	let text = $state<HTMLTextAreaElement | null>(null);
	let content = $state<HTMLElement | null>(null);

	$effect(() => {
		const shown = menu;
		if (!shown) return;
		return untrack(() => {
			const dismiss = () => menuRuntime.close(shown);
			const release = layers.open('popup', dismiss);
			// Прокрутка к кнопке может закончиться до ПКМ, а событие прийти после открытия.
			const positions = new WeakMap<Element, [number, number]>();
			for (let el: Element | null = shown.anchor; el; el = el.parentElement) {
				positions.set(el, [el.scrollLeft, el.scrollTop]);
			}
			const scrolled = (event: Event) => {
				const el = event.target === document ? document.scrollingElement : event.target;
				if (!(el instanceof Element)) return;
				const before = positions.get(el);
				if (before && (el.scrollLeft !== before[0] || el.scrollTop !== before[1])) dismiss();
			};
			window.addEventListener('scroll', scrolled, true);
			window.addEventListener('resize', dismiss);
			return () => {
				release();
				window.removeEventListener('scroll', scrolled, true);
				window.removeEventListener('resize', dismiss);
			};
		});
	});
	$effect(() => {
		const shown = menu;
		if (shown && !shown.valid()) menuRuntime.close(shown);
	});
	$effect(() => {
		const el = content;
		const shown = menu;
		if (!el || !shown) return;
		void tick().then(() => {
			if (shown !== menu || !el.isConnected) return;
			const first = shown.keyboard
				? el.querySelector<HTMLElement>('[role=menuitem]:not([data-disabled])')
				: null;
			(first ?? el).focus({ preventScroll: true });
		});
	});
	$effect(() => {
		if (preview?.manual && text) text.select();
	});
</script>

{#snippet label(item: ResolvedItem)}
	{@const Icon = item.icon && menuIcons[item.icon]}
	<span class="symbol" aria-hidden="true">
		{#if item.checked}<Check size={16} />
		{:else if item.dot}<span class="dot st-{item.dot}"></span>
		{:else if Icon}<Icon size={16} />{/if}
	</span>
	<span class="caption">{item.label}</span>
	{#if item.shortcut}<Kbd shortcut={item.shortcut} />{/if}
{/snippet}
{#snippet entries(items: ResolvedItem[], parent: NonNullable<typeof menu>)}
	{#each items as item, i (i)}
		{#if item.separator}
			<DropdownMenu.Separator class="divider" />
		{:else if item.children}
			{@const children = item.children}
			<DropdownMenu.Sub>
				<DropdownMenu.SubTrigger
					class="mw-option choice"
					disabled={item.disabled}
					textValue={item.label}
				>
					{@render label(item)}<ChevronRight size={14} aria-hidden="true" />
				</DropdownMenu.SubTrigger>
				<DropdownMenu.Portal>
					<DropdownMenu.SubContent
						class="mw-popup mw-context-menu"
						aria-label={item.label}
						escapeKeydownBehavior="close"
						side={display.narrow ? 'bottom' : 'right'}
						align="start"
						sticky="always"
						collisionPadding={8}
						sideOffset={3}
					>
						{@render entries(children, parent)}
					</DropdownMenu.SubContent>
				</DropdownMenu.Portal>
			</DropdownMenu.Sub>
		{:else}
			<DropdownMenu.Item
				class="mw-option choice"
				textValue={item.label}
				disabled={item.disabled}
				data-danger={item.danger ? '' : undefined}
				onSelect={() => menuRuntime.select(parent, item)}
			>
				{@render label(item)}
			</DropdownMenu.Item>
		{/if}
	{/each}
{/snippet}

{#if menu}
	{#key menu}
		{@const shown = menu}
		<DropdownMenu.Root
			open={true}
			onOpenChange={(open) => {
				if (!open) menuRuntime.close(shown);
			}}
		>
			<DropdownMenu.Portal>
				<DropdownMenu.Content
					bind:ref={content}
					aria-label={sectionNames[shown.section]}
					class="mw-popup mw-context-menu"
					customAnchor={{ getBoundingClientRect: () => new DOMRect(shown.x, shown.y, 1, 1) }}
					side={display.phone ? 'bottom' : 'right'}
					align="start"
					sticky="always"
					collisionPadding={8}
					preventScroll={false}
					onEscapeKeydown={() => menuRuntime.close(shown, true)}
					onCloseAutoFocus={(e) => e.preventDefault()}
				>
					{@render entries(shown.items, shown)}
				</DropdownMenu.Content>
			</DropdownMenu.Portal>
		</DropdownMenu.Root>
	{/key}
{/if}
{#if preview}
	<Dialog
		open={true}
		title={preview.title}
		onclose={menuClipboard.reset}
		description={preview.manual
			? 'Буфер обмена недоступен. Выделите текст и скопируйте вручную.'
			: undefined}
	>
		<Textarea
			readonly
			bind:ref={text}
			value={preview.text}
			label="Текст для копирования"
			minRows={4}
			maxRows={16}
		/>
		{#snippet footer()}
			<Button variant="ghost" onclick={menuClipboard.reset}>Закрыть</Button>
			{#if preview.manual}
				<Button
					variant="primary"
					onclick={() => {
						text?.focus();
						text?.select();
					}}>Выделить всё</Button
				>
			{:else}
				<Button variant="primary" onclick={() => void menuClipboard.confirm()}>Скопировать</Button>
			{/if}
		{/snippet}
	</Dialog>
{/if}

<style>
	:global(.mw-popup.mw-context-menu) {
		min-width: min(13rem, calc(100vw - var(--space-4)));
		max-width: min(
			23rem,
			calc(100vw - var(--space-4)),
			var(--bits-menu-content-available-width, 100vw)
		);
		max-height: min(
			calc(100dvh - var(--space-4)),
			var(
				--bits-dropdown-menu-content-available-height,
				var(--bits-menu-content-available-height, 100dvh)
			)
		);
		overscroll-behavior: contain;
	}
	:global(.mw-context-menu .choice) {
		gap: var(--space-2);
		justify-content: flex-start;
		font-weight: 500;
		min-height: var(--control-sm);
	}
	:global(.mw-context-menu .choice[data-state='open']) {
		background: var(--surface-3);
	}
	:global(.mw-context-menu .choice[data-danger]) {
		color: var(--danger-text);
	}
	:global(.mw-context-menu .divider) {
		height: 1px;
		margin: var(--space-1) 0;
		background: var(--border);
	}
	.symbol {
		display: grid;
		place-items: center;
		flex: none;
		width: var(--space-4);
		color: var(--text-2);
	}
	.dot {
		width: var(--space-2);
		height: var(--space-2);
		border-radius: var(--radius-full);
		background: var(--st-dot);
	}
	.caption {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
	}
</style>
