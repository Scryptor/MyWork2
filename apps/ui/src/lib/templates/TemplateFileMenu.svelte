<script lang="ts">
	import { onDestroy } from 'svelte';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Download from '@lucide/svelte/icons/download';
	import FileIcon from '@lucide/svelte/icons/file';
	import History from '@lucide/svelte/icons/history';
	import Upload from '@lucide/svelte/icons/upload';
	import { errorMessage } from '#lib/api/client.js';
	import {
		exportTemplateFile,
		importTemplateFile,
		legacyTemplate
	} from '#lib/api/document-templates.js';
	import { ru } from '#lib/i18n/ru.js';
	import { downloadBlob } from '#lib/platform/download.js';
	import Button from '#lib/ui/Button.svelte';
	import Dialog from '#lib/ui/Dialog.svelte';
	import DropdownMenu, { type MenuItem } from '#lib/ui/DropdownMenu.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import { toast } from '#lib/ui/toast/toast.svelte.js';
	import type { TemplateEditor } from './editor.svelte.js';
	import LegacyTemplateDialog from './LegacyTemplateDialog.svelte';
	import { readTemplateFile, TEMPLATE_FILE_MAX_BYTES } from './file.js';
	import { insertTextBlock } from './ops.js';

	let {
		editor,
		compact = false,
		orderId = null,
		onmisfit
	}: {
		editor: TemplateEditor;
		compact?: boolean;
		orderId?: number | null;
		/** The texts of what the file lacks for this document; null when the file was taken. */
		onmisfit: (messages: string[] | null) => void;
	} = $props();

	const t = ru.templates;
	let input = $state<HTMLInputElement | null>(null);
	let closed = false;

	// Номер черновика меняется и после отмены. Пока читается файл, можно
	// выбрать другой заказ, начать правку на листе или в обычных свойствах.
	const readingIcon = $derived(editor.pendingIcons.size > 0);
	const owner = $derived({ editor, orderId, allowed: editor.canEdit, readingIcon });
	// Экспорт относится ко всему бланку. Только при открытии чужого файла
	// выбор другой строки или блока прерывает замену текущего листа.
	const model = $derived({ owner, template: editor.template, revision: editor.sheet?.revision });
	const scope = $derived({ editor, model, selected: editor.selected, part: editor.selectedPart });
	type Scope = typeof scope;
	let picked: Scope | null = null;
	let resume = $state.raw<Scope | null>(null);
	let reading = $state.raw<{ source: Scope; controller: AbortController } | null>(null);
	function current(ed: TemplateEditor) {
		return !closed && editor === ed && ed.current && ed.canEdit;
	}
	export function cancelRead() {
		if (!reading) return false;
		reading.controller.abort();
		reading = null;
		return true;
	}
	$effect(() => {
		const source = scope;
		return () => {
			if (reading?.source === source) cancelRead();
		};
	});
	onDestroy(() => {
		closed = true;
		cancelRead();
	});

	// Повтор из уведомления проходит тот же вопрос о незаконченной правке.
	function exchange(action: (source: Scope) => void, target = owner) {
		if (readingIcon || target !== owner || !current(target.editor)) return;
		target.editor.transition(() => {
			if (target !== owner || !current(target.editor)) return;
			cancelRead();
			action(scope);
		});
	}

	async function download(source: Scope) {
		const ed = source.editor;
		const active = () => current(ed) && source.model === model;
		try {
			const saved = await ed.flush();
			if (!active()) return;
			if (!saved) {
				toast.show({
					message: ru.save.failed,
					tone: 'danger',
					action: {
						label: ru.common.retry,
						// Явный повтор берёт актуальный бланк того же заказа.
						run: () => exchange(download, source.model.owner)
					}
				});
				return;
			}
			const { blob, filename } = await exportTemplateFile(ed.kind);
			if (!active()) return;
			downloadBlob(filename, blob);
			toast.show({ message: t.fileSaved(filename), tone: 'success' });
		} catch (e) {
			if (!active()) return;
			ed.refuse(e);
			toast.show({ message: errorMessage(e), tone: 'danger' });
		}
	}

	// После долгой записи браузер может потребовать новое нажатие.
	function chooseFile(source: Scope) {
		if (navigator.userActivation?.isActive === false) resume = source;
		else openPicker(source);
	}

	function openPicker(source: Scope) {
		if (!input || source !== scope || !current(source.editor)) return;
		picked = source;
		resume = null;
		input.click();
	}

	async function load(e: Event & { currentTarget: HTMLInputElement }) {
		const file = e.currentTarget.files?.[0];
		e.currentTarget.value = '';
		const source = picked ?? scope;
		picked = null;
		cancelRead();
		const ed = source.editor;
		if (!file || !current(ed) || source !== scope || ed.sheet?.active || ed.sheet?.starting) return;
		if (file.size > TEMPLATE_FILE_MAX_BYTES) {
			onmisfit(null);
			toast.show({ message: t.fileTooLarge, tone: 'danger' });
			return;
		}
		const controller = new AbortController();
		reading = { source, controller };
		const active = () => current(ed) && source === scope && !controller.signal.aborted;
		try {
			const text = await file.text();
			if (!active()) return;
			const read = await readTemplateFile(ed.kind, text, (kind, body) =>
				importTemplateFile(kind, body, controller.signal)
			);
			if (!active()) return;
			if (read.ok) {
				onmisfit(null);
				if (ed.sheet) {
					// Обычные свойства могут ещё ждать автосохранения. Начинаем
					// черновик только поверх успешно записанной версии.
					const saved = await ed.flush();
					if (!active()) return;
					if (!saved) toast.show({ message: ru.save.failed, tone: 'danger' });
					else ed.sheet.previewFile(read.template);
				} else {
					// Наклейки и старый сервер используют прежний редактор блоков.
					ed.edit(read.template, undefined, null);
					toast.show({ message: t.fileLoaded, tone: 'success' });
				}
			} else if (read.problem === 'misfit') {
				onmisfit(read.messages);
			} else {
				onmisfit(null);
				const messages = {
					newer: t.newerFile,
					too_large: t.fileTooLarge,
					not_template: t.notTemplateFile
				};
				toast.show({ message: messages[read.problem], tone: 'danger' });
			}
		} catch (err) {
			if (!active()) return;
			ed.refuse(err);
			toast.show({ message: errorMessage(err), tone: 'danger' });
		} finally {
			if (reading?.controller === controller) reading = null;
		}
	}

	// The text of the old act of this kind, asked once when the editor opens for it; the item is there
	// only when the import left a text.
	let legacy = $state.raw<string | null>(null);
	let legacyOpen = $state(false);
	$effect(() => {
		const kind = editor.kind;
		let current = true;
		legacy = null;
		legacyTemplate(kind).then(
			(found) => {
				if (current) legacy = found?.text ?? null;
			},
			() => {
				// Without the answer there is no item: the rest of the menu works as it is.
			}
		);
		return () => {
			current = false;
		};
	});

	/** One step of the history: after the chosen block, or at the end. */
	function insertLegacy(text: string) {
		const { template, at } = insertTextBlock(editor.template, editor.selected, text);
		editor.edit(template);
		editor.select(at);
		toast.show({ message: t.legacyInserted, tone: 'success' });
	}

	const items = $derived<MenuItem[]>([
		{ label: t.saveFile, icon: Download, onselect: () => exchange(download) },
		{ label: t.loadFile, icon: Upload, onselect: () => exchange(chooseFile) },
		...(legacy === null
			? []
			: [
					{
						label: t.legacyMenu,
						icon: History,
						onselect: () =>
							editor.transition(() => (legacyOpen = true), {
								template: editor.sheet?.template ?? editor.template
							})
					}
				])
	]);
</script>

<DropdownMenu {items} label={t.file}>
	{#snippet trigger(props)}
		{#if compact}
			<IconButton
				{...props}
				disabled={readingIcon}
				label={t.file}
				icon={FileIcon}
				variant="secondary"
			/>
		{:else}
			<Button {...props} disabled={readingIcon} icon={FileIcon} iconEnd={ChevronDown}
				>{t.file}</Button
			>
		{/if}
	{/snippet}
</DropdownMenu>
{#if reading}
	<span role="status">{t.fileReading}</span>
	<Button size="sm" shortcut="Escape" onclick={cancelRead}>{t.cancelFileRead}</Button>
{/if}
<input
	bind:this={input}
	type="file"
	accept=".mwtemplate,application/json"
	hidden
	tabindex="-1"
	aria-hidden="true"
	onchange={load}
	oncancel={() => (picked = null)}
/>
<Dialog
	size="sm"
	bind:open={() => resume === scope, (open) => !open && (resume = null)}
	title={t.loadFile}
>
	{t.chooseFileHint}
	{#snippet footer()}
		<Button onclick={() => (resume = null)}>{ru.common.cancel}</Button>
		<Button variant="primary" onclick={() => resume && openPicker(resume)}>{t.chooseFile}</Button>
	{/snippet}
</Dialog>
{#if legacy !== null}
	<LegacyTemplateDialog bind:open={legacyOpen} text={legacy} oninsert={insertLegacy} />
{/if}
