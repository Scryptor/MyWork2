import { tick } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import { frequentWorks } from '#lib/api/orders.js';
import { matchesQuery, normalizeSearch } from '#lib/format/index.js';
import { ru } from '#lib/i18n/ru.js';

type WorkGroup = { label?: string; items: string[] };

export function createWorkSuggestions(options: {
	open: () => boolean;
	orderId: () => number;
	deviceType: () => string;
	items: () => string[];
	query: () => string;
}) {
	const activeOrder = $derived(options.open() ? options.orderId() : null);
	const deviceType = $derived(options.deviceType().trim());
	let frequent = $state.raw<string[]>([]);
	let list: HTMLElement | undefined;

	// После ответа сервера кнопка может оказаться в другой группе и потерять фокус.
	async function update(names: string[]) {
		const active = list?.querySelector<HTMLButtonElement>('button:focus');
		frequent = names;
		if (!active) return;
		await tick();
		if (active.isConnected || !list?.isConnected || !document.activeElement?.contains(list)) return;
		Array.from(list.querySelectorAll('button'))
			.find((button) => button.value === active.value)
			?.focus();
	}

	$effect(() => {
		frequent = [];
		if (activeOrder === null || !deviceType) return;
		const controller = new AbortController();
		frequentWorks(deviceType, controller.signal).then(
			(names) => {
				if (!controller.signal.aborted && Array.isArray(names)) void update(names);
			},
			// Старый сервер и сбои сети не мешают выбору из справочника.
			() => {}
		);
		return () => controller.abort();
	});

	// В старых справочниках встречаются варианты одного названия с разным регистром.
	const catalog = $derived.by(() => {
		const unique = new SvelteMap<string, string>();
		for (const item of options.items()) {
			const key = normalizeSearch(item);
			if (key && !unique.has(key)) unique.set(key, item);
		}
		return unique;
	});
	const groups = $derived.by(() => {
		const query = options.query().trim();
		if (query) {
			const items = [...catalog.values()].filter((item) => matchesQuery(item, query));
			return items.length ? [{ items }] : [];
		}
		const remaining = new SvelteMap(catalog);
		const top: string[] = [];
		for (const name of frequent) {
			if (typeof name !== 'string') continue;
			const key = normalizeSearch(name);
			const item = remaining.get(key);
			if (!item) continue;
			top.push(item);
			remaining.delete(key);
			if (top.length === 5) break;
		}
		const result: WorkGroup[] = [];
		if (top.length) result.push({ label: ru.order.frequentWorks, items: top });
		if (remaining.size)
			result.push({
				label: top.length ? ru.order.otherWorks : undefined,
				items: [...remaining.values()]
			});
		return result;
	});
	return {
		keepFocus(element: HTMLElement) {
			list = element;
			return () => {
				list = undefined;
			};
		},
		get groups(): WorkGroup[] {
			return groups;
		},
		get first() {
			return groups[0]?.items[0];
		},
		get count() {
			return groups.reduce((count, group) => count + group.items.length, 0);
		}
	};
}
