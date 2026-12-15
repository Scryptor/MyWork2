import type { ChecklistOutline } from '$api/ChecklistOutline';
import { normalizeSearch } from '#lib/format/search.js';

export function compact(text: string): string {
	return normalizeSearch(text).replace(/[^a-zа-я0-9]/g, '');
}

const devices: [RegExp, ChecklistOutline][] = [
	[/^(телефон|смартфон|мобильныйтелефон|сотовыйтелефон|айфон|iphone|smartphone|phone)/, 'phone'],
	[
		/^(ноут|игровойноут|нетбук|ультрабук|макбук|хромбук|laptop|notebook|netbook|macbook|chromebook)/,
		'laptop'
	],
	[/^(планшет|айпад|ipad|tablet)/, 'tablet'],
	[
		/^(пк$|компьютер|персональныйкомп|системн|моноблок|неттоп|минипк|desktop|imac|macmini|pc$)/,
		'desktop'
	],
	[
		/^(приставк|игроваяприставк|игроваяконсоль|консоль|playstation|ps[1-5]|xbox|nintendo)/,
		'console'
	],
	[/^(монитор|телевизор|тв$|monitor|tv$)/, 'display'],
	[/^(часы|смартчасы|умныечасы|applewatch|smartwatch)/, 'watch'],
	[/^(наушник|гарнитур|беспроводныенаушник|airpods|tws)/, 'headphones'],
	[/^(колонк|акустика|портативнаяколонк|блютузколонк|bluetoothколонк)/, 'speaker'],
	[
		/^(камер|фотоаппарат|фотокамер|видеокамер|видеорегистратор|регистратор|экшнкамер|gopro)/,
		'camera'
	]
];

export function suggestTemplate(deviceType: string): ChecklistOutline {
	const type = compact(deviceType);
	return devices.find(([pattern]) => pattern.test(type))?.[1] ?? 'universal';
}
