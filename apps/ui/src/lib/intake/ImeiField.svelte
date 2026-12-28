<script lang="ts">
	import { getAbortSignal, untrack } from 'svelte';
	import { Popover } from 'bits-ui';
	import CircleCheck from '@lucide/svelte/icons/circle-check';
	import CircleHelp from '@lucide/svelte/icons/circle-help';
	import Info from '@lucide/svelte/icons/info';
	import Smartphone from '@lucide/svelte/icons/smartphone';
	import TriangleAlert from '@lucide/svelte/icons/triangle-alert';
	import type { TacResult } from '$api/TacResult';
	import type { SerialKind } from '$api/SerialKind';
	import { app } from '#lib/app/context.svelte.js';
	import { ApiError } from '#lib/api/client.js';
	import { lookupTac } from '#lib/api/devices.js';
	import { sessionEpoch } from '#lib/app/session-reset.js';
	import { matchShortcut } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { formatDate } from '#lib/format/date.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import '#lib/ui/popup.css';
	import SerialField from '#lib/devices/SerialField.svelte';
	import VisuallyHidden from '#lib/ui/VisuallyHidden.svelte';
	import { compareDevice, imeiDigits, wrongCheckDigit } from './imei.js';

	let {
		value = $bindable(''),
		kind = $bindable(null),
		brand,
		model,
		active,
		linked,
		onapply
	}: {
		value: string;
		kind: SerialKind | null;
		brand: string;
		model: string;
		active: boolean;
		linked: boolean;
		onapply: (brand: string, model: string) => void;
	} = $props();

	const t = ru.intake.imei;
	let anchor = $state<HTMLDivElement | null>(null);
	let input = $state<HTMLInputElement | null>(null);
	let result = $state.raw<TacResult | null>(null);
	let failed = $state(false);
	let unsupported = $state(false);
	let retry = $state(0);
	let typing = $state(false);
	let expanded = $state<boolean | null>(null);
	let confirming = $state(false);

	const mode = $derived(app.serialKindSupported ? kind : null);
	const digits = $derived(imeiDigits(value, mode));
	const tac = $derived(active ? digits.slice(0, 8) : '');
	const wrong = $derived(wrongCheckDigit(digits));
	const single = $derived(result?.devices.length === 1 ? result.devices[0] : undefined);
	const comparison = $derived(single?.brand ? compareDevice(brand, model, single) : null);
	const offer = $derived(comparison === 'offer' && !linked);
	const mismatch = $derived(comparison === 'mismatch');
	const status = $derived.by(() => {
		if (!tac) return null;
		if (failed) return 'failed';
		if (!result) return null;
		if (wrong) return 'check';
		if (!result.devices.length) return digits.length === 15 ? 'missing' : null;
		if (!single) return 'conflict';
		if (offer) return 'offer';
		return comparison === 'match' || comparison === 'mismatch' ? comparison : 'info';
	});
	const warning = $derived(
		status === 'check' || status === 'mismatch' || status === 'conflict' || status === 'failed'
	);
	const open = $derived(!!status && (expanded ?? (typing && offer)));

	$effect(() => {
		const key = tac;
		// Даже при том же TAC смена режима отменяет прежний запрос и подсказку.
		void mode;
		void retry;
		expanded = null;
		result = null;
		failed = false;
		if (!key || unsupported) return;
		const signal = getAbortSignal();
		const session = sessionEpoch();
		const timer = setTimeout(async () => {
			try {
				const data = await lookupTac(key, signal);
				if (!signal.aborted && session === sessionEpoch()) result = data;
			} catch (error) {
				if (signal.aborted || session !== sessionEpoch()) return;
				if (error instanceof ApiError && error.status === 404) unsupported = true;
				else failed = true;
			}
		}, 250);
		return () => clearTimeout(timer);
	});

	// Согласие на замену относится только к показанной паре.
	$effect.pre(() => {
		void value;
		void mode;
		void brand;
		void model;
		void linked;
		confirming = false;
	});

	function close() {
		expanded = false;
		confirming = false;
		input?.focus({ preventScroll: true });
	}

	function apply() {
		if (!tac || linked || !single?.brand || (!offer && !(mismatch && confirming))) return;
		onapply(
			offer && brand.trim() ? brand : single.brand,
			offer && model.trim() ? model : single.model
		);
		close();
	}

	function toggle(next: boolean) {
		expanded = next;
		confirming = false;
	}

	// После действия в подсказке фокус возвращается в поле до отпускания Enter.
	function stopRepeatedEnter(event: KeyboardEvent) {
		if (event.key === 'Enter' && event.repeat) {
			event.preventDefault();
			event.stopPropagation();
		}
	}

	function cardKeydown(event: KeyboardEvent) {
		if (event.key !== 'Enter') return;
		// Клавиша в подсказке относится только к её кнопке. Не передаём
		// Ctrl/⌘+Enter в «Принять» и не считаем автоповтор подтверждением.
		event.stopPropagation();
		if (event.repeat) stopRepeatedEnter(event);
		else if (matchShortcut(event, 'Mod+Enter') && event.target instanceof HTMLButtonElement) {
			event.preventDefault();
			event.target.click();
		}
	}

	$effect(() => {
		if (open) return untrack(() => layers.open('popup', () => toggle(false)));
	});
</script>

<div class="serial" bind:this={anchor} onkeydowncapture={stopRepeatedEnter}>
	<SerialField
		label={ru.intake.serial}
		help={app.serialKindSupported
			? [ru.help.intake.serialKind, ...ru.help.intake.serial]
			: ru.help.intake.serial}
		bind:value
		bind:kind
		bind:ref={input}
		oninput={() => (typing = true)}
		onblur={() => {
			// Пока ждали ответ, сотрудник мог перейти к следующему полю.
			if (!open) typing = false;
		}}
	>
		{#snippet suffix()}
			{#if status}
				<Popover.Root bind:open={() => open, toggle}>
					<Popover.Trigger
						type="button"
						aria-label={t[status]}
						title={t[status]}
						class="imei-mark {warning ? 'warning' : status}"
						onkeydown={(event) => {
							if (event.key === 'Enter') event.stopPropagation();
						}}
					>
						{#if warning}<TriangleAlert size={16} aria-hidden="true" />
						{:else if status === 'match'}<CircleCheck size={16} aria-hidden="true" />
						{:else if status === 'offer'}<Smartphone size={16} aria-hidden="true" />
						{:else if status === 'missing'}<CircleHelp size={16} aria-hidden="true" />
						{:else}<Info size={16} aria-hidden="true" />{/if}
					</Popover.Trigger>
					<Popover.Portal>
						<Popover.Content
							class="mw-popover imei-popover"
							customAnchor={anchor}
							align="end"
							sideOffset={5}
							collisionPadding={8}
							hideWhenDetached
							trapFocus={false}
							role="dialog"
							aria-label={t.details}
							onkeydown={cardKeydown}
							onOpenAutoFocus={(event) => {
								if (expanded !== true) event.preventDefault();
							}}
							onFocusOutside={(event) => {
								if (event.target instanceof Node && !anchor?.contains(event.target)) toggle(false);
							}}
							onCloseAutoFocus={(event) => event.preventDefault()}
							onEscapeKeydown={() => input?.focus({ preventScroll: true })}
						>
							<div class="tip" class:warning class:match={status === 'match'}>
								<div class="head">
									<strong>{confirming ? t.replaceQuestion : offer ? t.question : t[status]}</strong>
									<span class="tac">TAC {tac}</span>
								</div>
								{#if wrong}<p class="caution">{t.checkDigit}</p>{/if}
								{#if mismatch}
									<div class="current">
										{t.current} · {[brand.trim(), model.trim()].filter(Boolean).join(' ')}
									</div>
								{/if}
								{#each result?.devices ?? [] as device (device)}
									<div class="device">
										<strong>{[device.brand, device.model].filter(Boolean).join(' ')}</strong>
										{#if device.manufacturer}
											<div>{t.maker} · {device.manufacturer}</div>
										{/if}
										<div class="sources">
											{device.sources.map((s) => s.name + ' · ' + formatDate(s.date)).join(' / ')}
										</div>
									</div>
								{/each}
								{#if result && !result.devices.length}
									<p>{wrong ? t.missing + '. ' : ''}{t.manual}</p>
								{:else if result && result.devices.length > 1}
									<p>{t.ambiguous}</p>
								{:else if single && !single.brand}
									<p>{t.unsplit} {t.manual}</p>
								{:else if linked && single}
									<p>{t.linked}</p>
								{:else if !offer && single}
									<p>{t.explainer}</p>
								{/if}
								<div class="actions">
									{#if offer}
										<Button size="sm" variant="primary" onclick={apply}>{t.fill}</Button>
									{:else if mismatch && !linked}
										<Button
											size="sm"
											variant={confirming ? 'primary' : 'secondary'}
											onclick={() => {
												if (confirming) apply();
												else confirming = true;
											}}
										>
											{confirming ? t.confirm : t.replace}
										</Button>
									{:else if failed}
										<Button size="sm" onclick={() => retry++}>{ru.common.retry}</Button>
									{/if}
									<Button
										size="sm"
										variant="ghost"
										onclick={() => {
											if (confirming) confirming = false;
											else close();
										}}
									>
										{confirming ? ru.common.cancel : offer ? t.later : ru.common.close}
									</Button>
								</div>
							</div>
						</Popover.Content>
					</Popover.Portal>
				</Popover.Root>
			{/if}
		{/snippet}
	</SerialField>
	<VisuallyHidden><span role="status">{status ? t[status] : ''}</span></VisuallyHidden>
</div>

<style>
	.serial {
		min-width: 0;
	}
	:global(.imei-mark) {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--control-sm);
		height: var(--control-sm);
		margin-inline-end: calc(-1 * var(--space-2));
		padding: 0;
		border: 0;
		border-radius: var(--radius-sm);
		background: transparent;
		color: var(--info-text);
		cursor: pointer;
	}
	:global(.imei-mark[aria-expanded='true']),
	:global(.imei-mark:hover) {
		background: var(--surface-3);
	}
	:global(.imei-mark.match) {
		color: var(--success-text);
	}
	:global(.imei-mark.warning) {
		color: var(--warning-text);
	}
	:global(.mw-popover.imei-popover) {
		width: var(--bits-popover-anchor-width);
		max-height: var(--bits-popover-content-available-height);
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.tip {
		--ink: var(--info-text);
		display: grid;
		gap: var(--space-2);
		overflow-wrap: anywhere;
	}
	.match {
		--ink: var(--success-text);
	}
	.warning {
		--ink: var(--warning-text);
	}
	.head,
	.actions {
		display: flex;
		gap: var(--space-1) var(--space-2);
		align-items: center;
		flex-wrap: wrap;
	}
	.head {
		color: var(--ink);
		justify-content: space-between;
	}
	.tac {
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.tac,
	.sources,
	.device div {
		font-size: var(--text-sm);
	}
	.device {
		display: grid;
		gap: var(--space-0-5);
	}
	.device div,
	.current,
	p {
		color: var(--text-2);
	}
	p {
		margin: 0;
	}
	.caution {
		color: var(--warning-text);
	}
</style>
