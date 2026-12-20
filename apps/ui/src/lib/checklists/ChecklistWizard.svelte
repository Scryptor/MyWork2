<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import type { ChecklistItem } from '$api/ChecklistItem';
	import DropdownMenu from '#lib/ui/DropdownMenu.svelte';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import PortPositions from './PortPositions.svelte';
	import type { Checklist } from '$api/Checklist';
	import type { ChecklistTemplate } from '$api/ChecklistTemplate';
	import type { ChecklistTemplates } from '$api/ChecklistTemplates';
	import type { ChecklistTemplateUsage } from '$api/ChecklistTemplateUsage';
	import type { Order } from '$api/Order';
	import type { Media } from '#lib/orders/photos.svelte.js';
	import { loadTemplates, loadTemplateUsage } from '#lib/api/checklists.js';
	import { app } from '#lib/app/context.svelte.js';
	import { leaveGuard } from '#lib/navigation/leave-guard.svelte.js';
	import { sameValue } from '#lib/orders/merge.js';
	import {
		hasTemplateChanges,
		sameComposition,
		templateChangeLabel,
		type TemplateChange
	} from './intake-template.js';
	import { ApiError, errorReason } from '#lib/api/client.js';
	import { formatFull } from '#lib/format/date.js';
	import { countLabel, plural } from '#lib/format/plural.js';
	import { display } from '#lib/design/prefs.svelte.js';
	import { submitShortcut } from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import { openPreview } from '#lib/print/print.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Dialog from '#lib/ui/Dialog.svelte';
	import ConfirmDialog from '#lib/ui/ConfirmDialog.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import Button from '#lib/ui/Button.svelte';
	import Checkbox from '#lib/ui/Checkbox.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import Textarea from '#lib/ui/Textarea.svelte';
	import ClipboardCheck from '@lucide/svelte/icons/clipboard-check';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import Images from '@lucide/svelte/icons/images';
	import FileCheck from '@lucide/svelte/icons/file-check-2';
	import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
	import ArrowRight from '@lucide/svelte/icons/arrow-right';
	import Printer from '@lucide/svelte/icons/printer';
	import { combineTemplates, matchesDevice, modelDevice, suggestion } from './suggestions.js';
	import { outlineFor, portName } from './positions.js';
	import {
		ChecklistConflict,
		olderThanIntake,
		currentIntake,
		previousResult,
		sameInspection,
		blank,
		restartInspection,
		changeTemplate,
		type TemplateAction,
		labels,
		commentLength,
		commentLimit,
		pendingByGroup,
		sectionStatus,
		skipRemaining,
		summary
	} from './inspection.js';
	import TemplateLibrary from './TemplateLibrary.svelte';
	import DefectPhotos from './DefectPhotos.svelte';
	import CheckRows from './CheckRows.svelte';
	import SkipChecksDialog from './SkipChecksDialog.svelte';

	type Stage = 'intake' | 'outgoing';
	let {
		uploadsBlocked,
		order,
		draft,
		templateChange = null,
		ondraft,
		media,
		deviceType,
		brand,
		model,
		readonly,
		onclose,
		onsave,
		onadd
	}: {
		order?: Order;
		draft?: Checklist | null;
		templateChange?: TemplateChange | null;
		ondraft?: (value: Checklist | null, change: TemplateChange | null) => void;
		media: Media;
		uploadsBlocked?: string;
		deviceType: string;
		brand: string;
		model: string;
		readonly: boolean;
		onclose: () => void;
		onsave: (stage: Stage, value: Checklist | null, replaceVersion?: number) => Promise<void>;
		onadd?: () => void;
	} = $props();
	const compact = $derived(display.phone && display.value.layoutWidth < 320);
	const steps = [
		{ label: 'Проверки', icon: ListChecks },
		{ label: 'Фото дефектов', icon: Images },
		{ label: 'Итоги', icon: FileCheck }
	];
	const stages = [
		{ id: 'intake', label: 'Приём' },
		{ id: 'outgoing', label: 'Выдача' }
	] as const;
	let stage = $state<Stage>(
		untrack(() =>
			order?.outgoing_checklist &&
			!olderThanIntake(order.outgoing_checklist_stamp, order.received_by?.at)
				? 'outgoing'
				: 'intake'
		)
	);
	let step = $state(0);
	let wizard = $state<HTMLDivElement>();
	let loading = $state(true);
	let library = $state.raw<ChecklistTemplates>({ version: 0, templates: [] });
	let usage = $state.raw<ChecklistTemplateUsage[]>();
	let initialUsage = $state.raw<ChecklistTemplateUsage[]>();
	let loadingUsage = false;
	let started = false;
	let listError = $state('');
	let busy = $state(false);
	let error = $state('');
	let showTemplates = $state(false);
	let port = $state.raw<ChecklistItem | null>(null);
	let checks = $state<CheckRows>();
	let confirm = $state.raw<{
		title: string;
		description: string;
		label: string;
		lost?: string[];
		run: () => void;
	} | null>(null);
	let choosingReason = $state(false);
	let restarted = $state(false);
	let undo = $state.raw<
		| { kind: 'skip'; previous: Checklist; count: number }
		| { kind: 'restart'; previous: Checklist }
		| null
	>(null);
	const detail = $derived([order ? '№ ' + order.id : '', brand, model].filter(Boolean).join(' '));
	const device = $derived(modelDevice(deviceType, brand, model));
	const templates = $derived(combineTemplates(library.templates));
	const suggested = $derived(suggestion(templates, deviceType, device, initialUsage));
	const original = $derived(
		stage === 'outgoing' ? order?.outgoing_checklist : (order?.checklist ?? draft)
	);
	const stamp = $derived(
		stage === 'outgoing' ? order?.outgoing_checklist_stamp : order?.checklist_stamp
	);
	const older = $derived(olderThanIntake(stamp, order?.received_by?.at));
	const previous = $derived(
		stage === 'outgoing'
			? currentIntake(order?.checklist, order?.checklist_stamp, order?.received_by?.at)
			: null
	);
	const base = $derived(
		original ?? (previous ? restartInspection(previous) : blank(suggested.template))
	);
	const waiting = $derived(loading && !original && !previous);
	let changes = $state.raw<Checklist | null>(null);
	const sheet = $derived(changes ?? base);
	const libraryTemplate = $derived(
		order && sheet.published_template_id
			? { ...sheet.template, id: sheet.published_template_id }
			: sheet.template
	);
	const explanation = $derived.by(() => {
		if (
			loading ||
			original ||
			previous ||
			!device ||
			suggested.ambiguous ||
			sheet.template !== suggested.template
		)
			return '';
		const target = device.brand + ' ' + device.model;
		const count = initialUsage?.find((entry) => entry.id === sheet.template.id)?.count;
		if (count) return 'Для ' + target + ' применяли ' + countLabel(count, ['раз', 'раза', 'раз']);
		return matchesDevice(sheet.template, device) ? 'Шаблон назначен для ' + target : '';
	});
	let pendingTemplate = $state<TemplateChange | null>(
		untrack(() => templateChange && { ...templateChange })
	);
	const dirty = $derived(
		(!!changes && !sameInspection(changes, base)) ||
			!!pendingTemplate?.enabled !== !!templateChange?.enabled
	);
	const stats = $derived(summary(sheet));
	const hasContent = $derived(
		(!!original && !older) ||
			sheet.results.length > 0 ||
			sheet.photos.length > 0 ||
			!!sheet.note.trim() ||
			(!order && !sameValue(sheet.template, base.template))
	);
	const canEdit = $derived(!readonly && !busy && !waiting && !media.pending.length);
	const noteLength = $derived(commentLength(sheet.note));
	const noteTooLong = $derived(noteLength > commentLimit);
	const canSave = $derived(canEdit && hasContent && !noteTooLong);
	const skipLabel = $derived(
		'Пропустить ' + countLabel(stats.pending, ['проверку', 'проверки', 'проверок']) + '…'
	);
	const sections = $derived(
		[...pendingByGroup(sheet)].map(([group, count]) => ({
			label: group,
			description: sectionStatus(count),
			onselect: () => checks?.jump(group)
		}))
	);
	const rows = $derived(
		sheet.template.items.map((item) => {
			const before = previousResult(previous, item, sheet.template.id);
			const oldLabel = before && previous?.template.items.find((i) => i.key === item.key)?.label;
			return {
				item,
				answer: sheet.results.find((r) => r.key === item.key),
				before,
				oldLabel: oldLabel !== item.label ? oldLabel : undefined
			};
		})
	);
	const missingDefects = $derived(
		previous?.template.items.flatMap((item) => {
			const defect = previous.results.find((r) => r.key === item.key && r.status === 'defect');
			return defect && !rows.some((r) => r.before === defect) ? [{ item, defect }] : [];
		}) ?? []
	);
	async function load() {
		loading = true;
		listError = '';
		try {
			library = await loadTemplates();
		} catch (e) {
			listError = errorReason(e);
		} finally {
			loading = false;
		}
	}
	async function loadUsage() {
		if (!device || usage || loadingUsage) return;
		loadingUsage = true;
		try {
			// Ответ истории не блокирует форму. После начала осмотра обновляем только список шаблонов.
			usage = await loadTemplateUsage(device);
			if (!started && !changes && !original && !previous && !port) initialUsage = usage;
		} catch {
			// Если история недоступна, остаются назначения и общая форма.
		} finally {
			loadingUsage = false;
		}
	}

	function openLibrary() {
		started = true;
		showTemplates = true;
		void loadUsage();
	}

	onMount(() => {
		void load();
		if (!readonly && !original && !previous) void loadUsage();
	});

	function publication(source: ChecklistTemplate, enabled: boolean): TemplateChange {
		if (!enabled && pendingTemplate?.deviceChanged && pendingTemplate.source.id === source.id)
			return { source, enabled, deviceChanged: true };
		return { source, enabled };
	}

	function update(next: Checklist, action?: TemplateAction) {
		if (action === 'library' || action === 'published') {
			// Повторный выбор той же формы не отменяет отказ от общей записи.
			pendingTemplate =
				pendingTemplate?.enabled === false && pendingTemplate.source.id === next.template.id
					? publication(next.template, false)
					: null;
		} else if (!order && next.template !== sheet.template && app.can('settings_manage')) {
			// Даже при временном возврате к исходному составу помним «только в заказе».
			const source = pendingTemplate?.source ?? sheet.template;
			const enabled = action !== 'local' && (pendingTemplate?.enabled ?? true);
			pendingTemplate =
				enabled && sameComposition(source, next.template) ? null : publication(source, enabled);
		}
		// Отмена до исходного листа возвращает и предложение выбрать шаблон модели.
		changes = next === base ? null : next;
		undo = null;
		error = '';
	}
	function select(t: ChecklistTemplate, action: TemplateAction = 'library') {
		if (confirm) return;
		const positioning = action === 'position';
		const opener = port;
		if (action === 'library' || action === 'published') showTemplates = false;
		// В черновике выдачи ещё нет. Новая форма сразу становится источником
		// последующих правок и сохранения при приёме.
		const next = changeTemplate(
			sheet,
			t,
			action === 'published' && !order ? 'publishDraft' : action
		);
		function apply() {
			port = null;
			showTemplates = false;
			update(next, action);
			step = 0;
			if (opener) {
				const row =
					t.items.find((i) => i.key === opener.key) ??
					t.items.find(
						(i) =>
							i.icon === opener.icon && i.group === opener.group && portName(i) === portName(opener)
					);
				if (row) void tick().then(() => checks?.focusRow(row.key));
			}
		}
		const lost = sheet.results
			.filter((r) => !next.results.includes(r))
			.map((r) =>
				[sheet.template.items.find((i) => i.key === r.key)?.label, labels[r.status], r.note]
					.filter(Boolean)
					.join(' · ')
			);
		const replacesCustomItems =
			action === 'library' &&
			!sameComposition(
				sheet.template,
				templates.find((entry) => entry.id === libraryTemplate.id)
			) &&
			!sameComposition(sheet.template, t);
		if (lost.length || replacesCustomItems) {
			confirm = {
				title: positioning ? 'Изменить расположение разъёмов?' : 'Заменить форму?',
				description: lost.length
					? 'Следующие отметки и примечания будут удалены. Остальные результаты, фото и общий комментарий сохранятся.'
					: 'Состав проверок в заказе отличается от шаблона. При замене можно потерять добавленные пункты и расположение разъёмов. Отметки, фото и общий комментарий сохранятся.',
				lost,
				label: positioning ? 'Изменить' : 'Заменить',
				run: apply
			};
		} else apply();
	}
	function leave(run: () => void) {
		if (busy || showTemplates || port || confirm || choosingReason) return;
		if (dirty)
			confirm = {
				title: 'Оставить изменения без сохранения?',
				description:
					'Изменения списка, отметки и подписи будут потеряны. Загруженные снимки останутся в галерее.',
				label: 'Не сохранять',
				run
			};
		else run();
	}
	leaveGuard({
		editor: () => (dirty ? true : null),
		unsaved: () => true,
		saved: async () => {
			leave(onclose);
			return false;
		}
	});

	function switchStage(next: Stage) {
		if (next !== stage)
			leave(() => {
				changes = null;
				undo = null;
				restarted = false;
				error = '';
				stage = next;
				step = 0;
			});
	}
	function skip(reason: string) {
		const old = sheet;
		const next = skipRemaining(old, reason);
		choosingReason = false;
		if (next === old) return;
		update(next);
		undo = { kind: 'skip', previous: old, count: next.results.length - old.results.length };
	}
	function undoChange() {
		if (undo?.kind === 'restart') restarted = false;
		if (undo) update(undo.previous);
	}
	async function save(print = false, remove = false, replaceVersion?: number) {
		if (!(remove ? canEdit : canSave) || showTemplates || port || confirm || choosingReason) return;
		if (older && !remove && !dirty) {
			error =
				'Результаты совпадают с прошлым обращением. Для новой проверки добавьте комментарий в разделе «Итоги».';
			return;
		}
		if (older && dirty && !replaceVersion && order && !remove) {
			const expected = order.version;
			confirm = {
				title: 'Заменить прошлую проверку?',
				description:
					'При последнем приёме в заказе остались прежние результаты. После сохранения на их месте будет доступен новый чек-лист.',
				label: 'Заменить',
				run: () => void save(print, remove, expected)
			};
			return;
		}
		busy = true;
		error = '';
		try {
			if (order) await onsave(stage, remove ? null : sheet, replaceVersion);
			else ondraft?.(remove ? null : sheet, remove ? null : pendingTemplate);
			onclose();
			if (print && order)
				openPreview('intake_act', { orderId: order.id, checklist: stage }, undefined, 1);
		} catch (e) {
			if (e instanceof ChecklistConflict) {
				const remote = stage === 'intake' ? e.current.checklist : e.current.outgoing_checklist;
				if (remove && !remote) {
					onclose();
					return;
				}
				const details = remote
					? 'Сейчас в заказе отмечено ' +
						remote.results.length +
						' из ' +
						remote.template.items.length +
						'. Дефектов ' +
						summary(remote).defect +
						', фото ' +
						remote.photos.length +
						'.'
					: 'Проверка удалена.';
				confirm = {
					title: e.message,
					description:
						details +
						(remove
							? ' Если продолжить, эта проверка будет удалена.'
							: ' Если продолжить, ваши данные заменят эту проверку целиком.'),
					label: remove ? 'Убрать' : 'Заменить моими',
					run: () => void save(print, remove, e.current.version)
				};
				return;
			}
			error =
				e instanceof ApiError && e.code === 'conflict'
					? 'Заказ изменился на другом рабочем месте. Ваши отметки остаются здесь. Откройте заказ заново, чтобы сверить изменения.'
					: errorReason(e);
		} finally {
			busy = false;
		}
	}
	function removeSheet() {
		confirm = {
			title: 'Убрать чек-лист?',
			description: 'Проверка и описания дефектов будут удалены. Исходные фото останутся в галерее.',
			label: 'Убрать',
			run: () => void save(false, true)
		};
	}
	$effect(() =>
		submitShortcut(() => {
			if (wizard && layers.takesInput(wizard)) void save();
		})
	);
</script>

<Dialog
	bind:open={
		() => true,
		(v) => {
			if (!v) leave(onclose);
		}
	}
	title="Чек-лист устройства"
	icon={compact ? undefined : ClipboardCheck}
	detail={display.phone ? undefined : detail}
	size="xl"
	dismissible={!busy}
>
	<div
		class="wizard"
		bind:this={wizard}
		class:compact
		inert={busy}
		onpointerdowncapture={() => {
			started = true;
		}}
		onkeydowncapture={() => {
			started = true;
		}}
	>
		<div class="bar">
			{#if order}
				<div class="stage">
					{#each stages as s (s.id)}
						<button type="button" aria-pressed={stage === s.id} onclick={() => switchStage(s.id)}
							>{s.label}</button
						>
					{/each}
				</div>
			{/if}
			<div class="name">
				<strong>{sheet.template.name}</strong>
				{#if explanation}<div class="explanation">{explanation}</div>{/if}
			</div>
			{#if stamp && !restarted && (!display.narrow || older)}<span class="by"
					>{[stamp.by, formatFull(stamp.at)].filter(Boolean).join(' · ')}</span
				>{/if}
			{#if !readonly && compact}
				<IconButton
					icon={SlidersHorizontal}
					label="Шаблоны"
					variant="secondary"
					disabled={loading || !!listError}
					onclick={openLibrary}
				/>
			{:else if !readonly}
				<Button icon={SlidersHorizontal} disabled={loading || !!listError} onclick={openLibrary}
					>Шаблоны</Button
				>
			{/if}
		</div>
		<div class="steps">
			{#each steps as s, i (s.label)}
				{@const Icon = s.icon}
				<button
					type="button"
					aria-label={compact ? s.label : undefined}
					aria-pressed={step === i}
					onclick={() => (step = i)}
				>
					{#if !compact}<Icon size={16} aria-hidden="true" />{/if}
					{compact && i === 1 ? 'Фото' : s.label}
					{#if !display.phone && i === 1}<small>{sheet.photos.length}</small>{/if}
				</button>
			{/each}
		</div>
		{#if undo?.kind === 'restart'}
			<Callout tone="info">
				Проверка начата заново.
				{#snippet actions()}
					<Button size="sm" onclick={undoChange}>Вернуть прошлую проверку</Button>
				{/snippet}
			</Callout>
		{:else if older && !restarted}<Callout tone="warning"
				>Эта проверка относится к прошлому обращению.
				{#snippet actions()}{#if !readonly}<Button
							size="sm"
							onclick={() => {
								const old = sheet;
								update(restartInspection(previous ?? sheet));
								restarted = true;
								undo = { kind: 'restart', previous: old };
								step = 0;
							}}>Начать заново</Button
						>{/if}{/snippet}
			</Callout>{/if}
		{#if !loading && !readonly && !original && !previous && !changes && suggested.ambiguous}
			<Callout tone="info">
				Для этой модели есть несколько шаблонов. Сейчас открыта общая форма.
				{#snippet actions()}<Button size="sm" onclick={openLibrary}>Выбрать</Button>{/snippet}
			</Callout>
		{/if}
		{#if listError}
			<Callout tone="warning"
				>Не удалось загрузить шаблоны мастерской. {listError}
				{#snippet actions()}<Button size="sm" onclick={() => void load()}>{ru.common.retry}</Button
					>{/snippet}
			</Callout>
		{/if}
		{#if waiting}<p class="wait">{ru.common.loading}</p>
		{:else if step === 0}
			<div class="quick" aria-label="Действия с проверками" role="group">
				<div class="progress" role="status" aria-label="Сводка проверок">
					<strong>Проверено {stats.checked} из {sheet.template.items.length}</strong>
					<span>Без отметки {stats.pending}</span>
					<span>Пропущено {stats.skipped}</span>
					{#if stats.absent}<span>Нет в модели {stats.absent}</span>{/if}
				</div>
				{#if display.narrow}
					<DropdownMenu items={sections} label="Разделы проверки">
						{#snippet trigger(props)}<Button {...props} iconEnd={ChevronDown} size="sm"
								>Разделы</Button
							>{/snippet}
					</DropdownMenu>
				{/if}
				{#if undo?.kind === 'skip'}
					<span class="notice" role="status"
						>Только что {plural(undo.count, ['пропущена', 'пропущено', 'пропущено'])}
						{countLabel(undo.count, ['проверка', 'проверки', 'проверок'])}</span
					>
				{/if}
				{#if !readonly && (stats.pending || undo?.kind === 'skip')}
					{@const skipped = undo?.kind === 'skip'}
					<Button
						size="sm"
						class="skip"
						onclick={skipped ? undoChange : () => (choosingReason = true)}
						>{skipped ? 'Отменить пропуск' : skipLabel}</Button
					>
				{/if}
			</div>
			{#key stage + sheet.template.id}
				<CheckRows
					bind:this={checks}
					onposition={(item) => (port = item)}
					{sheet}
					{deviceType}
					{previous}
					{readonly}
					onchange={update}
				/>
			{/key}
		{:else if step === 1}
			<div class="scroll">
				<DefectPhotos
					{media}
					{uploadsBlocked}
					{readonly}
					photos={sheet.photos}
					onchange={(photos) => update({ ...sheet, photos })}
					{onadd}
				/>
			</div>
		{:else}
			<div class="scroll">
				<div class="summary">
					<div class="stats">
						<strong>Проверено · {stats.checked}</strong>
						<strong class="ok">Исправно · {stats.ok}</strong>
						<strong class="defect">Дефекты · {stats.defect}</strong>
						<span>Пропущено · {stats.skipped}</span><span>Нет в модели · {stats.absent}</span><span
							>Без отметки · {stats.pending}</span
						>
					</div>
					<Textarea
						label="Комментарий для клиента"
						hint={readonly ? undefined : noteLength + ' / ' + commentLimit}
						error={noteTooLong
							? 'Сократите комментарий до ' + commentLimit + ' знаков.'
							: undefined}
						disabled={readonly}
						bind:value={() => sheet.note, (value) => update({ ...sheet, note: value })}
						placeholder="Условия проверки, ограничения, замечания"
					/>
					<div class="print-note">
						Сводка на одном листе A4{sheet.photos.length
							? ' · Листов с фото ещё ' + Math.ceil(sheet.photos.length / 2)
							: ''}. Длинные примечания в печатной версии могут сокращаться.
					</div>
					<table>
						<thead
							><tr
								><th>Проверка</th>{#if previous}<th>Приём</th>{/if}<th
									>{previous ? 'Выдача' : 'Результат'}</th
								></tr
							></thead
						>
						<tbody>
							{#each rows as row (row.item.key)}
								<tr
									><td>{row.item.label}</td>
									{#if previous}<td class={row.before?.status}
											>{row.before ? labels[row.before.status] : '—'}{#if row.oldLabel}<small
													>{row.oldLabel}</small
												>{/if}{#if row.before?.note}<small>{row.before.note}</small>{/if}</td
										>{/if}
									<td class={row.answer?.status}
										>{row.answer
											? labels[row.answer.status]
											: row.before?.status === 'defect'
												? 'Не перепроверено'
												: 'Не проверено'}{#if row.answer?.note}<small>{row.answer.note}</small
											>{/if}{#if row.before?.status === 'defect' && (row.answer?.status === 'absent' || row.answer?.status === 'skipped')}<small
												>Не перепроверено</small
											>{/if}</td
									></tr
								>
							{/each}
							{#each missingDefects as { item, defect } (item.key)}
								<tr>
									<td>{item.label}</td>
									<td class="defect"
										>{labels.defect}{#if defect.note}<small>{defect.note}</small>{/if}</td
									>
									<td>Не перепроверено</td>
								</tr>
							{/each}
						</tbody>
					</table>
					{#if original && !readonly}<div>
							<Button variant="ghost" onclick={removeSheet}>Убрать чек-лист</Button>
						</div>{/if}
				</div>
			</div>
		{/if}
	</div>
	{#snippet footer()}
		{#if noteTooLong && step !== 2}
			<div class="failure" role="alert">
				Сократите комментарий в разделе «Итоги» до {commentLimit} знаков.
			</div>
		{/if}
		{#if error}<div class="failure" role="alert">{error}</div>{/if}
		<div class="footer" class:compact>
			{#if display.phone && order && (original || !readonly)}
				{#if original && !dirty}
					<IconButton
						icon={Printer}
						variant="secondary"
						label="Печать и PDF"
						onclick={() => {
							onclose();
							openPreview('intake_act', { orderId: order.id, checklist: stage }, undefined, 1);
						}}
					/>
				{:else}<IconButton
						icon={Printer}
						variant="secondary"
						label="Сохранить и печатать"
						disabled={!canSave}
						onclick={() => void save(true)}
					/>{/if}
			{:else if order && original && !dirty}
				<Button
					icon={Printer}
					onclick={() => {
						onclose();
						openPreview('intake_act', { orderId: order.id, checklist: stage }, undefined, 1);
					}}>Печать и PDF</Button
				>
			{:else if order && !readonly}
				<Button icon={Printer} disabled={!canSave} onclick={() => void save(true)}
					>Сохранить и печатать</Button
				>
			{:else if !order && pendingTemplate && hasTemplateChanges(pendingTemplate, sheet.template) && app.can('settings_manage')}
				<div class="template-option">
					<Checkbox
						label={templateChangeLabel(pendingTemplate.source, device)}
						hint={pendingTemplate.deviceChanged && !pendingTemplate.enabled
							? 'Устройство изменилось. Включите сохранение для новой модели, если нужно.'
							: undefined}
						bind:checked={
							() => !!pendingTemplate?.enabled,
							(enabled) => {
								if (pendingTemplate) pendingTemplate = publication(pendingTemplate.source, enabled);
							}
						}
					/>
				</div>
			{:else if !order && !display.narrow}<span>Печать будет доступна после приёма</span>
			{/if}
			<div class="buttons">
				{#if step > 0}
					{#if display.phone}<IconButton
							icon={ArrowLeft}
							label="К предыдущему шагу"
							onclick={() => step--}
						/>
					{:else}<Button variant="ghost" onclick={() => step--}>Назад</Button>{/if}
				{/if}
				{#if !readonly}
					<Button
						variant={step === 2 ? 'primary' : 'secondary'}
						disabled={!canSave}
						{busy}
						onclick={() => void save()}>Сохранить</Button
					>
				{:else}<Button onclick={onclose}>Закрыть</Button>{/if}
				{#if compact && step < 2}<Button
						aria-label="Далее"
						iconEnd={ArrowRight}
						size="sm"
						variant="primary"
						onclick={() => step++}
					/>
				{:else if step < 2}<Button iconEnd={ArrowRight} variant="primary" onclick={() => step++}
						>Далее</Button
					>{/if}
			</div>
		</div>
	{/snippet}
</Dialog>
{#if choosingReason}
	<SkipChecksDialog
		{sheet}
		stage={stage === 'intake' ? 'Приём' : 'Выдача'}
		onclose={() => (choosingReason = false)}
		onconfirm={skip}
	/>
{/if}
{#if port}
	<PortPositions
		item={port}
		items={sheet.template.items}
		outline={outlineFor(sheet.template, deviceType)}
		onapply={(items, outline) => select({ ...sheet.template, items, outline }, 'position')}
		onclose={() => (port = null)}
	/>
{/if}
{#if showTemplates}
	<TemplateLibrary
		current={libraryTemplate}
		{device}
		{deviceType}
		{usage}
		{templates}
		{library}
		onchange={(next) => {
			if (!changes) changes = sheet;
			library = next;
		}}
		onselect={select}
		onclose={() => (showTemplates = false)}
	/>
{/if}
{#if confirm}
	{@const question = confirm}
	<ConfirmDialog
		bind:open={
			() => true,
			(v) => {
				if (!v) confirm = null;
			}
		}
		title={question.title}
		description={question.description}
		confirmLabel={question.label}
		onconfirm={() => {
			const run = question.run;
			confirm = null;
			run();
			// Закрыли сами. Отложенное закрытие диалога может скрыть следующий вопрос о конфликте.
			return false;
		}}
	>
		{#snippet details()}
			{#if question.lost?.length}
				<ul class="lost">
					{#each question.lost as text, index (index)}<li>{text}</li>{/each}
				</ul>
			{/if}
		{/snippet}
	</ConfirmDialog>
{/if}

<style>
	/* В коротком окне мастер сжимается до места между заголовком и кнопками диалога. */
	:global(.mw-dialog:not(.phone) .mw-dialog-body):has(> .wizard) {
		display: flex;
		flex-direction: column;
	}
	.wizard {
		height: min(74dvh, calc(var(--panel-width) + var(--sidebar-width)));
		display: flex;
		flex-direction: column;
		min-height: 0;
	}
	.bar,
	.steps,
	.stage,
	.footer,
	.buttons,
	.quick,
	.stats {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.bar,
	.quick {
		padding: var(--space-3) var(--space-4);
		flex-wrap: wrap;
	}
	.bar {
		background: var(--surface-2);
		gap: var(--space-3);
	}
	.name {
		flex: 1;
		overflow-wrap: anywhere;
		font-size: var(--text-lg);
	}
	.explanation {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.lost {
		padding-left: var(--space-4);
		overflow-wrap: anywhere;
	}
	.stage {
		gap: var(--space-0-5);
		padding: var(--space-0-5);
		border: 1px solid var(--border);
		border-radius: var(--radius-md);
		background: var(--surface-3);
	}
	.stage button,
	.steps button {
		font: inherit;
		font-weight: 500;
		cursor: pointer;
		border: 0;
		background: transparent;
		color: var(--text-2);
		min-height: var(--control-md);
		padding: 0 var(--space-3);
	}
	.stage button {
		border-radius: var(--radius-sm);
	}
	.stage button[aria-pressed='true'] {
		background: var(--surface);
		color: var(--text);
		box-shadow: var(--shadow-xs);
	}
	.steps {
		border-bottom: 1px solid var(--border);
		gap: 0;
	}
	.steps button {
		display: flex;
		align-items: center;
		justify-content: center;
		flex: 1;
		gap: var(--space-2);
		border-bottom: 2px solid transparent;
		min-height: var(--topbar-height);
	}
	.steps button:hover,
	.stage button:hover {
		color: var(--accent-text);
	}
	.steps button[aria-pressed='true'] {
		border-color: var(--accent);
		color: var(--accent-text);
		font-weight: 600;
	}
	.steps small {
		font-size: var(--text-sm);
		font-variant-numeric: tabular-nums;
		background: var(--surface-3);
		padding: var(--space-0-5) var(--space-2);
		border-radius: var(--radius-full);
	}
	.steps button[aria-pressed='true'] small {
		background: var(--accent-soft);
	}
	.quick,
	.by,
	.footer span,
	.print-note {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.quick {
		border-bottom: 1px solid var(--border);
		padding-block: var(--space-2);
		font-variant-numeric: tabular-nums;
		color: var(--text-2);
	}
	.progress {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-1) var(--space-3);
		margin-right: auto;
	}
	.progress > * {
		white-space: nowrap;
	}
	.progress strong {
		font-size: var(--text-md);
		color: var(--text);
	}
	.progress span::before {
		content: '·';
		margin-right: var(--space-3);
		color: var(--text-3);
	}
	.notice {
		color: var(--accent-text);
		font-weight: 500;
	}
	.by {
		max-width: 40%;
		overflow-wrap: anywhere;
	}
	.footer {
		width: 100%;
		justify-content: space-between;
		flex-wrap: wrap;
	}
	.buttons {
		margin-left: auto;
	}
	.template-option {
		flex: 1 1 16rem;
		min-width: 0;
		overflow-wrap: anywhere;
		font-size: var(--text-sm);
	}
	.failure {
		width: 100%;
		color: var(--danger-text);
	}
	.scroll {
		min-height: calc(var(--space-12) * 3);
		overflow: auto;
		flex: 1;
		padding: var(--space-4);
	}
	.summary {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: minmax(0, 1fr);
	}
	.stats {
		gap: var(--space-4);
		flex-wrap: wrap;
		justify-content: space-between;
		padding: var(--space-3);
		border-radius: var(--radius-sm);
		background: var(--surface-2);
	}
	table {
		width: 100%;
		border-collapse: collapse;
		table-layout: fixed;
		overflow-wrap: anywhere;
	}
	td,
	th {
		text-align: left;
		padding: var(--space-2);
		vertical-align: top;
		border-bottom: 1px solid var(--border);
	}
	td small {
		display: block;
		color: var(--text-2);
		font-size: var(--text-sm);
		font-weight: 400;
	}
	.ok {
		color: var(--success-text);
	}
	.defect {
		color: var(--danger-text);
		font-weight: 600;
	}
	.wait {
		padding: var(--space-4);
	}
	:global([data-width='sm']) .progress {
		flex: 1 1 min-content;
		gap: var(--space-1) var(--space-3);
	}
	:global([data-width='sm']) .quick:has(.notice) .progress {
		flex-basis: 100%;
	}
	:global([data-width='sm']) .notice {
		margin-left: auto;
	}
	:global([data-width='xs']) .wizard {
		height: 100%;
	}
	:global([data-width='xs']) .bar {
		padding: var(--space-2);
		gap: var(--space-1);
	}
	:global([data-width='xs']) .bar .name {
		order: -1;
		min-width: 0;
		font-size: var(--text-md);
	}
	:global([data-width='xs']) .bar .stage + .name {
		flex-basis: 100%;
	}
	:global([data-width='xs']) .bar {
		justify-content: space-between;
	}
	:global([data-width='xs']) .steps button {
		padding: 0 var(--space-1);
		gap: var(--space-1);
		font-size: var(--text-sm);
	}
	:global([data-width='xs']) .quick {
		justify-content: space-between;
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) .quick :global(button) {
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) .progress {
		flex-basis: 100%;
		gap: var(--space-0-5) var(--space-3);
		order: -2;
	}
	:global([data-width='sm']) .progress span::before,
	:global([data-width='xs']) .progress span::before {
		content: none;
	}
	:global([data-width='xs']) .progress strong {
		font-size: inherit;
	}
	:global([data-width='xs']) .notice {
		order: -1;
		flex-basis: 100%;
	}
	:global([data-width='xs']) .compact .quick {
		gap: var(--space-1);
	}
	:global([data-width='xs']) .compact .quick :global(.skip) {
		flex: 1;
		min-width: 0;
		min-height: var(--control-lg);
		height: auto;
		white-space: normal;
		line-height: var(--leading-tight);
		text-wrap: balance;
	}
	:global([data-width='xs']) .wizard :global(.callout) {
		flex-wrap: wrap;
	}
	:global([data-width='xs']) .wizard :global(.callout .btn) {
		white-space: normal;
		height: auto;
		min-height: var(--control-md);
	}
	:global([data-width='xs']) .bar .by {
		order: -1;
	}
	:global([data-width='xs']) .bar .stage {
		order: 0;
	}
	:global([data-width='xs']) .buttons :global(.btn) {
		padding-inline: var(--space-2);
	}
	:global([data-width='xs']) .buttons {
		gap: var(--space-1);
	}
	:global([data-width='xs']) .scroll {
		padding: var(--space-3);
	}
	:global([data-width='xs']) .compact .quick :global(button),
	:global([data-width='xs']) .compact .buttons :global(.btn) {
		padding-inline: var(--space-1);
		font-size: var(--text-sm);
	}
	.compact.footer {
		gap: var(--space-1);
	}
</style>
