import { listDictionary, dictionaryUsage } from '#lib/api/catalogs.js';
import { loadDictionaries } from '#lib/intake/ranking.js';
import { listMasters } from '#lib/api/masters.js';
import type { MasterList } from '#lib/orders/masters.js';

export function createOrderDictionaries(enabled: () => boolean) {
	let dictionaries = $state.raw<{
		masters: MasterList;
		warranty: string[];
		client_part: string[];
		work_done: string[];
		completeness: string[];
		condition: string[];
		device_type: string[];
		brand: string[];
		color: string[];
	}>({
		masters: null,
		warranty: [],
		client_part: [],
		work_done: [],
		completeness: [],
		condition: [],
		device_type: [],
		brand: [],
		color: []
	});

	// The dictionaries of the fields, once per opening of the card: settings may have changed. The masters
	// on their own: dictionaries not read leave them, and the other way round.
	$effect(() => {
		if (!enabled()) return;
		const kinds = [
			'warranty',
			'client_part',
			'work_done',
			'device_type',
			'brand',
			'color',
			'completeness',
			'condition'
		] as const;
		let current = true;
		listMasters().then(
			(masters) => {
				if (current) dictionaries = { ...dictionaries, masters };
			},
			() => {
				// Not read: the chosen master keeps its name.
				if (current) dictionaries = { ...dictionaries, masters: 'failed' };
			}
		);
		void loadDictionaries(
			kinds,
			['completeness', 'condition'],
			{ list: (k) => listDictionary(k), usage: dictionaryUsage },
			(lists) => {
				if (current) dictionaries = { ...dictionaries, ...lists };
			}
		);
		return () => {
			current = false;
		};
	});

	return {
		get value() {
			return dictionaries;
		}
	};
}
export type OrderDictionaries = ReturnType<typeof createOrderDictionaries>['value'];
