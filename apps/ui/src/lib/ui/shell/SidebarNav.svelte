<script lang="ts">
	/* eslint-disable svelte/no-navigation-without-resolve -- hrefs come ready from the caller */
	import Pin from '@lucide/svelte/icons/pin';
	import X from '@lucide/svelte/icons/x';
	import type { Snippet } from 'svelte';
	import { ru } from '#lib/i18n/ru.js';
	import { isTauri } from '#lib/platform/tauri.js';
	import HelpHint from '../HelpHint.svelte';
	import IconButton from '../IconButton.svelte';
	import Tooltip from '../Tooltip.svelte';
	import { getShell } from './AppShell.svelte';
	import type { NavSection } from './nav.js';

	let {
		sections,
		active,
		onnavigate,
		footer
	}: {
		sections: NavSection[];
		active: string;
		onnavigate?: (id: string) => void;
		footer?: Snippet;
	} = $props();

	const shell = getShell();
	const rail = $derived(shell.layout === 'rail');
	const floating = $derived(shell.layout === 'full' && !shell.pinned);
	let hovered = $state(false);
	let keyboardFocus = $state(false);
	const collapsed = $derived(floating && !hovered && !keyboardFocus);
	function linkMenu(event: MouseEvent) {
		if (isTauri()) event.preventDefault();
	}
</script>

<!-- Касание имитирует :hover до клика, а обычный клик может оставить фокус на кнопке. -->
<nav
	class="sidebar"
	class:rail
	class:floating
	class:collapsed
	aria-label={ru.shell.nav}
	onpointerenter={(e) => (hovered = e.pointerType !== 'touch')}
	onpointerleave={() => (hovered = false)}
	onfocusin={(e) =>
		(keyboardFocus = e.target instanceof Element && e.target.matches(':focus-visible'))}
	onfocusout={(e) => {
		if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)))
			keyboardFocus = false;
	}}
>
	{#each sections as section, i (section.bottom ? 'bottom' : i)}
		<div class="section" class:bottom={section.bottom}>
			{#if section.title && !rail}
				<div class="title">
					<span class="label-caps">{section.title}</span>
					{#if section.help}<HelpHint title={section.title} text={section.help} />{/if}
				</div>
			{:else if i > 0 && rail}
				<hr class="sep" />
			{/if}
			{#each section.items as item (item.id)}
				{@const Icon = item.icon}
				{@const name = item.count ? `${item.label}: ${item.count}` : item.label}
				{#snippet body()}
					<Icon size={16} aria-hidden="true" />
					{#if !rail && !collapsed}
						<span class="label">{item.label}</span>
						{#if item.count !== undefined}
							<span class="count num" class:attention={item.attention}>{item.count}</span>
						{/if}
					{:else if item.count !== undefined && item.count > 0}
						<span class="dot" class:attention={item.attention} aria-hidden="true"></span>
					{/if}
				{/snippet}
				{#if rail}
					<Tooltip text={item.label} side="right">
						{#snippet children(props)}
							<a
								{...props}
								class="item"
								class:current={item.id === active}
								href={item.href ?? '#'}
								oncontextmenu={linkMenu}
								aria-label={name}
								aria-current={item.id === active ? 'page' : undefined}
								onclick={() => onnavigate?.(item.id)}>{@render body()}</a
							>
						{/snippet}
					</Tooltip>
				{:else}
					{#snippet link()}
						<a
							class="item"
							class:current={item.id === active}
							href={item.href ?? '#'}
							oncontextmenu={linkMenu}
							aria-label={floating ? name : undefined}
							aria-current={item.id === active ? 'page' : undefined}
							onclick={() => onnavigate?.(item.id)}>{@render body()}</a
						>
					{/snippet}
					{#if item.remove}
						<div class="removable">
							{@render link()}
							<span class="remove">
								<IconButton
									label={item.remove.label}
									icon={X}
									size="sm"
									onclick={item.remove.onclick}
								/>
							</span>
						</div>
					{:else if section.bottom && item === section.items.at(-1)}
						<div class="settings">
							{@render link()}
							<div class="pin" class:pinned={shell.pinned}>
								<IconButton
									label={shell.pinned ? ru.shell.unpin : ru.shell.pin}
									icon={Pin}
									onclick={shell.togglePin}
								/>
							</div>
						</div>
					{:else}
						{@render link()}
					{/if}
				{/if}
			{/each}
		</div>
	{/each}
	{#if footer}<div class="footer">{@render footer()}</div>{/if}
</nav>

<style>
	.sidebar {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		box-sizing: border-box;
		width: var(--sidebar-width);
		height: 100%;
		padding: var(--space-3) var(--space-2);
		border-right: 1px solid var(--border);
		background: var(--surface-2);
		overflow-y: auto;
	}
	.settings {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.settings .item {
		flex: 1;
		min-width: 0;
	}
	.pin {
		display: flex;
	}
	.pin.pinned :global(.ib) {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.pin :global(svg) {
		transform: rotate(45deg);
		transition: transform var(--duration-fast) var(--ease-out);
	}
	.pin.pinned :global(svg) {
		transform: none;
	}
	/* На широком экране меняется только ширина меню. Строки и фокус остаются на месте. */
	.floating {
		overflow-x: hidden;
		box-shadow: var(--shadow-md);
		transition:
			width var(--duration-normal) var(--ease-out),
			box-shadow var(--duration-fast);
	}
	.floating .item :global(svg) {
		flex-shrink: 0;
	}
	.floating .title {
		white-space: nowrap;
	}
	.collapsed {
		width: var(--rail-width);
		box-shadow: none;
		/* Полоса не отнимает место у значков. При наведении или фокусе она снова видна. */
		scrollbar-width: none;
	}
	/* Сохраняем высоту заголовка и кнопку, на которую вернётся фокус из справки. */
	.collapsed .title {
		position: relative;
		pointer-events: none;
		overflow: clip;
	}
	.collapsed .title > :global(*) {
		opacity: 0;
	}
	.collapsed .title::after {
		content: '';
		position: absolute;
		inset-inline: var(--space-1);
		border-top: 1px solid var(--border);
	}
	.collapsed .pin,
	.collapsed .remove {
		display: none;
	}
	@media (hover: none) {
		.collapsed .settings {
			flex-direction: column;
			align-items: stretch;
		}
		.collapsed .pin {
			display: flex;
			justify-content: center;
		}
	}
	/* The icons are centred: no side padding, or a 2.25rem icon and two paddings exceed the 3rem rail. */
	.sidebar.rail {
		width: var(--rail-width);
		align-items: center;
		padding-inline: 0;
	}
	.section {
		display: flex;
		flex-direction: column;
		gap: var(--space-0-5);
	}
	.section.bottom {
		margin-top: auto;
	}
	/* При длинном списке «Мои виды» настройки и булавка всегда под рукой. */
	.sidebar:not(.rail) {
		padding-bottom: 0;
		scroll-padding-bottom: calc(var(--control-md) + var(--space-6));
	}
	.sidebar:not(.rail) .bottom {
		position: sticky;
		bottom: 0;
		padding-block: var(--space-2) var(--space-3);
		background: var(--surface-2);
	}
	.rail .section {
		align-items: center;
	}
	.title {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1);
		padding: var(--space-1) var(--space-2);
	}
	.sep {
		width: 1.5rem;
		margin: var(--space-1) 0;
		border: 0;
		border-top: 1px solid var(--border);
	}
	.item {
		position: relative;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		box-sizing: border-box;
		min-height: var(--control-md);
		padding: 0 var(--space-2);
		border-radius: var(--radius-md);
		color: var(--text-2);
		font-size: var(--text-md);
		text-decoration: none;
	}
	.rail .item {
		justify-content: center;
		width: var(--control-lg);
		height: var(--control-lg);
		padding: 0;
	}
	.item:hover {
		background: var(--surface-3);
		color: var(--text);
	}
	.item.current {
		background: var(--accent-soft);
		color: var(--accent-text);
		font-weight: 600;
	}
	.label {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.count {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.count.attention {
		color: var(--warning-text);
		font-weight: 600;
	}
	.dot {
		position: absolute;
		top: var(--space-1-5);
		right: var(--space-1-5);
		width: 0.5rem;
		height: 0.5rem;
		border-radius: var(--radius-full);
		background: var(--text-3);
	}
	.dot.attention {
		background: var(--warning-text);
	}
	.collapsed .dot {
		top: var(--space-1);
		right: 0;
		width: var(--space-1-5);
		height: var(--space-1-5);
	}
	.removable {
		position: relative;
		display: flex;
		align-items: center;
	}
	.removable .item {
		flex: 1;
		min-width: 0;
		padding-right: calc(var(--control-sm) + var(--space-1));
	}
	.remove {
		position: absolute;
		right: var(--space-0-5);
		display: inline-flex;
		opacity: 0;
	}
	.removable:hover .remove,
	.removable:focus-within .remove {
		opacity: 1;
	}
	.footer {
		margin-top: auto;
	}
	@media (pointer: coarse) {
		.sidebar.collapsed {
			padding-inline: 0;
		}
		.collapsed .item {
			justify-content: center;
		}
		.item {
			min-height: var(--control-md);
		}
		.remove {
			opacity: 1;
		}
		.removable .item {
			padding-right: var(--control-md);
		}
	}
	.collapsed .removable .item {
		padding-right: var(--space-2);
	}
</style>
