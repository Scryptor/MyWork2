import type { ClientPhone } from '$api/ClientPhone';
import { getClient } from '#lib/api/clients.js';
import { dialNumber, formatPhone } from '#lib/format/phone.js';
import { copyText, menuClipboard } from './clipboard.svelte.js';
import type { Commands, MenuCommand, ResolvedItem } from './types.js';

const available = (phones: ClientPhone[]) => phones.filter((p) => p.phone.trim());
const digits = (p: ClientPhone) => dialNumber(p.phone, p.country);
const call = (number: string) => window.location.assign('tel:' + number);

export async function getMenuClient(id: number, signal: AbortSignal) {
	const client = await getClient(id, signal);
	signal.throwIfAborted();
	if (client.id !== id) throw new Error('Клиент изменился');
	return client;
}

function itemsFor(phones: ClientPhone[], action: (number: string) => unknown) {
	return phones.map((p) => ({
		label: [formatPhone(p.phone, p.country), p.note].filter(Boolean).join(' · '),
		run: () => action(digits(p))
	}));
}

export function phoneCommands(phones: ClientPhone[]): Commands {
	const numbers = available(phones);
	function choices(action: (number: string) => unknown): MenuCommand | undefined {
		const items = itemsFor(numbers, action);
		if (items.length > 1) return { children: items };
		if (items[0]) return { run: items[0].run };
	}
	return { phone: choices(copyText), call: choices(call) };
}

/** В строке заказа есть только основной номер. Актуальные телефоны возвращает карточка клиента. */
export function orderPhoneCommands(clientId: number): Commands {
	async function load(signal: AbortSignal) {
		const client = await getMenuClient(clientId, signal);
		const phones = available(client.phones);
		if (!phones.length) throw new Error('Нет доступных телефонов');
		return phones;
	}
	return {
		phone: {
			async loadChoices(signal, valid) {
				let choices: ResolvedItem[] | undefined;
				// WebKit требует начать запись при нажатии. Если нужен выбор, отменяем её
				// до передачи текста и копируем номер уже при следующем нажатии.
				await copyText(async (clipboard) => {
					const phones = await load(signal);
					clipboard.throwIfAborted();
					if (valid()) {
						if (phones.length === 1) return digits(phones[0]!);
						choices = itemsFor(phones, copyText);
					}
					menuClipboard.reset();
					return '';
				});
				return choices;
			}
		},
		call: {
			async loadChoices(signal, valid) {
				const phones = await load(signal);
				if (!valid()) return;
				if (phones.length > 1) return itemsFor(phones, call);
				call(digits(phones[0]!));
			}
		}
	};
}
