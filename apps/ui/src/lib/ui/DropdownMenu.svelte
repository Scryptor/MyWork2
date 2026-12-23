<script lang="ts" module>
	import type { Component } from 'svelte';
	import type { StatusHue } from '#lib/design/status-colors.js';

	export type MenuItem =
		| {
				label: string;
				description?: string;
				icon?: Component;
				dot?: StatusHue;
				shortcut?: string;
				/** Пункт с отметкой оставляет меню открытым для следующего действия. */
				checked?: boolean;
				onselect: () => void;
				disabled?: boolean;
				danger?: boolean;
		  }
		| { separator: true }
		/** Names the items after it, up to the next separator or heading: a group for screen readers. */
		| { heading: string };

	type Action = Exclude<MenuItem, { separator: true } | { heading: string }>;
	type Block = { separator: true } | { action: Action } | { heading: string; actions: Action[] };

	/** The flat list as the menu shows it: a heading with its items is one group. */
	function blocks(items: readonly MenuItem[]): Block[] {
		const out: Block[] = [];
		let group: { heading: string; actions: Action[] } | null = null;
		for (const item of items) {
			if ('separator' in item) {
				group = null;
				out.push(item);
			} else if ('heading' in item) {
				group = { heading: item.heading, actions: [] };
				out.push(group);
			} else if (group) group.actions.push(item);
			else out.push({ action: item });
		}
		return out;
	}
</script>

<script lang="ts">
	import { DropdownMenu } from 'bits-ui';
	import Square from '@lucide/svelte/icons/square';
	import SquareCheck from '@lucide/svelte/icons/square-check';
	import { tick, untrack, type Snippet } from 'svelte';
	import { matchShortcut } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import Kbd from './Kbd.svelte';
	import './popup.css';

	let {
		trigger,
		items,
		label,
		align = 'start',
		submitWithForm = false
	}: {
		/** Spread the props onto the trigger element: `<button {...props}>`. */
		trigger: Snippet<[Record<string, unknown>]>;
		items: MenuItem[];
		/** Accessible name of the menu. */
		label?: string;
		align?: 'start' | 'end';
		/** Ctrl/⌘+Enter подтверждает форму, в которой открыто меню. */
		submitWithForm?: boolean;
	} = $props();

	let open = $state(false);

	function onkeydown(event: KeyboardEvent) {
		if (!submitWithForm || !matchShortcut(event, 'Mod+Enter')) return;
		// Пропускаем событие до submitShortcut формы, исключая нажатие пункта меню.
		event.preventDefault();
		open = false;
	}

	$effect(() => {
		if (open) return untrack(() => layers.open('popup', () => (open = false)));
	});
</script>

{#snippet menuItem(item: Action)}
	{@const Icon = item.icon}
	{#if item.checked !== undefined}
		<DropdownMenu.CheckboxItem
			{onkeydown}
			class="mw-option mw-menu-item"
			checked={item.checked}
			disabled={item.disabled}
			textValue={item.label}
			closeOnSelect={false}
			onCheckedChange={item.onselect}
		>
			{#if Icon}<Icon size={18} aria-hidden="true" />{/if}
			<span class="mw-menu-label">{item.label}</span>
			{#if item.checked}
				<SquareCheck class="mw-menu-checked" size={16} aria-hidden="true" />
			{:else}
				<Square size={16} aria-hidden="true" />
			{/if}
		</DropdownMenu.CheckboxItem>
	{:else}
		<DropdownMenu.Item
			{onkeydown}
			class="mw-option mw-menu-item"
			data-danger={item.danger ? '' : undefined}
			disabled={item.disabled}
			textValue={item.label}
			onSelect={async () => {
				// Меню сначала возвращает фокус своей кнопке. Затем диалог, открытый пунктом, заберёт его.
				await tick();
				item.onselect();
			}}
		>
			{#if Icon}<Icon size={18} aria-hidden="true" />{/if}
			{#if item.dot}<span class="status-dot st-{item.dot}" aria-hidden="true"></span>{/if}
			<span class="mw-menu-label"
				>{item.label}{#if item.description}<span class="mw-hint">{item.description}</span
					>{/if}</span
			>
			{#if item.shortcut}<Kbd shortcut={item.shortcut} />{/if}
		</DropdownMenu.Item>
	{/if}
{/snippet}

<DropdownMenu.Root bind:open>
	<DropdownMenu.Trigger {onkeydown}>
		{#snippet child({ props })}{@render trigger(props)}{/snippet}
	</DropdownMenu.Trigger>
	<DropdownMenu.Portal>
		<DropdownMenu.Content
			{onkeydown}
			class="mw-popup mw-menu"
			sideOffset={4}
			{align}
			collisionPadding={8}
			aria-label={label}
		>
			{#each blocks(items) as block, i (i)}
				{#if 'separator' in block}
					<DropdownMenu.Separator class="mw-menu-sep" />
				{:else if 'heading' in block}
					<DropdownMenu.Group>
						<DropdownMenu.GroupHeading class="mw-menu-heading"
							>{block.heading}</DropdownMenu.GroupHeading
						>
						{#each block.actions as action, j (j)}{@render menuItem(action)}{/each}
					</DropdownMenu.Group>
				{:else}
					{@render menuItem(block.action)}
				{/if}
			{/each}
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>

<style>
	.status-dot {
		flex: none;
		width: var(--space-2);
		height: var(--space-2);
		border-radius: var(--radius-full);
		background: var(--st-dot);
	}
	:global(.mw-menu:has(.status-dot)) {
		min-width: min(14rem, calc(100vw - var(--space-4)));
		max-width: min(24rem, calc(100vw - var(--space-4)));
		max-height: min(
			var(--popup-max-height),
			var(--bits-dropdown-menu-content-available-height, var(--popup-max-height))
		);
	}
	:global(.mw-menu-item:has(.status-dot)) {
		min-height: max(var(--space-8), var(--control-sm));
		overflow-wrap: anywhere;
	}
	:global(.mw-menu-item.mw-option) {
		justify-content: flex-start;
		gap: var(--space-2);
		font-weight: 500;
	}
	:global(.mw-menu-item .mw-menu-checked) {
		color: var(--accent-text);
	}
	:global(.mw-menu-item[data-danger]) {
		color: var(--danger-text);
	}
	:global(.mw-menu-item[data-disabled]) {
		color: var(--text-disabled);
	}
	:global(.mw-menu-label) {
		flex: 1;
		min-width: 0;
	}
	:global(.mw-menu-label:has(.mw-hint)) {
		padding-block: var(--space-1-5);
		font-weight: 600;
	}
	:global(.mw-menu-label .mw-hint) {
		display: block;
	}
	:global(.mw-menu-item[data-highlighted]:has(.mw-hint)) {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	:global(.mw-menu-item[data-highlighted] .mw-hint) {
		color: inherit;
	}
	:global(.mw-menu-heading) {
		padding: var(--space-1-5) var(--space-2) var(--space-1);
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	:global(.mw-menu-sep) {
		height: 1px;
		margin: var(--space-1) 0;
		background: var(--border);
	}
</style>
