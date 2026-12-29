<script lang="ts">
	import { onDestroy, type Snippet } from 'svelte';
	import Undo from '@lucide/svelte/icons/undo-2';
	import Redo from '@lucide/svelte/icons/redo-2';
	import Plus from '@lucide/svelte/icons/plus';
	import Copy from '@lucide/svelte/icons/copy';
	import Trash from '@lucide/svelte/icons/trash-2';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import Rotate from '@lucide/svelte/icons/rotate-cw';
	import Eye from '@lucide/svelte/icons/eye';
	import EyeOff from '@lucide/svelte/icons/eye-off';
	import Cpu from '@lucide/svelte/icons/cpu';
	import ZoomIn from '@lucide/svelte/icons/zoom-in';
	import ZoomOut from '@lucide/svelte/icons/zoom-out';
	import type { LabelCatalog } from '$api/LabelCatalog';
	import { display } from '#lib/design/prefs.svelte.js';
	import {
		isEditableTarget,
		matchShortcut,
		isTextComposition
	} from '#lib/design/hotkeys.svelte.js';
	import { layers } from '#lib/design/layers.svelte.js';
	import Button from '#lib/ui/Button.svelte';
	import Callout from '#lib/ui/Callout.svelte';
	import SegmentedControl from '#lib/ui/SegmentedControl.svelte';
	import IconButton from '#lib/ui/IconButton.svelte';
	import DropdownMenu from '#lib/ui/DropdownMenu.svelte';
	import FileDrop from '#lib/ui/FileDrop.svelte';
	import { type Station, failure } from './printers.svelte.js';
	import { photoAccept, type Images } from './images.js';
	import { issueFor } from './forms.js';
	import { kindNames, layerTitle, type Kind } from './editor.js';
	import type { LabelDocument } from './document.svelte.js';
	import Properties from './Properties.svelte';
	import LayerCanvas from './LayerCanvas.svelte';
	import Stage from './Stage.svelte';

	let {
		station,
		doc,
		catalog,
		images,
		onexample,
		onblank,
		allowPrint,
		actions,
		onprinted
	}: {
		station: Station;
		doc: LabelDocument;
		catalog: LabelCatalog;
		images: Images;
		onexample: () => void;
		onblank: () => void;
		allowPrint: boolean;
		actions: Snippet;
		onprinted: () => void;
	} = $props();
	let panel = $state('properties'),
		zoom = $state(1),
		error = $state(''),
		busy = $state(false);
	let issues = $state.raw<number[]>([]);
	let drop = $state<FileDrop>();
	let live = true;
	onDestroy(() => (live = false));
	const full = $derived(display.cardColumns);
	const max = $derived(doc.value.layers.length >= 100);
	const addOptions = $derived(
		(Object.keys(kindNames) as Kind[]).map((kind) => ({
			label: kindNames[kind],
			onselect() {
				if (kind === 'image') {
					drop?.open();
					return;
				}
				doc.add(kind);
				panel = 'properties';
			}
		}))
	);
	const shift: Record<string, [number, number]> = {
		ArrowLeft: [-1, 0],
		ArrowUp: [0, -1],
		ArrowRight: [1, 0],
		ArrowDown: [0, 1]
	};
	function keys(e: KeyboardEvent) {
		if (e.defaultPrevented || layers.topKind || isEditableTarget(e.target) || isTextComposition(e))
			return;
		const delta = shift[e.key];
		if (delta && !e.metaKey && !e.ctrlKey && !e.altKey && doc.current) {
			const step = e.shiftKey ? 1 : 0.1;
			doc.moveBy(delta[0] * step, delta[1] * step);
		} else if (matchShortcut(e, 'Mod+Z')) doc.undo();
		else if (matchShortcut(e, 'Mod+Shift+Z') || matchShortcut(e, 'Mod+Y')) doc.redo();
		else if (matchShortcut(e, 'Mod+D') && !e.repeat && doc.current) doc.duplicate();
		else if ((e.key === 'Delete' || e.key === 'Backspace') && !e.repeat && doc.current)
			doc.remove();
		else return;
		e.preventDefault();
	}
	async function upload(files: File[]) {
		if (!files[0] || busy || max) return;
		error = '';
		busy = true;
		try {
			const image = await images.upload(files[0]);
			if (live) {
				doc.image(image);
				panel = 'properties';
			}
		} catch (e) {
			error = failure(e);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:window onkeydown={keys} />
<div class="lbl-flow">
	<div class="lbl-row lbl-between">
		<div class="lbl-row">
			<DropdownMenu items={addOptions}>
				{#snippet trigger(props)}<Button {...props} icon={Plus} disabled={max || busy}
						>Добавить слой</Button
					>{/snippet}
			</DropdownMenu>
			<IconButton
				icon={Undo}
				label="Отменить"
				shortcut="Mod+Z"
				disabled={!doc.undoable}
				onclick={() => doc.undo()}
			/>
			<IconButton
				icon={Redo}
				label="Вернуть"
				shortcut="Mod+Shift+Z"
				disabled={!doc.redoable}
				onclick={() => doc.redo()}
			/>
			<IconButton icon={Rotate} label="Повернуть макет" onclick={() => doc.turn()} />
			<div class="tools">
				<IconButton
					icon={ZoomOut}
					label="Уменьшить"
					disabled={zoom <= 0.5}
					onclick={() => (zoom -= 0.25)}
				/>
				<Button variant="ghost" size="sm" onclick={() => (zoom = 1)} title="По ширине"
					>{zoom * 100}%</Button
				>
				<IconButton
					icon={ZoomIn}
					label="Увеличить"
					disabled={zoom >= 4}
					onclick={() => (zoom += 0.25)}
				/>
			</div>
		</div>
		<div class="lbl-row">
			<Button size="sm" variant="ghost" onclick={onblank}>Пустая этикетка</Button>
			<Button size="sm" icon={Cpu} onclick={onexample}>Пример с микросхемой</Button>
		</div>
	</div>
	{#if error}<Callout tone="danger">{error}</Callout>{/if}
	{#if max}<Callout tone="warning">Добавлено 100 слоёв. Для нового удалите лишний слой.</Callout
		>{/if}
	<div class="workspace" class:full>
		<div class="preview">
			<FileDrop
				bind:this={drop}
				label="Изображение на этикетке"
				accept={photoAccept}
				frameless
				multiple={false}
				showChoose={false}
				disabled={max || busy}
				onfiles={(files) => void upload(files)}
			>
				<Stage
					{station}
					{zoom}
					{actions}
					{allowPrint}
					issue={doc.invalidFields.size
						? 'Исправьте значения в свойствах слоя'
						: issueFor(doc.spec)}
					disabled={busy}
					source={{ kind: 'form', spec: doc.spec }}
					onsent={onprinted}
					onissues={(errors) => {
						issues = errors
							.map((s) => Number(s.match(/Слой (\d+)/)?.[1]) - 1)
							.filter((n) => n >= 0);
					}}
				>
					{#snippet overlay(page)}<LayerCanvas {doc} {page} problems={issues} />{/snippet}
				</Stage>
			</FileDrop>
			<div class="lbl-muted info">
				Вставьте PNG или JPEG из буфера или перетащите на этикетку. Alt отключает привязку к центру.
			</div>
		</div>
		{#if !full}
			<div class="switcher">
				<SegmentedControl
					label="Панель редактора"
					options={[
						{ value: 'layers', label: 'Слои (' + doc.value.layers.length + ')' },
						{ value: 'properties', label: 'Свойства' }
					]}
					bind:value={() => panel, (v) => (panel = v ?? 'layers')}
				/>
			</div>
		{/if}
		{#if full || panel === 'layers'}
			<aside aria-label="Список слоёв" class="layers lbl-flow">
				<div class="lbl-row lbl-between">
					<h3>Слои</h3>
					<span class="lbl-muted">{doc.value.layers.length} / 100</span>
				</div>
				<div class="tools">
					<IconButton
						icon={ArrowUp}
						label="На слой выше"
						disabled={doc.selected < 1}
						onclick={() => doc.move(-1)}
					/>
					<IconButton
						icon={ArrowDown}
						label="На слой ниже"
						disabled={!doc.current || doc.selected === doc.value.layers.length - 1}
						onclick={() => doc.move(1)}
					/>
					<IconButton
						icon={Copy}
						label="Дублировать"
						shortcut="Mod+D"
						disabled={max || !doc.current}
						onclick={() => doc.duplicate()}
					/>
					<IconButton
						icon={Trash}
						label="Удалить слой"
						disabled={!doc.current}
						onclick={() => doc.remove()}
					/>
				</div>
				<div class="stack">
					{#each doc.value.layers as layer, i (i)}
						<div class="item" class:current={doc.selected === i} class:problem={issues.includes(i)}>
							<button
								type="button"
								class="pick"
								aria-pressed={doc.selected === i}
								onclick={() => doc.select(i)}
								title={layerTitle(layer)}
							>
								<span class="num">{i + 1}</span><span class:muted={layer.hidden}
									>{layerTitle(layer)}</span
								>
							</button>
							<IconButton
								icon={layer.hidden ? EyeOff : Eye}
								label={(layer.hidden ? 'Показать' : 'Скрыть') + ' слой ' + (i + 1)}
								size="sm"
								onclick={() => {
									doc.select(i);
									doc.update({ hidden: !layer.hidden });
								}}
							/>
						</div>
					{:else}<div class="lbl-muted">Добавьте текст, значок, код или изображение.</div>{/each}
				</div>
			</aside>
		{/if}
		{#if full || panel === 'properties'}
			<aside class="props" aria-label="Свойства слоя">
				{#if doc.current}
					{#key doc.selected + ':' + doc.current.kind}
						<Properties {doc} layer={doc.current} fonts={catalog.fonts} />
					{/key}
				{:else}
					<h3>Свойства слоя</h3>
					<p class="lbl-muted">Выберите слой на этикетке или в списке.</p>
				{/if}
			</aside>
		{/if}
	</div>
</div>

<style>
	.workspace {
		display: grid;
		gap: var(--space-4);
		grid-template-columns: minmax(0, 1fr) minmax(16rem, 31%);
		grid-template-areas: 'preview switcher' 'preview side';
		grid-template-rows: auto 1fr;
		align-items: start;
	}
	.workspace.full {
		grid-template-columns: minmax(11rem, 19%) minmax(0, 1fr) minmax(16rem, 24%);
		grid-template-areas: 'layers preview side';
	}
	.preview {
		grid-area: preview;
		min-width: 0;
	}
	aside {
		grid-area: side;
		min-width: 0;
	}
	.full .layers {
		grid-area: layers;
	}
	.switcher {
		grid-area: switcher;
	}
	.tools,
	.item,
	.pick {
		display: flex;
		align-items: center;
		gap: var(--space-1);
	}
	.stack {
		max-height: 56dvh;
		overflow: auto;
		padding: var(--space-1);
	}
	.item {
		border-radius: var(--radius-sm);
		padding-right: var(--space-1);
	}
	.item.current {
		background: var(--accent-soft);
		color: var(--accent-text);
	}
	.item.problem {
		box-shadow: inset 2px 0 var(--danger);
		color: var(--danger-text);
	}
	.pick {
		background: transparent;
		cursor: pointer;
		flex: 1;
		min-width: 0;
		color: inherit;
		border: none;
		text-align: left;
		gap: var(--space-2);
		min-height: var(--control-md);
		padding-inline: var(--space-2);
	}
	.pick:hover {
		background: var(--surface-3);
	}
	.pick span:last-child {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.pick .num,
	.muted {
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.info {
		margin-block-start: var(--space-2);
	}
	:global([data-width='xs']) .workspace,
	:global([data-width='sm']) .workspace {
		grid-template-columns: minmax(0, 1fr);
		grid-template-areas: 'preview' 'switcher' 'side';
		grid-template-rows: auto;
	}
</style>
