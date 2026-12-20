import { ru } from '#lib/i18n/ru.js';

export const paymentMethods = (['cash', 'card', 'transfer'] as const).map((value) => ({
	value,
	label: ru.order.payments.methods[value]
}));
