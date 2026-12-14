<script lang="ts">
	import { ru } from '#lib/i18n/ru.js';
	import Field from '#lib/ui/Field.svelte';
	import { formatPairingCode, withoutSeparators } from './pairing-code.js';

	let {
		value = $bindable(''),
		label,
		disabled = false,
		onenter
	}: {
		value: string;
		label: string;
		disabled?: boolean;
		onenter?: () => void;
	} = $props();
	const id = $props.id();
	let text = $state('');
	let invalid = $state(false);

	function update(input: HTMLInputElement) {
		const raw = input.value;
		const before = withoutSeparators(raw.slice(0, input.selectionStart ?? raw.length));
		const digits = withoutSeparators(raw);
		invalid = !/^\d{0,6}$/.test(digits);
		text = invalid ? raw : formatPairingCode(digits);
		value = !invalid && digits.length === 6 ? digits : '';
		if (input.value !== text) {
			input.value = text;
			const cursor = formatPairingCode(before).length;
			input.setSelectionRange(cursor, cursor);
		}
	}
</script>

<Field {label} {id} error={invalid ? ru.network.sixDigits : undefined} hint={ru.network.dashHint}>
	{#snippet children(f)}
		<div class="mw-box code-box" class:invalid class:disabled>
			<div class="track">
				{#if !invalid}
					<span class="mask" aria-hidden="true"
						>{' '.repeat(text.length)}{'___–___'.slice(text.length)}</span
					>
				{/if}
				<input
					id={f.id}
					type="text"
					inputmode="numeric"
					autocomplete="one-time-code"
					aria-describedby={f.describedBy}
					aria-invalid={f.invalid ? 'true' : undefined}
					value={text}
					{disabled}
					oninput={(event) => update(event.currentTarget)}
					onkeydown={(event) => {
						if (event.isComposing) return;
						if (event.key === 'Enter') onenter?.();
						const input = event.currentTarget;
						// Удаление на границе групп должно убирать цифру, а не разделитель.
						if (!invalid && text.length > 3 && input.selectionStart === input.selectionEnd) {
							if (event.key === 'Backspace' && input.selectionStart === 4)
								input.setSelectionRange(3, 3);
							if (event.key === 'Delete' && input.selectionStart === 3)
								input.setSelectionRange(4, 4);
						}
					}}
				/>
			</div>
		</div>
	{/snippet}
</Field>

<style>
	.code-box {
		height: var(--control-lg);
		cursor: text;
	}
	.track {
		position: relative;
		width: 100%;
		font-family: var(--font-mono);
		font-size: var(--text-xl);
		font-weight: 600;
		letter-spacing: var(--space-1);
	}
	.mask {
		position: absolute;
		inset: 0;
		pointer-events: none;
		color: var(--text-3);
		white-space: pre;
	}
	input {
		position: relative;
		display: block;
		font: inherit;
		letter-spacing: inherit;
		width: 100%;
		padding: 0;
		border: 0;
		outline: none;
		color: inherit;
		background: transparent;
	}
</style>
