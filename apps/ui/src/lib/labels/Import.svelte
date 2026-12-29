<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import type { LabelCatalog } from '$api/LabelCatalog';
	import type { LabelImportInput } from '$api/LabelImportInput';
	import type { LabelImportReview } from '$api/LabelImportReview';
	import type { LabelImportRow } from '$api/LabelImportRow';
	import { inspectLabelImport, saveLabelTemplate, saveLabelRoll } from '#lib/api/labels.js';
	import { sessionGuard } from '#lib/orders/write-context.js';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Select from '#lib/ui/Select.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import { Images } from './images.js';
	import {
		chooseSource,
		importData,
		missingLayers,
		patchLayer,
		patchPreset,
		readJson,
		tokenFor
	} from './import.js';
	import { Station, failure } from './printers.svelte.js';
	import { pitch, rollDetails } from './rolls.js';
	import { formatMm } from '#lib/print/settings.svelte.js';
	import IconPicker from './IconPicker.svelte';
	import ImageField from './ImageField.svelte';
	import Stage from './Stage.svelte';
	import './labels.css';
	let { catalog, onclose }: { catalog: LabelCatalog; onclose: () => void } = $props();
	const station = new Station(untrack(() => catalog));
	const images = new Images();
	const same = sessionGuard();
	let open = $state(true),
		busy = $state(false),
		repairing = $state(false),
		error = $state(''),
		progress = $state('');
	let presets = $state<FileList>(),
		settings = $state<FileList>(),
		photos = $state<FileList>();
	let input = $state.raw<LabelImportInput>({ presets: [], profiles: {}, images: {} });
	let review = $state.raw<LabelImportReview | null>(null);
	let marked = $state<number[]>([]);
	let index = $state(0);
	let live = true;
	const rows = $derived(review ? [...review.templates, ...review.rolls] : []);
	const current = $derived(rows[index]);
	const locked = $derived(busy || repairing);
	const ready = (r: LabelImportRow) =>
		!r.duplicate && !r.issue && !r.needs_choice && !!(r.template || r.roll);
	const all = $derived(rows.map((_, i) => i).filter((i) => ready(rows[i]!)));
	function select(i: number) {
		index = i;
		const item = rows[i];
		if (item?.template) station.usePaper(item.template.profile);
	}
	async function inspect(data: LabelImportInput, i = 0) {
		if (!same() || !live) return;
		if (new Blob([JSON.stringify(data)]).size > 1024 * 1024)
			throw new Error('Объём данных превышает 1 МБ. Переносите макеты частями.');
		const result = await inspectLabelImport(data);
		if (!same() || !live) return;
		input = data;
		review = result;
		marked = marked.filter((j) => j !== i && rows[j] && ready(rows[j]!));
		select(i);
	}
	async function run(op: () => Promise<void>) {
		if (busy || !live || !same()) return;
		busy = true;
		error = '';
		try {
			await op();
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
			progress = '';
		}
	}
	async function read() {
		const data = importData(
			settings?.[0] ? await readJson(settings[0]) : { profiles: {} },
			presets?.[0] ? await readJson(presets[0]) : []
		);
		if ((photos?.length ?? 0) > 100) throw new Error('Выберите до 100 изображений');
		const missing = new Set(
			data.presets.flatMap((_, i) =>
				missingLayers(data, i).map((n) => {
					const p = data.presets[i] as {
						values: { image?: string; layout?: { layers?: { src?: string }[] } };
					};
					return n === -1 ? p.values.image : p.values.layout?.layers?.[n]?.src;
				})
			)
		);
		for (const file of Array.from(photos ?? [])) {
			const token = tokenFor(file.name);
			if (token && missing.has(token)) data.images[token] = (await images.upload(file)).id;
		}
		await inspect(data);
	}
	function fix(i: number, n: number, pick: { icon: string } | { image: string } | null) {
		void run(() => inspect(patchLayer(input, i, n, pick), i));
	}
	async function keep() {
		let count = 0;
		const selected = marked.filter((i) => ready(rows[i]!));
		for (const i of selected) {
			if (!same() || !live) return;
			const r = rows[i]!;
			progress = 'Сохранение ' + (count + 1) + ' из ' + selected.length;
			try {
				if (r.template) {
					await saveLabelTemplate(r.template);
					images.keep(r.template.spec);
				} else if (r.roll) await saveLabelRoll(r.roll);
				++count;
				marked = marked.filter((id) => id !== i);
			} catch (e) {
				try {
					await inspect(input, i);
				} catch {
					/* Сохраняем причину первого отказа. */
				}
				throw new Error(
					'Сохранено ' + count + ' из ' + selected.length + '. «' + r.name + '». ' + failure(e),
					{ cause: e }
				);
			}
		}
		if (same()) {
			toast.show({ message: 'Перенесено в мастерскую · ' + count, tone: 'success' });
			onclose();
		}
	}
	onDestroy(() => {
		live = false;
		station.dispose();
		images.dispose();
	});
</script>

<Dialog bind:open title="Перенос из Термопринта" size="xl" dismissible={!locked} {onclose}>
	<div class="mw-labels">
		<div class="lbl-flow">
			{#if !review}
				<div>
					Выберите файлы из папки data. Сначала MyWork проверит их и покажет, что можно сохранить в
					общую библиотеку.
				</div>
				<div class="files">
					<label
						>Шаблоны · presets.json<input
							type="file"
							accept=".json"
							bind:files={presets}
							disabled={busy}
						/></label
					>
					<label
						>Рулоны · settings.json<input
							type="file"
							accept=".json"
							bind:files={settings}
							disabled={busy}
						/></label
					>
					<label
						>Изображения из uploads<input
							type="file"
							accept=".png"
							multiple
							bind:files={photos}
							disabled={busy}
						/></label
					>
				</div>
				<div class="lbl-muted">
					Загружаются выбранные рисунки, на которые есть ссылки в макетах. Адрес принтера, очередь и
					история остаются в Термопринте. Настройки рулона сами на принтер не отправляются.
				</div>
			{:else if rows.length}
				<div class="lbl-spread">
					<div class="lbl-flow">
						<Checkbox
							label="Выбрать все доступные"
							indeterminate={!!marked.length && marked.length < all.length}
							disabled={locked || !all.length}
							bind:checked={
								() => !!all.length && all.length === marked.length,
								(v) => (marked = v ? [...all] : [])
							}
						/>
						<div class="list">
							{#each rows as row, i (i)}
								<div class="entry" class:current={index === i}>
									<Checkbox
										label={row.name || 'Без названия'}
										disabled={locked || !ready(row)}
										bind:checked={
											() => marked.includes(i),
											(v) => (marked = v ? [...marked, i] : marked.filter((j) => j !== i))
										}
									/>
									<Button size="sm" disabled={locked} onclick={() => select(i)}>Смотреть</Button>
									<div class="lbl-muted">
										{i < review.templates.length ? 'Макет' : 'Рулон'} · {row.duplicate
											? 'Уже есть'
											: row.issue ||
												(row.needs_choice
													? 'Выберите данные кода'
													: row.conflict
														? 'Отдельная копия'
														: 'Можно перенести')}
									</div>
								</div>
							{/each}
						</div>
					</div>
					{#if current}
						<div class="lbl-flow">
							<h2>{current.name}</h2>
							{#if current.issue}
								<Callout tone="warning">{current.issue}</Callout>
								{#if index < review.templates.length}
									{#each missingLayers(input, index) as n (n)}
										<strong>{n === -1 ? 'Изображение' : 'Слой ' + (n + 1)}</strong>
										<ImageField
											{images}
											onbusy={(v) => (repairing = v)}
											onpick={(pic) => fix(index, n, { image: pic.id })}
										/>
										{#if n !== -1}
											<IconPicker value="" onpick={(icon) => fix(index, n, { icon })} />
											<Button disabled={locked} onclick={() => fix(index, n, null)}
												>Убрать этот слой</Button
											>
										{/if}
									{/each}
									{#if current.issue.includes('Профиль не найден')}
										<Select
											label="Заменить профиль"
											items={catalog.profiles.map((p) => ({ value: p.id, label: rollDetails(p) }))}
											bind:value={
												() => null,
												(v) => {
													if (v)
														void run(() =>
															inspect(patchPreset(input, index, { profile: v }), index)
														);
												}
											}
										/>
									{/if}
								{/if}
							{/if}
							{#if current.roll}
								{@const p = current.roll.profile}
								<div>
									{rollDetails(p)} · {p.dpi} dpi · {p.mode === 'T' ? 'С риббоном' : 'Прямая печать'}
								</div>
								<div>
									Шаг подачи {formatMm(pitch(p))} мм. Длина в команде {p.q_length} мм. Окно {p.window_mm}
									мм, сдвиг {p.x_shift} /
									{p.y_shift} точек.
								</div>
								{#if p.notes}<div class="lbl-muted">{p.notes}</div>{/if}
							{:else if current.template}
								{#if current.previous_code}
									<div>Раньше код содержал «{current.previous_code}».</div>
									<Select
										label="Что записать в код"
										disabled={locked}
										items={[
											{ value: 'number', label: 'Только номер' },
											{ value: 'full', label: 'Весь текст' }
										]}
										bind:value={
											() =>
												current?.needs_choice
													? null
													: String(current?.template?.spec.values.code_source ?? 'number'),
											(v) => {
												if (v) void run(() => inspect(chooseSource(input, index, v), index));
											}
										}
									/>
								{/if}
								{#key current}<Stage
										{station}
										dialog
										allowPrint={false}
										source={{ kind: 'form', spec: current.template.spec }}
									/>{/key}
							{/if}
						</div>
					{/if}
				</div>
			{:else}<div>В выбранных файлах нет шаблонов и рулонов.</div>{/if}
			{#if error}<Callout tone="danger">{error}</Callout>{/if}
			{#if progress}<div role="status">{progress}</div>{/if}
		</div>
	</div>
	{#snippet footer()}
		{#if review}<Button
				disabled={locked}
				onclick={() => {
					marked = [];
					review = null;
					error = '';
					presets = undefined;
					settings = undefined;
					photos = undefined;
				}}>Выбрать заново</Button
			>{/if}
		<Button disabled={locked} onclick={onclose}>Отмена</Button>
		{#if review}
			<Button variant="primary" disabled={locked || !marked.length} onclick={() => void run(keep)}
				>Сохранить отмеченные ({marked.length})</Button
			>
		{:else}
			<Button
				variant="primary"
				{busy}
				disabled={!settings?.length && !presets?.length}
				onclick={() => void run(read)}>Проверить файлы</Button
			>
		{/if}
	{/snippet}
</Dialog>

<style>
	.files {
		display: grid;
		gap: var(--space-4);
	}
	.files label {
		display: grid;
		gap: var(--space-2);
		font-weight: 500;
	}
	input {
		max-width: 100%;
		min-width: 0;
	}
	.list {
		max-height: 50dvh;
		overflow: auto;
	}
	.entry {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: var(--space-2);
		padding: var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.entry .lbl-muted {
		grid-column: 1/-1;
	}
	.entry.current {
		background: var(--accent-soft);
	}
</style>
