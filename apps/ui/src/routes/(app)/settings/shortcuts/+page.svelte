<script lang="ts">
	import { onDestroy } from 'svelte';
	import { SCAN_GAP_MS } from '#lib/design/scanner.js';
	import {
		captureShortcut,
		shortcutActions,
		workspaceKeys,
		type ShortcutAction
	} from '#lib/design/workspace-keys.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Kbd from '#lib/ui/Kbd.svelte';

	const t = ru.shortcuts;
	let recording = $state<ShortcutAction | null>(null);
	let error = $state('');
	let pending: ReturnType<typeof setTimeout> | undefined;

	function cancelPending() {
		clearTimeout(pending);
		pending = undefined;
	}

	onDestroy(cancelPending);

	function stop() {
		cancelPending();
		recording = null;
		error = '';
	}

	function start(event: MouseEvent, action: ShortcutAction) {
		if (recording === action) return stop();
		// Safari does not focus a button when clicked with the mouse.
		if (event.currentTarget instanceof HTMLButtonElement) event.currentTarget.focus();
		cancelPending();
		recording = action;
		error = '';
	}

	function record(event: KeyboardEvent, action: ShortcutAction) {
		if (recording !== action || event.key === 'Tab') return;
		event.preventDefault();
		event.stopPropagation();
		if (event.key === 'Escape') return stop();
		if (event.repeat) return;
		const spec = captureShortcut(event);
		if (spec === null) return;
		const burst = pending !== undefined;
		cancelPending();
		// В серии сканера пропускаем все символы, включая завершающий Enter.
		if (!event.ctrlKey && !event.metaKey && !event.altKey && event.key.length === 1) {
			pending = setTimeout(() => {
				pending = undefined;
				if (!burst) assign(action, spec);
			}, SCAN_GAP_MS + 1);
		} else if (!burst || event.key !== 'Enter') {
			assign(action, spec);
		}
	}

	function assign(action: ShortcutAction, spec: string) {
		const issue = workspaceKeys.change(action, spec);
		if (!issue) return stop();
		if (typeof issue === 'object') error = issue.message;
		else error = issue === 'reserved' || issue === 'modifier' ? t[issue] : t.conflict(t[issue]);
	}

	function reset() {
		stop();
		error = workspaceKeys.reset()?.message ?? '';
	}
</script>

<h1>{t.settings}</h1>
<Card>
	<div class="keys">
		<p>{ru.settings.thisComputer}</p>
		<p>{t.instructions}</p>
		<dl>
			{#each shortcutActions as action (action)}
				<div class="row">
					<dt>{t[action]}</dt>
					<dd>
						<Button
							size="sm"
							aria-label={t.change(t[action])}
							aria-pressed={recording === action}
							data-mw-shortcut-recording={recording === action ? '' : undefined}
							variant={recording === action ? 'primary' : 'secondary'}
							onclick={(event) => start(event, action)}
							onkeydown={(event) => record(event, action)}
							onblur={stop}
						>
							{#if recording === action}{t.recording}
							{:else}<Kbd shortcut={workspaceKeys.value[action]} hint={false} />{/if}
						</Button>
					</dd>
					{#if recording === action && error}
						<div class="error"><Callout tone="danger">{error}</Callout></div>
					{/if}
				</div>
			{/each}
		</dl>
		<Button disabled={!workspaceKeys.changed} onclick={reset}>{t.reset}</Button>
		{#if !recording && error}<Callout tone="danger">{error}</Callout>{/if}
	</div>
</Card>

<style>
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
	.keys {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-3);
	}
	p {
		margin: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	dl {
		margin: 0;
		width: 100%;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2) 0;
		border-top: 1px solid var(--border);
	}
	dt {
		flex: 1 1 auto;
		font-size: var(--text-md);
	}
	dd {
		margin: 0 0 0 auto;
	}
	.error {
		width: 100%;
	}
</style>
