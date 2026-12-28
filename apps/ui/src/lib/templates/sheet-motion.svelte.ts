import type { EditorPage } from '$api/EditorPage';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import { ru } from '#lib/i18n/ru.js';
import { sameValue } from '#lib/orders/merge.js';
import { moveMessage } from './sheet-bounds.js';
import { blockAt, type BlockPath } from './ops.js';
import type { SheetDraft } from './sheet-draft.svelte.js';
import { sameTarget, sheetRegions, type SheetTarget } from './sheet-geometry.js';
import { arrowStep, moveOnSheet, type Delta, type MoveResult } from './sheet-move.js';
import {
	destinationFor,
	selectedRegions,
	tableRegion,
	type SheetGuide
} from './sheet-placement.js';

type Context = {
	draft?: SheetDraft | null;
	pages?: EditorPage[];
	template: Template;
	selected?: SheetTarget | null;
	enabled: boolean;
	fresh: boolean;
	failed: boolean;
};
type Focus = { page: EditorPage; target: EditorRegion };
type Proposal = Focus & {
	model: Template;
	guide: SheetGuide;
	result: MoveResult;
	steps: readonly number[];
	keyboard: boolean;
	temporaryBand: number | null;
};
export type OnSheetMove = (
	before: Template,
	after: Template,
	from: BlockPath,
	to: BlockPath,
	removedBand?: boolean
) => void;

function warning(p: Proposal, pages?: EditorPage[]) {
	return p.result.ok
		? null
		: moveMessage(
				p.model,
				p.page,
				p.target,
				p.guide.delta,
				p.result.reason,
				pages,
				p.guide.destination
			);
}

/** Пока Typst проверяет новую позицию, допускаем только продолжение того же
 * движения стрелками. Любая другая правка или выход меняет ревизию черновика. */
export function createSheetMotion(
	read: () => Context,
	selectPart: (target: EditorRegion) => void,
	focusViewport: () => void,
	moved: OnSheetMove
) {
	let held = false;
	let last = $state.raw<Focus | null>(null);
	let drag = $state.raw<Proposal | null>(null);
	let pending = $state.raw<{ draft: SheetDraft; revision: number; proposal: Proposal } | null>(
		null
	);

	// Снимок перед последним движением. Серия быстрых стрелок имеет
	// один исходный снимок до получения новой карты.
	let checkpoint: {
		opened: boolean;
		draft: SheetDraft;
		revision: number;
		model: Template;
		target: EditorRegion;
		temporaryBand: number | null;
	} | null = null;

	const chosen = $derived.by((): Focus | null => {
		const { pages, template, selected, enabled, fresh } = read();
		if (!pages || !selected || !enabled || !fresh) return null;
		let first: Focus | null = null;
		for (const page of pages) {
			const targets = selectedRegions(page, sheetRegions(page, template), selected);
			for (const target of targets) {
				if (
					last &&
					target.role === last.target.role &&
					(page === last.page || !pages.includes(last.page))
				)
					return { page, target };
				first ??= { page, target };
			}
		}
		return first;
	});
	const current = $derived.by(() => {
		const { draft, failed } = read();
		if (
			!draft ||
			failed ||
			draft.saving ||
			draft.asking ||
			draft.conflict ||
			pending?.draft !== draft ||
			pending.revision !== draft.revision
		)
			return null;
		return pending.proposal;
	});
	const guide = $derived.by(() => {
		const { fresh, enabled, pages, template } = read();
		if (drag && fresh && enabled && pages?.includes(drag.page) && drag.model === template)
			return drag.guide;
		if (current && !fresh) return current.guide;
		return null;
	});
	function select(page: EditorPage, target: EditorRegion) {
		read().draft?.dismissPosition();
		last = { target, page };
		selectPart(target);
	}
	function selectTable() {
		if (!chosen) return;
		const table = tableRegion(chosen.page, chosen.target);
		if (table) {
			select(chosen.page, table);
			focusViewport();
		}
	}
	function proposal(
		model: Template,
		{ page, target }: Focus,
		delta: Delta,
		keyboard: boolean,
		steps: readonly number[],
		temporaryBand = read().draft?.temporaryBand ?? null
	): Proposal {
		const { pages, draft } = read();
		const destination = destinationFor(model, page, target, delta, keyboard, steps, pages);
		if (destination.type === 'picture') {
			destination.temporaryBand = temporaryBand;
			destination.origin = draft?.originPath;
		} else if (destination.type === 'flow' && draft?.shiftOrigin) {
			destination.shiftOrigin = draft.shiftOrigin;
		}
		const result = moveOnSheet(model, target, destination, draft?.originBlock, pages);
		return {
			model,
			page,
			target,
			guide: { target, delta, destination, invalid: !result.ok },
			steps,
			temporaryBand,
			result,
			keyboard
		};
	}
	function apply(draft: SheetDraft, p: Proposal, opened = false) {
		if (draft.mode !== 'template' || draft.saving || draft.asking || draft.conflict) return;
		const {
			result,
			target,
			model,
			guide: { destination }
		} = p;
		if (!result.ok) return;
		const first =
			opened ||
			!!(
				checkpoint?.opened &&
				checkpoint.draft === draft &&
				checkpoint.revision === draft.revision &&
				checkpoint.model === model
			);
		const row = destination.type === 'row' ? destination.index : null;
		const creates = destination.type === 'picture' && !!destination.create;
		const removes =
			destination.type === 'picture' &&
			p.temporaryBand === target.path[0] &&
			model.blocks.length + Number(creates) > result.model.blocks.length;
		const temporary = creates ? result.path[0]! : removes ? null : p.temporaryBand;
		draft.stage(result.model, result.path, { part: target.part, row }, temporary);
		checkpoint = {
			opened: first,
			draft,
			revision: draft.revision,
			model,
			target,
			temporaryBand: p.temporaryBand
		};
		if (creates || removes || !sameTarget(target, { ...target, path: result.path }))
			moved(model, draft.template, target.path, result.path, removes);
		pending = { draft, revision: draft.revision, proposal: p };
	}
	function commit(p: Proposal, continuing = false) {
		const { draft, enabled, fresh, selected } = read();
		if (!draft || draft.saving || draft.asking || draft.conflict || draft.mode === 'terms') return;
		if (!p.result.ok) {
			if (!enabled && !draft.starting) return;
			if (!draft.active && !draft.starting && fresh) select(p.page, p.target);
			focusViewport();
			// Не создаём пустую операцию. Для повторных стрелок сохраняем
			// ожидающий проверки удачный шаг, включая его исходную позицию.
			draft.rejectPosition(ru.templates.sheetRestored(warning(p, read().pages)!));
			return;
		}
		if (draft.starting) {
			if (current) pending = { draft, revision: draft.revision, proposal: p };
			return;
		}
		if (!enabled) return;
		if (draft.active) {
			// Внутри серии выбранный путь меняется вместе с блоком. Право
			// продолжить даёт совпавшая ревизия, а не уже занятый соседями путь.
			if (!continuing && (!selected || !sameTarget(selected, p.target))) {
				if (fresh) select(p.page, p.target);
				return;
			}
			focusViewport();
			apply(draft, p);
			return;
		}
		if (!fresh) return;
		select(p.page, p.target);
		focusViewport();
		const { destination } = p.guide;
		if (
			sameValue(p.target.path, p.result.path) &&
			(destination.type !== 'row' || destination.index === p.target.row) &&
			sameValue(p.model, p.result.model)
		)
			return;
		const starting = draft.begin(p.target.path);
		const revision = draft.revision;
		pending = { draft, revision, proposal: p };
		void starting.then((ok) => {
			if (
				ok &&
				pending?.draft === draft &&
				read().draft === draft &&
				pending.revision === revision &&
				draft.revision === revision + 1
			)
				apply(draft, pending.proposal, true);
		});
	}
	// Сервер иногда отклоняет положение до подготовки PNG. Восстанавливаем
	// только последний жест и запрашиваем карту восстановленной версии заново.
	function recover(revision: number, message: string) {
		const { draft, template } = read();
		if (
			!draft?.canRecoverPosition ||
			checkpoint?.draft !== draft ||
			checkpoint.revision !== revision ||
			draft.revision !== revision ||
			template !== draft.template
		)
			return false;
		if (
			draft.deferUntilStay(() => {
				if (read().draft === draft) recover(revision, message);
			})
		)
			return true;
		const { model, target, temporaryBand, opened } = checkpoint;
		checkpoint = null;
		pending = null;
		if (opened) draft.cancel();
		else {
			draft.stage(model, target.path, { part: target.part, row: target.row }, temporaryBand);
			moved(model, draft.template, target.path, target.path);
		}
		draft.rejectPosition(message);
		return true;
	}
	function step(key: string, shift: boolean) {
		const { fresh, draft, template } = read();
		const delta = arrowStep(key, shift);
		if (!delta || !draft || draft.mode === 'terms') return false;
		if (held) return true;
		// Только однородная серия нажатий использует снимок начала жеста.
		const repeat = !fresh && current?.keyboard ? current : null;
		if (!repeat && !chosen) return false;
		const point = repeat ?? chosen!;
		const model = repeat?.model ?? template;
		if (blockAt(model, point.target.path)?.body.type === 'typst_code') return false;
		if (point.target.row !== null && !delta.dy) return false;
		const previous = repeat?.guide.delta;
		const sum = { dx: (previous?.dx ?? 0) + delta.dx, dy: (previous?.dy ?? 0) + delta.dy };
		const steps = [...(repeat?.steps ?? []), delta.dy];
		commit(proposal(model, point, sum, true, steps, repeat?.temporaryBand), !!repeat);
		return true;
	}
	function pointer(page: EditorPage, target: EditorRegion, delta: Delta, drop: boolean) {
		const { enabled, fresh, template, draft, pages } = read();
		if (!enabled || !fresh || !draft || !pages?.includes(page)) return;
		const p = proposal(template, { page, target }, delta, false, []);
		drag = drop ? null : p;
		if (drop) commit(p);
	}
	return {
		get target() {
			return chosen?.target ?? null;
		},
		get guide() {
			return guide;
		},
		get warning() {
			return drag ? warning(drag, read().pages) : null;
		},
		get moving() {
			return !!drag;
		},
		hold(active: boolean) {
			if (active) read().draft?.dismissPosition();
			held = active;
		},
		get holding() {
			return held;
		},
		cancel() {
			drag = null;
		},
		recover,
		received(revision: number) {
			// До завершения предыдущего автосохранения приходит карта исходного листа.
			if (read().draft?.starting) return;
			if (checkpoint?.revision === revision && checkpoint.draft === read().draft) checkpoint = null;
			if (pending?.revision === revision && pending.draft === read().draft) pending = null;
		},
		select,
		selectTable,
		step,
		pointer
	};
}
