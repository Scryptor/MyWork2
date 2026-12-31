<script lang="ts">
	import type { LabelSpec } from '$api/LabelSpec';
	import type { LabelCatalog } from '$api/LabelCatalog';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Button from '#lib/ui/Button.svelte';
	import DateInput from '#lib/ui/DateInput.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import MoneyInput from '#lib/ui/MoneyInput.svelte';
	import Select from '#lib/ui/Select.svelte';
	import TextInput from '#lib/ui/TextInput.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import QrIconField from '#lib/qr/QrIconField.svelte';
	import { formatMoney, parseMoney } from '#lib/format/money.js';
	import { fields, optionsOf, directions } from './forms.js';
	import type { Images } from './images.js';
	import NumberField from './NumberField.svelte';
	import ImageField from './ImageField.svelte';
	import IconPicker from './IconPicker.svelte';

	let {
		catalog,
		spec,
		images,
		manage,
		system = false,
		onform,
		onchange,
		invalid = $bindable(false)
	}: {
		catalog: LabelCatalog;
		spec: LabelSpec;
		images: Images;
		manage: boolean;
		system?: boolean;
		onform: (id: string) => void;
		onchange: (s: LabelSpec) => void;
		invalid?: boolean;
	} = $props();
	const quick = ['text', 'electronics', 'serial', 'barcode'];
	const forms = $derived(
		catalog.forms.filter((f) => f.id !== 'editor' && (manage || f.id !== 'probe'))
	);
	const form = $derived(forms.find((f) => f.id === spec.template)!);
	const items = $derived(forms.map((f) => ({ value: f.id, label: f.name })));
	const fonts = $derived(optionsOf(catalog.fonts));
	const values = $derived(spec.values);
	const codeField = $derived(form.id === 'code2d' ? 'kind' : 'code');
	const options = $derived.by(() => {
		const all = fields(form);
		const code = values[codeField] ?? all.find((f) => f.name === codeField)?.default;
		return code === 'qr' ? all : all.filter((field) => field.type !== 'qr_icon');
	});
	let uploading = $state(false),
		priceError = $state(false);
	$effect(() => {
		invalid = uploading || priceError;
	});
	function change(key: string, value: unknown) {
		const next = { ...values, [key]: value };
		if (key === codeField && value !== 'qr' && next.qr_icon) next.qr_icon = '';
		onchange({ ...spec, values: next });
	}
</script>

<div class="lbl-flow">
	<div class="lbl-row" role="group" aria-label="Частые формы">
		{#each quick as id (id)}
			<Button
				size="sm"
				variant={id === form.id ? 'secondary' : 'ghost'}
				aria-pressed={id === form.id}
				onclick={() => onform(id)}>{forms.find((f) => f.id === id)?.name}</Button
			>
		{/each}
	</div>
	<Select
		label="Форма этикетки"
		{items}
		bind:value={
			() => form.id,
			(v) => {
				if (v) onform(v);
			}
		}
	/>
	{#if form.id === 'probe' && system}
		<div class="lbl-muted">
			Сверьте рамку на этикетке с предпросмотром. Если края обрезаны, проверьте размер бумаги,
			масштаб 100 % в драйвере и сдвиг отпечатка в настройках рулона.
		</div>
	{:else if form.id !== 'text' && form.description}
		<div class="lbl-muted">{form.description}</div>
	{/if}
	<div class="fields">
		{#each options as field (field.name)}
			{@const val = values[field.name] ?? (values[field.name] === null ? null : field.default)}
			{@const name = field.name}
			{@const label = field.label}
			{@const help = field.help || undefined}
			<div
				class:wide={['textarea', 'image', 'icon', 'qr_icon', 'multi'].includes(field.type) ||
					field.name === 'kind' ||
					(field.type === 'text' && String(val).length > 22)}
			>
				{#if field.type === 'textarea'}
					<Textarea
						{label}
						{help}
						minRows={form.id === 'text' ? 4 : 3}
						placeholder={field.placeholder}
						maxlength={4000}
						bind:value={() => String(val ?? ''), (v) => change(name, v)}
					/>
					{#if form.id === 'text'}<div class="auto">
							Авторазмер · текст подстраивается под ширину и высоту этикетки
						</div>{/if}
				{:else if field.type === 'select'}
					<Select
						{label}
						{help}
						items={name === 'font'
							? fonts
							: (field.options ?? []).map(([value, label]) => ({ value, label }))}
						bind:value={() => String(val ?? ''), (v) => change(name, v)}
					/>
				{:else if field.type === 'checkbox'}
					<Checkbox {label} hint={help} bind:checked={() => !!val, (v) => change(name, v)} />
				{:else if field.type === 'multi'}
					{@const checked = Array.isArray(val) ? val : []}
					<fieldset>
						<legend>{label}</legend>
						{#each field.options ?? [] as [id, caption] (id)}
							<Checkbox
								label={caption}
								disabled={!checked.includes(id) && checked.length >= 4}
								bind:checked={
									() => checked.includes(id),
									(on) => change(name, on ? [...checked, id] : checked.filter((x) => x !== id))
								}
							/>
						{/each}
					</fieldset>
				{:else if field.type === 'date'}
					<DateInput
						{label}
						hint={help}
						bind:value={() => (val ? String(val) : null), (v) => change(name, v ?? '')}
					/>
				{:else if field.type === 'image'}
					<ImageField
						{images}
						label={val ? 'Заменить изображение' : 'Загрузить изображение'}
						onbusy={(v) => (uploading = v)}
						onpick={(pic) => change(name, pic.id)}
					/>
				{:else if field.type === 'qr_icon'}
					<QrIconField
						target={spec}
						value={String(val ?? '')}
						onbusy={(v) => (uploading = v)}
						onchange={(v) => change(name, v)}
					/>
				{:else if field.type === 'icon'}
					<IconPicker
						value={String(val ?? '')}
						onpick={(id) => change(name, id)}
						optional={form.id !== 'icon_text'}
					/>
				{:else if field.type === 'number' || field.type === 'range'}
					<NumberField
						{label}
						{help}
						min={field.min}
						max={field.max}
						integer={field.integer}
						value={typeof val === 'number' ? val : null}
						onchange={(v) => change(name, v)}
					/>
					{#if field.type === 'range'}<input
							type="range"
							aria-label={label + ' · ползунок'}
							min={field.min}
							max={field.max}
							value={Number(val)}
							oninput={(e) => change(name, e.currentTarget.valueAsNumber)}
						/>{/if}
				{:else if name === 'price'}
					<MoneyInput
						{label}
						{help}
						currency={String(values.currency ?? '')}
						nullable={false}
						bind:invalid={priceError}
						bind:value={
							() => parseMoney(String(val ?? '')),
							(v) =>
								change(
									name,
									v === null ? '' : formatMoney(v, { currency: null }).replace(/\s/g, '')
								)
						}
					/>
				{:else}
					<TextInput
						{label}
						{help}
						placeholder={field.placeholder}
						maxlength={4000}
						bind:value={() => String(val ?? ''), (v) => change(name, v)}
					/>
				{/if}
			</div>
		{/each}
	</div>
	{#if form.id !== 'probe'}
		<div>
			<SegmentedControl
				label="Ориентация"
				options={directions}
				bind:value={
					() => String(values.orientation ?? 'landscape'), (v) => change('orientation', v)
				}
			/>
		</div>
	{/if}
</div>

<style>
	.fields {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-3);
		align-items: end;
	}
	.wide {
		grid-column: 1/-1;
	}
	.auto {
		color: var(--text-3);
		margin-top: var(--space-1);
		font-size: var(--text-sm);
	}
	fieldset {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(10rem, 1fr));
		gap: var(--space-2);
		padding: var(--space-2) 0;
		border: 0;
	}
	input[type='range'] {
		width: 100%;
		accent-color: var(--accent);
	}
	:global([data-width='xs']) .fields {
		grid-template-columns: minmax(0, 1fr);
	}
</style>
