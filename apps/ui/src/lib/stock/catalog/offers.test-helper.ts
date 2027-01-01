import type { AppSettings } from '$api/AppSettings';
import type { Permission } from '$api/Permission';
import type { StockOffer } from '$api/StockOffer';
import type { StockOfferLinkState } from '$api/StockOfferLinkState';
import type { StockOfferPage } from '$api/StockOfferPage';
import { ApiError } from '#lib/api/client.js';
import { app } from '#lib/app/context.svelte.js';
import { POINTS, user } from '#lib/app/fixtures.test-helper.js';

export const live: Extract<StockOfferLinkState, { kind: 'live' }> = {
	kind: 'live',
	id: 418,
	version: 3,
	display_name: 'Модуль Samsung Galaxy A52'
};

export function offer(over: Partial<StockOffer> = {}): StockOffer {
	return {
		id: 40,
		version: 7,
		supplier: 'Вектор',
		sku: 'D-040',
		name: 'Модуль Galaxy A52 OLED',
		part_type: 'Дисплей',
		device_type: '',
		brand: 'Samsung',
		model: 'Galaxy A52',
		category_path: 'Модули',
		color: 'Белый',
		price: 238000,
		link: { kind: 'free' },
		hidden: false,
		created_at: '2026-12-07T10:00:00',
		updated_at: '2026-12-19T11:00:00',
		...over
	};
}

export function offers(...items: StockOffer[]): StockOfferPage {
	return { items, total: items.length };
}

export function access(
	permissions: Permission[] = ['stock_view', 'stock_create', 'stock_edit'],
	points = POINTS
) {
	app.set({
		server: {
			stock_operations: false,
			stock_catalog: true,
			warranty_refund: true,
			stock_entry_purchase: false,
			thermal_labels: false,
			cash_ledger: false,
			cash_opening: false,
			legacy_cash_review: false,
			status_visibility: false,
			serial_kind: false,
			firm_link_icons: false,
			vps_id: null,
			app: 'mw',
			version: '0.2.5',
			api_version: 1,
			auth_required: true,
			has_users: true,
			setup_required: false,
			server_time: '2026-12-19T11:00:00'
		},
		me: user({ permissions }),
		statuses: [],
		points,
		settings: { currency_symbol: '₽' } as AppSettings
	});
}

export function invalid(field: string, code: string, message: string) {
	return new ApiError(422, 'validation', 'Проверьте данные', {
		code: 'validation',
		message: 'Проверьте данные',
		fields: [{ field, code, message }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});
}
