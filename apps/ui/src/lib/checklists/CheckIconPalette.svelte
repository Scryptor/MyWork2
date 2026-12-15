<script module lang="ts">
	import { catalog, searchCatalog } from './catalog.js';
	import { compact } from './devices.js';

	const general = [
		{ group: 'Общие', icon: 'custom', label: 'Галочка в круге' },
		{ group: 'Общие', icon: 'custom-port', label: 'Разъём' }
	];
	const labels = new Map([...general, ...catalog].map(({ icon, label }) => [icon, label]));

	export function iconLabel(icon: string) {
		// CheckIcon показывает галочку и для неизвестного значка из старого шаблона.
		return labels.get(icon) ?? labels.get('custom');
	}

	function findIcons(query: string) {
		const term = compact(query);
		const choices = [
			...general.filter(
				(entry) => compact(entry.label).includes(term) || compact(entry.group).includes(term)
			),
			...searchCatalog(query)
		];
		// Разделы с совпадением в названии показываем раньше совпадений по синонимам.
		// Например, по USB первыми идут разъёмы, за ними — передача данных по кабелю.
		const direct = new Set(
			choices.filter((entry) => compact(entry.label).includes(term)).map((entry) => entry.group)
		);
		return choices.sort((a, b) => Number(direct.has(b.group)) - Number(direct.has(a.group)));
	}
</script>

<script lang="ts">
	import Search from '@lucide/svelte/icons/search';
	import { isTextComposition, submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import CheckIcon from './CheckIcon.svelte';

	let {
		icon,
		onselect,
		onclose
	}: {
		icon: string;
		onselect: (icon: string) => void;
		onclose: () => void;
	} = $props();
	let query = $state('');
	const visible = $derived(findIcons(query));

	function selectOnly() {
		if (visible.length === 1) onselect(visible[0]!.icon);
	}
	$effect(() => submitShortcut(selectOnly));

	// Число колонок меняется при масштабировании, а заголовки прерывают ряды сетки.
	function adjacentRow(controls: HTMLElement[], index: number, step: -1 | 1) {
		const origin = controls[index]!;
		const distance = (button: HTMLElement) => Math.abs(button.offsetLeft - origin.offsetLeft);
		let nearest: HTMLElement | undefined;
		for (let i = index + step; i > 0 && i < controls.length; i += step) {
			const button = controls[i]!;
			if (button.offsetTop === origin.offsetTop) continue;
			if (nearest && button.offsetTop !== nearest.offsetTop) break;
			if (!nearest || distance(button) < distance(nearest)) nearest = button;
		}
		return nearest ?? (step < 0 ? controls[0] : undefined);
	}

	function move(event: KeyboardEvent & { currentTarget: HTMLFormElement }) {
		if (
			event.ctrlKey ||
			event.metaKey ||
			event.altKey ||
			event.shiftKey ||
			isTextComposition(event)
		)
			return;
		const next = event.key === 'ArrowRight' || event.key === 'ArrowDown';
		if (!next && event.key !== 'ArrowLeft' && event.key !== 'ArrowUp') return;
		if (!(event.target instanceof HTMLElement)) return;
		if (event.target instanceof HTMLInputElement && event.key !== 'ArrowDown') return;
		// В WebKit Tab может пропускать кнопки. Первой в цепочке оставляем строку поиска.
		const controls = Array.from(
			event.currentTarget.querySelectorAll<HTMLElement>('input, .choices button')
		);
		const index = controls.indexOf(event.target);
		if (index < 0) return;
		event.preventDefault();
		const step = next ? 1 : -1;
		const vertical = event.key === 'ArrowUp' || event.key === 'ArrowDown';
		const target =
			vertical && index > 0 ? adjacentRow(controls, index, step) : controls[index + step];
		target?.focus();
	}
</script>

<Dialog open title="Выберите значок" size="lg" {onclose}>
	<form
		class="palette"
		onkeydowncapture={move}
		onsubmit={(event) => {
			event.preventDefault();
			selectOnly();
		}}
	>
		<TextInput
			ariaLabel="Найти значок"
			type="search"
			placeholder="Найти значок, например USB или камера"
			hint={display.phone || !visible.length
				? undefined
				: 'Нажмите ↓, чтобы перейти к значкам, и Enter, чтобы выбрать.'}
			bind:value={query}
		>
			{#snippet prefix()}<Search size={16} aria-hidden="true" />{/snippet}
		</TextInput>
		{#key query}
			<div class="choices">
				{#each visible as entry, index (entry.icon)}
					{#if visible[index - 1]?.group !== entry.group}
						<h3>{entry.group}</h3>
					{/if}
					<button
						type="button"
						aria-label={'Значок ' + entry.label}
						aria-pressed={icon === entry.icon}
						onclick={() => onselect(entry.icon)}
					>
						<CheckIcon icon={entry.icon} />
						{entry.label}
					</button>
				{:else}
					<div role="status" class="empty">
						<strong>Значки не найдены</strong>
						<span>Попробуйте другое название или раздел.</span>
					</div>
				{/each}
			</div>
		{/key}
	</form>
</Dialog>

<style>
	.palette {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		height: min(65dvh, var(--panel-width));
	}
	:global([data-width='xs']) .palette {
		height: 100%;
	}
	.choices {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, calc(4 * var(--space-8))), 1fr));
		align-content: start;
		gap: var(--space-1-5);
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: var(--space-1);
		margin-inline: calc(-1 * var(--space-1));
	}
	h3 {
		grid-column: 1 / -1;
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: var(--space-2) 0 0;
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-2);
	}
	h3:first-child {
		margin-top: 0;
	}
	h3::after {
		content: '';
		flex: 1;
		border-top: 1px solid var(--border);
	}
	button {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--control-lg);
		padding: var(--space-1-5) var(--space-2);
		border: 1px solid transparent;
		border-radius: var(--radius-md);
		color: var(--text);
		background: var(--surface-2);
		font: inherit;
		font-size: var(--text-sm);
		line-height: var(--leading-tight);
		text-align: left;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	button :global(svg) {
		flex: none;
	}
	button:hover {
		background: var(--surface-3);
	}
	button[aria-pressed='true'] {
		color: var(--accent-text);
		background: var(--accent-soft);
		border-color: var(--accent);
		font-weight: 600;
	}
	.empty {
		grid-column: 1 / -1;
		display: grid;
		gap: var(--space-1);
		padding: var(--space-8) var(--space-2);
		color: var(--text-3);
		text-align: center;
	}
	.empty strong {
		color: var(--text);
		font-weight: 600;
	}
</style>
