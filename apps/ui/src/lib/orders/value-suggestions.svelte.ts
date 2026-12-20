import type { OrderValueField } from '$api/OrderValueField';
import { orderValues } from '#lib/api/orders.js';

/** Последние варианты остаются на экране до ответа, кроме моделей другого бренда. */
export function createValueSuggestions({
	field,
	text,
	brand,
	enabled
}: {
	field: OrderValueField;
	text: () => string;
	brand?: () => string;
	enabled: () => boolean;
}) {
	let values = $state.raw<string[]>([]);
	let previousBrand: string | undefined;
	$effect(() => {
		if (!enabled()) return;
		const query = text().trim();
		const of = brand?.().trim() || undefined;
		if (previousBrand !== of) {
			previousBrand = of;
			values = [];
		}
		const controller = new AbortController();
		const timer = setTimeout(() => {
			orderValues(field, query, of, controller.signal).then(
				(result) => {
					if (!controller.signal.aborted) values = result;
				},
				// Даже без подсказок можно ввести любое значение.
				() => {}
			);
		}, 200);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});
	return {
		get values() {
			return values;
		}
	};
}
