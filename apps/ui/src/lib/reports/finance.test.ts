// @vitest-environment node
import type { FinanceHistory } from '$api/FinanceHistory';
import { expect, it } from 'vitest';
import {
	ruleDay,
	editRule,
	historyWithDraft,
	makeDraft,
	changesPast,
	periodOn,
	hasShares
} from './finance.js';

const query = { from: '2026-11-01', to: '2026-11-30', service_point_id: 1 };
const today = '2026-11-25';
const source: FinanceHistory = {
	version: 3,
	rules: [
		{ start: '2026-10-10', mode: 'orders', categories: ['Аренда'], participants: [] },
		{
			start: '2026-11-20',
			mode: 'shares',
			categories: ['Доставка'],
			participants: [{ name: 'Олег', bps: 4000 }]
		},
		{ start: '2026-12-01', mode: 'orders', categories: [], participants: [] }
	],
	reserves: [
		{ day: '2026-11-15', name: 'Аренда', amount: 5000, point_id: 1 },
		{ day: '2026-11-15', name: 'Оборудование', amount: 100, point_id: 2 },
		{ day: '2026-10-10', name: 'Общий', amount: 120, point_id: 0 }
	]
};

it('выбирает последнее правило периода и не переписывает начало предыдущего месяца', () => {
	expect(ruleDay(source, query, today)).toBe('2026-11-20');
	expect(ruleDay(source, { ...query, to: '2026-11-15' }, today)).toBe('2026-11-01');
	expect(ruleDay(source, {}, today)).toBe(today);
	const draft = makeDraft(source, query, today);
	expect(draft.rule.participants[0]?.bps).toBe(4000);
	draft.rule = editRule(source, '2026-11-05');
	expect(draft.rule.categories).toEqual(['Аренда']);
	draft.rule.categories.push('Доставка');
	const result = historyWithDraft(source, query, draft);
	expect(result.rules.map((x) => x.start)).toEqual([
		'2026-10-10',
		'2026-11-05',
		'2026-11-20',
		'2026-12-01'
	]);
	expect(result.rules[0]?.categories).toEqual(['Аренда']);
	expect(changesPast(source, result, today)).toBe(true);
	expect(source.rules).toHaveLength(3);
});

it('не создаёт новое правило при изменении одного резерва и сохраняет другие периоды и точки', () => {
	const draft = makeDraft(source, query, today);
	expect(draft.reserves.map((x) => x.name)).toEqual(['Аренда']);
	draft.reserves = [];
	const next = historyWithDraft(source, query, draft);
	expect(next.rules).toEqual(source.rules);
	expect(next.reserves.map((r) => r.name)).toEqual(['Общий', 'Оборудование']);
	expect(changesPast(source, next, today)).toBe(true);
	expect(changesPast(source, next, '2026-11-15')).toBe(false);
});

it('удаление одного правила не меняет более поздние назначения', () => {
	const draft = makeDraft(source, query, today);
	draft.remove = true;
	const next = historyWithDraft(source, query, draft);
	expect(next.rules.map((x) => x.start)).toEqual(['2026-10-10', '2026-12-01']);
	expect(next.version).toBe(3);
	expect(changesPast(source, next, '2026-11-19')).toBe(false);
});

it('определяет граничный день и смешанный расчёт с открытой датой', () => {
	const periods = [
		{ from: null, to: '2026-11-19', mode: 'orders' as const },
		{ from: '2026-11-20', to: null, mode: 'shares' as const }
	];
	expect(periodOn(periods, '2026-11-19')).toBe(periods[0]);
	expect(periodOn(periods, '2026-11-20')).toBe(periods[1]);
	expect(hasShares({ periods })).toBe(true);
	expect(hasShares(null)).toBe(false);
});
