<!-- «Внешний вид» (spec 6.8): kept on this computer only; every field applies at once. -->
<script lang="ts">
	import ChevronUp from '@lucide/svelte/icons/chevron-up';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import PanelLeft from '@lucide/svelte/icons/panel-left';
	import { app } from '#lib/app/context.svelte.js';
	import { sectionOrder } from '#lib/app/section-order.svelte.js';
	import { DEFAULT_PREFS, display, prefs } from '#lib/design/prefs.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import { scaleLabel } from '#lib/settings/size.js';
	import Button from '#lib/ui/Button.svelte';
	import Card from '#lib/ui/Card.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import HelpHint from '#lib/ui/HelpHint.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import Section from '#lib/ui/Section.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { REQUIRED_BORDERS, UI_SCALES } from '#lib/design/display.js';
	import '#lib/ui/field.css';

	const t = ru.settings;
	const sections = $derived(sectionOrder.items(app));
	const THEMES = (['system', 'light', 'dark'] as const).map((value) => ({
		value,
		label: ru.app.themes[value]
	}));
	const SIZES = [
		{ value: 'auto' as const, label: t.sizeAuto },
		...UI_SCALES.map((value) => ({ value, label: scaleLabel(value) }))
	];
	const DENSITIES = (['comfortable', 'compact'] as const).map((value) => ({
		value,
		label: t.densities[value]
	}));
	const BORDERS = REQUIRED_BORDERS.map((value) => ({
		value,
		label: t.requiredBorders[value]
	}));
	const autoHint = $derived(
		prefs.value.scale === 'auto' ? t.autoHint(scaleLabel(display.value.scale)) : undefined
	);
</script>

<h1 class="title">{t.appearance}</h1>

<Card>
	<div class="fields">
		<p class="note">{t.thisComputer}</p>
		<div class="field">
			<span class="label">{t.theme}</span>
			<SegmentedControl
				label={t.theme}
				options={THEMES}
				bind:value={() => prefs.value.theme, (v) => prefs.set({ theme: v })}
			/>
		</div>
		{#if display.phone}
			<!-- Six sizes do not fit a phone in a row: a list instead. Only on a phone: in a wider window
			     150 % may make it narrow, and the control must not change under the pointer (it wraps). -->
			<div class="field wide">
				<Select
					label={t.size}
					help={ru.help.appearance.size}
					items={SIZES}
					hint={autoHint}
					bind:value={() => prefs.value.scale, (v) => v !== null && prefs.set({ scale: v })}
				/>
			</div>
		{:else}
			<div class="field">
				<span class="head">
					<span class="label">{t.size}</span>
					<HelpHint title={t.size} text={ru.help.appearance.size} />
				</span>
				<SegmentedControl
					label={t.size}
					options={SIZES}
					bind:value={() => prefs.value.scale, (v) => prefs.set({ scale: v })}
				/>
				{#if autoHint}<p class="note">{autoHint}</p>{/if}
			</div>
		{/if}
		<div class="field">
			<span class="head">
				<span class="label">{t.density}</span>
				<HelpHint title={t.density} text={ru.help.appearance.density} />
			</span>
			<SegmentedControl
				label={t.density}
				options={DENSITIES}
				bind:value={() => prefs.value.density, (v) => prefs.set({ density: v })}
			/>
		</div>
		<div class="field">
			<span class="label">{t.requiredBorder}</span>
			<SegmentedControl
				label={t.requiredBorder}
				options={BORDERS}
				bind:value={() => prefs.value.requiredBorder, (v) => prefs.set({ requiredBorder: v })}
			/>
			<div class="sample">
				<span class="mw-box missing preview">{t.emptyFieldExample}</span>
				<Button
					variant="ghost"
					disabled={prefs.value.requiredBorder === DEFAULT_PREFS.requiredBorder}
					onclick={() => prefs.set({ requiredBorder: DEFAULT_PREFS.requiredBorder })}
					>{t.resetBorder}</Button
				>
			</div>
		</div>
	</div>
</Card>

{#if !display.phone && sections.length > 1}
	<Card>
		<Section title={t.sectionOrder} icon={PanelLeft} region>
			{#snippet actions()}
				<Button
					size="sm"
					variant="ghost"
					disabled={sectionOrder.isDefault}
					onclick={sectionOrder.reset}>{t.resetOrder}</Button
				>
			{/snippet}
			<ol class="sections">
				{#each sections as section, i (section.id)}
					{@const Icon = section.icon}
					<li>
						<Icon size={16} aria-hidden="true" />
						<span>{section.label}</span>
						<IconButton
							icon={ChevronUp}
							label={t.sectionUp(section.label)}
							disabled={i === 0}
							onclick={() => sectionOrder.move(sections, i, -1)}
						/>
						<IconButton
							icon={ChevronDown}
							label={t.sectionDown(section.label)}
							disabled={i === sections.length - 1}
							onclick={() => sectionOrder.move(sections, i, 1)}
						/>
					</li>
				{/each}
			</ol>
		</Section>
	</Card>
{/if}

<style>
	.sections {
		padding: 0;
		margin: 0;
		list-style: none;
	}
	.sections li {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding-block: var(--space-1);
		color: var(--text-2);
	}
	.sections li + li {
		border-top: 1px solid var(--border);
	}
	.sections span {
		flex: 1;
		color: var(--text);
	}
	.title {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
	.fields {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-4);
	}
	.field {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		max-width: 100%;
	}
	.field.wide {
		align-self: stretch;
	}
	.sample {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-1);
	}
	.preview {
		flex: 1 1 auto;
		width: auto;
		height: auto;
		min-height: var(--control-md);
		color: var(--required-hue);
		pointer-events: none;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.label {
		font-size: var(--text-sm);
		font-weight: 600;
	}
	.note {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
