import type { Block } from '$api/Block';
import type { DocumentField } from '$api/DocumentField';
import type { EditorRegion } from '$api/EditorRegion';
import type { Template } from '$api/Template';
import type { TermsGroup } from '$api/TermsGroup';
import type { TermsPartKind } from '$api/TermsPartKind';
import { sameValue } from '#lib/orders/merge.js';
import { normalizeSearch } from '#lib/format/search.js';
import { blockAt, replaceBlock, type BlockPath } from './ops.js';
import { sameTarget, type SheetPart, type SheetTarget } from './sheet-geometry.js';

type LinkedPart = { path: BlockPath; part: TermsPartKind };

export type TextTarget = SheetTarget & {
	source: string;
	fields: readonly DocumentField[];
	hasFields: boolean;
	groups: TermsGroup[];
	linked: LinkedPart[];
} & ({ mode: 'template'; group?: never } | { mode: 'terms'; group: TermsGroup });

export type InlineEdit = {
	page: number;
	role: EditorRegion['role'];
	target: TextTarget;
};

/** Выражения как в mw-docs: до первой закрывающей скобки, вложенная открывает новое имя. */
function substitutions(source: string, fields: readonly DocumentField[]) {
	const names = new Map(fields.map((f) => [normalizeSearch(f.placeholder), f.key]));
	const groups = new Set<TermsGroup>();
	let hasFields = false;
	let single: TermsGroup | undefined;
	for (const match of source.matchAll(/\{([^{}]*)\}/g)) {
		const key = names.get(normalizeSearch(match[1]!));
		if (!key) continue;
		hasFields = true;
		const group =
			key === 'firm.intake_terms' ? 'intake' : key === 'firm.issue_terms' ? 'issue' : null;
		if (!group) continue;
		groups.add(group);
		if (match[0] === source.trim()) single = group;
	}
	return { hasFields, groups: [...groups], single };
}

/** Один Body и по одной части с тем же признаком, даже в другой колонке.
 * При дублировании связи неоднозначны. Не меняем чужие блоки по соседству. */
function related(model: Template, path: BlockPath, group: TermsGroup): LinkedPart[] {
	const all: LinkedPart[] = [];
	function visit(block: Block, at: BlockPath) {
		const terms = block.print?.terms;
		if (block.body.type === 'text' && terms?.group === group)
			all.push({ path: at, part: terms.part });
		if (block.body.type === 'columns')
			block.body.columns.forEach((column, c) =>
				column.forEach((child, j) => visit(child, [...at, c, j]))
			);
	}
	model.blocks.forEach((block, i) => visit(block, [i]));
	if (all.filter((p) => p.part === 'body').length !== 1) return [{ path, part: 'body' }];
	return all.filter((p) => all.filter((other) => other.part === p.part).length === 1);
}

export type TextInputState = { model: Template; target: TextTarget };

/** Смена начертания или интервалов не завершает набор выражения. Если при
 * этом изменился текст, структура или другая часть модели, пути устарели. */
function continuesInput(
	model: Template,
	target: SheetTarget,
	block: Block,
	typing: TextInputState
) {
	if (!typing.target.linked.length || !sameTarget(typing.target, target)) return false;
	if (typing.model === model) return true;
	const old = blockAt(typing.model, target.path);
	return (
		old?.body.type === 'text' &&
		block.body.type === 'text' &&
		old.body.text === block.body.text &&
		sameValue(old.print?.terms, block.print?.terms) &&
		sameValue(replaceBlock(typing.model, target.path, block), model)
	);
}

/** Читаем исходное поле, а не содержимое заказа, для обеих копий по одному адресу. */
export function resolveText(
	model: Template,
	target: SheetTarget,
	fields: readonly DocumentField[],
	typing?: TextInputState | null
): TextTarget | null {
	const { path, part, row } = target;
	const block = blockAt(model, path);
	if (!block) return null;
	const body = block.body;
	let source: string;
	let linked: LinkedPart[] = [];
	if (row !== null) {
		if (body.type !== 'fields' || !body.rows[row] || (part !== 'label' && part !== 'value'))
			return null;
		source = body.rows[row][part];
	} else if (part === 'text' && body.type === 'text') {
		source = body.text;
		const terms = block.print?.terms;
		if (typing && continuesInput(model, target, block, typing)) linked = typing.target.linked;
		else if (terms?.part === 'body') linked = related(model, path, terms.group);
	} else if (
		body.type === 'signatures' &&
		(part === 'signature_left' || part === 'signature_right')
	) {
		source = part === 'signature_left' ? body.left : body.right;
	} else return null;
	const { groups, hasFields, single } = substitutions(source, part === 'label' ? [] : fields);
	const base = { path, part, row, source, groups, hasFields, linked, fields };
	return single && part === 'text'
		? { ...base, mode: 'terms', group: single }
		: { ...base, mode: 'template' };
}

/** Адреса частей сохраняются на весь набор в одном поле. Пока ссылка набрана
 * не до конца, текст не зависит от наличия и оформления старого договора. */
export function replaceText(model: Template, target: TextTarget, value: string): Template {
	const { path, part, row } = target;
	const block = blockAt(model, path);
	if (!block) return model;
	const body = block.body;
	if (row !== null) {
		if (body.type !== 'fields' || !body.rows[row] || (part !== 'label' && part !== 'value'))
			return model;
		const rows = body.rows.map((r, i) => (i === row ? { ...r, [part]: value } : r));
		return replaceBlock(model, path, { ...block, body: { ...body, rows } });
	}
	if (body.type === 'signatures' && (part === 'signature_left' || part === 'signature_right')) {
		return replaceBlock(model, path, {
			...block,
			body: { ...body, [part === 'signature_left' ? 'left' : 'right']: value }
		});
	}
	if (body.type !== 'text' || part !== 'text') return model;
	const next = replaceBlock(model, path, { ...block, body: { ...body, text: value } });
	if (target.linked.length) {
		const group = substitutions(value, target.fields).single;
		for (const link of target.linked) {
			const linked = blockAt(next, link.path);
			if (linked?.body.type !== 'text' || !linked.print) continue;
			if (group) linked.print.terms = { group, part: link.part };
			else delete linked.print.terms;
		}
	}
	return next;
}

function textValues(body: Block['body'] | undefined): string[] {
	switch (body?.type) {
		case 'signatures':
			return [body.left, body.right];
		case 'fields':
			return body.rows.flatMap((r) => [r.label, r.value]);
		case 'qr':
			return [body.caption, body.link];
		default:
			return [];
	}
}

/** При потере доступа оставляем весь ввод текущего блока. Выбор последнего
 * поля помогает только при отсутствии изменений относительно начала правки. */
export function recoverText(
	model: Template,
	path: BlockPath,
	part: SheetPart | null,
	last: string | null,
	original: Block | undefined
): string | null {
	const body = blockAt(model, path)?.body;
	if (body?.type === 'typst_code') return body.code;
	if (body?.type === 'text') return body.text;
	const values = textValues(body);
	// У нового или заменённого блока все поля введены заново.
	const previous = original && body?.type === original.body.type ? textValues(original.body) : [];
	const changed = values.filter((value, i) => value !== previous[i]);
	if (changed.length) return changed.filter((value) => value !== '').join('\n');
	const matching = values.find((v) => v.replace(/\r\n?/g, '\n') === last);
	if (matching !== undefined) return matching;
	if (body?.type === 'qr' || !values.length) return null;
	const selected = part && resolveText(model, { ...part, path }, []);
	return selected?.source ?? values.join('\n');
}

export const SHEET_TEXT = Symbol('sheet-text');

export type SheetText = {
	readonly fields: readonly DocumentField[] | null;
	readonly path: BlockPath | null;
	readonly enabled: boolean;
	change(target: SheetTarget, value: string): void;
	open(target: SheetTarget, group: TermsGroup): void;
};
