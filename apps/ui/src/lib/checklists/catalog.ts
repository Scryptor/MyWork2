import type { ChecklistItem } from '$api/ChecklistItem';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import { normalizeSearch } from '#lib/format/search.js';
import { duplicateCheck, isPort, portName } from './positions.js';

interface Check {
	group: string;
	label: string;
	hint: string;
	aliases: string;
}

const category =
	(group: string) =>
	(label: string, hint: string, aliases = ''): Check => ({
		group,
		label,
		hint,
		aliases
	});

const inspect = category('Осмотр');
const power = category('Питание');
const input = category('Экран и управление');
const sound = category('Звук');
const camera = category('Камеры');
const network = category('Связь');
const sensor = category('Датчики');
const hardware = category('Компоненты');
export const portGroup = 'Разъёмы';
export const isPortGroup = (group: string) => normalizeSearch(group) === normalizeSearch(portGroup);
const port = category(portGroup);

// Ключи хранятся в заказе. Названия и порядок в новых наборах можно менять независимо от старых проверок.
const checks = {
	body: inspect(
		'Корпус и грани',
		'Осмотрите углы, кромки, заднюю крышку и стыки. Укажите место сколов или вмятин.',
		'рамка царапины'
	),
	glass: inspect(
		'Стекло экрана',
		'Проверьте стекло под углом. Отделите дефекты защитной плёнки от трещин самого экрана.'
	),
	buttons: inspect(
		'Кнопки',
		'Проверьте ход и отклик каждой кнопки, включая громкость и блокировку.'
	),
	hinges: inspect(
		'Петли и крышка',
		'Проверьте люфт, удержание угла и состояние креплений.',
		'шарниры'
	),
	strap: inspect('Ремешок и застёжка', 'Проверьте фиксацию с обеих сторон и состояние застёжки.'),
	seals: inspect(
		'Пломбы и крепёж',
		'Отметьте повреждённые пломбы, следы вскрытия и отсутствующие винты.',
		'винты болты'
	),
	kit: inspect(
		'Комплектность',
		'Сверьте с клиентом аксессуары, кабели, переходники и съёмные детали.'
	),
	power: power(
		'Включение',
		'Устройство запускается и не выключается самопроизвольно.',
		'старт запуск'
	),
	charge: power(
		'Зарядка по кабелю',
		'Проверьте фиксацию штекера и рост уровня заряда с исправным кабелем.',
		'проводная заряд разъем питания'
	),
	battery: power(
		'Аккумулятор',
		'Проверьте работу без кабеля. Если доступно, запишите остаточную ёмкость и число циклов.',
		'акб батарея'
	),
	wireless: power(
		'Беспроводная зарядка',
		'На совместимой станции убедитесь в начале зарядки.',
		'qi magsafe'
	),
	adapter: power(
		'Блок питания',
		'Проверьте маркировку, состояние кабеля и работу от адаптера.',
		'бп адаптер зарядное устройство'
	),
	case: power(
		'Зарядный кейс',
		'Убедитесь, что оба наушника заряжаются в кейсе и крышка закрывается.',
		'футляр'
	),
	screen: input(
		'Изображение и подсветка',
		'На светлом и тёмном фоне проверьте пятна, полосы, мерцание и регулировку яркости.',
		'экран дисплей матрица пиксели'
	),
	touch: input(
		'Сенсорный экран',
		'Проведите линии по краям и через центр. Проверьте два касания одновременно.',
		'тач тачскрин мультитач touchscreen'
	),
	keyboard: input('Клавиатура', 'Проверьте все ряды клавиш, сочетания с Fn и подсветку.'),
	touchpad: input('Тачпад', 'Проверьте перемещение, клики и прокрутку двумя пальцами.', 'трекпад'),
	stylus: input(
		'Стилус',
		'Проверьте линии по всей площади экрана, реакцию на нажатие и кнопки.',
		'pen pencil'
	),
	biometric: input(
		'Face ID / Touch ID',
		'Попросите владельца разблокировать устройство лицом или отпечатком.',
		'биометрия палец лицо сканер'
	),
	controller: input(
		'Геймпад',
		'Проверьте подключение, кнопки, стики в покое и движении, триггеры.',
		'джойстик дрифт'
	),
	remote: input('Пульт', 'Проверьте питание, громкость и переходы по меню.', 'ду'),
	speakers: sound(
		'Динамики',
		'Воспроизведите тестовый звук на разной громкости. Проверьте хрипы и баланс каналов.',
		'звук мультимедиа'
	),
	earpiece: sound(
		'Разговорный динамик',
		'Проверьте слышимость и отсутствие треска при разговоре.',
		'слуховой'
	),
	mic: sound(
		'Микрофон',
		'Сделайте короткую тестовую запись с согласия клиента и проверьте разборчивость речи.'
	),
	vibration: sound('Вибрация', 'Проверьте виброотклик при уведомлении или нажатии.', 'вибромотор'),
	left: sound('Левый наушник', 'Проверьте левый канал отдельно, затем вместе с правым.'),
	right: sound('Правый наушник', 'Проверьте правый канал отдельно, затем вместе с левым.'),
	anc: sound(
		'Шумоподавление',
		'Сравните звук при переключении шумоподавления и прозрачности.',
		'anc'
	),
	rear: camera(
		'Основная камера',
		'Проверьте фокус вблизи и вдали, смену объективов и чёткость картинки.',
		'задняя автофокус'
	),
	front: camera(
		'Фронтальная камера',
		'Проверьте резкость и отсутствие пятен в режиме селфи.',
		'передняя'
	),
	flash: camera('Вспышка и фонарик', 'Проверьте включение фонарика и вспышку при съёмке.'),
	webcam: camera('Веб-камера', 'Проверьте картинку, шторку и индикатор работы.', 'webcam'),
	lens: camera('Объектив', 'Осмотрите стекло, проверьте фокусировку и ход зума.', 'оптика'),
	record: camera(
		'Запись и воспроизведение',
		'С согласия клиента запишите тестовый ролик на сервисную карту и проверьте звук и изображение.',
		'видео регистратор'
	),
	data: network(
		'Передача данных по кабелю',
		'Подключите кабель для передачи данных. Проверьте обнаружение устройства без доступа к файлам клиента.',
		'usb подключение к компьютеру'
	),
	wifi: network(
		'Wi-Fi',
		'Подключитесь к тестовой сети и проверьте передачу данных.',
		'вайфай wlan'
	),
	bluetooth: network(
		'Bluetooth',
		'Проверьте сопряжение и связь с тестовым устройством.',
		'блютуз блютус bt'
	),
	cell: network(
		'SIM и мобильная сеть',
		'Проверьте регистрацию в сети, голосовой вызов и мобильные данные.',
		'сим esim lte 4g 5g'
	),
	nfc: network('NFC', 'Проверьте чтение тестовой метки без платёжных операций.', 'нфс'),
	gps: network(
		'Геолокация',
		'С разрешения владельца проверьте определение местоположения.',
		'gps глонасс'
	),
	proximity: sensor(
		'Датчик приближения',
		'При разговоре закройте и откройте датчик. Экран должен гаснуть и включаться.'
	),
	rotation: sensor(
		'Поворот экрана',
		'Включите автоповорот и проверьте обе ориентации.',
		'гироскоп акселерометр'
	),
	light: sensor('Автояркость', 'Проверьте реакцию на изменение освещения.', 'освещенность'),
	pulse: sensor(
		'Датчик пульса',
		'Попросите владельца проверить, запускается ли измерение на часах.'
	),
	boot: hardware(
		'Загрузка системы',
		'Проверьте запуск до экрана входа и сообщения об ошибках.',
		'ос windows'
	),
	drive: hardware(
		'Диск и S.M.A.R.T.',
		'Проверьте, виден ли накопитель, и статус S.M.A.R.T. каждого диска. Запишите предупреждения.',
		'ssd hdd nvme накопитель'
	),
	memory: hardware(
		'Оперативная память',
		'Сверьте доступный объём и результат быстрой диагностики памяти.',
		'озу ram'
	),
	cooling: hardware(
		'Охлаждение',
		'Проверьте шум вентиляторов и показания температуры в простое.',
		'кулер нагрев'
	),
	gpu: hardware(
		'Видеокарта',
		'Проверьте определение адаптера и отсутствие артефактов на экране.',
		'gpu графика'
	),
	optical: hardware(
		'Оптический привод',
		'Проверьте загрузку, чтение и извлечение тестового диска.',
		'blu-ray dvd'
	),
	'usb-a': port(
		'USB-A',
		'Проверьте распознавание устройства в каждом гнезде. Разделите стороны на отдельные пункты при необходимости.',
		'usb type a юсб а усб'
	),
	'usb-c': port(
		'USB-C',
		'Проверьте передачу данных в обеих ориентациях штекера. Отдельно отметьте зарядку, если она поддерживается.',
		'usb type-c тайп си юсб с усб'
	),
	'micro-usb': port(
		'Micro-USB',
		'Проверьте фиксацию штекера, питание и передачу данных.',
		'микро юсб'
	),
	'mini-usb': port('Mini-USB', 'Проверьте соединение и обмен данными с компьютером.', 'мини юсб'),
	'usb-b': port(
		'USB-B',
		'Проверьте подключение к компьютеру через кабель USB-B.',
		'принтер usb type b'
	),
	lightning: port(
		'Lightning',
		'Проверьте зарядку и передачу данных обеими сторонами штекера.',
		'лайтнинг iphone'
	),
	thunderbolt: port(
		'Thunderbolt',
		'Подключите совместимое устройство Thunderbolt и проверьте его обнаружение.',
		'тандерболт thunderbolt 3 4 5'
	),
	hdmi: port(
		'HDMI',
		'Проверьте изображение и звук на внешнем экране. Укажите номер порта.',
		'ашдими arc'
	),
	'mini-hdmi': port(
		'Mini HDMI',
		'Проверьте вывод изображения и звука через Mini HDMI.',
		'мини hdmi'
	),
	'micro-hdmi': port(
		'Micro HDMI',
		'Проверьте вывод изображения и звука через Micro HDMI.',
		'микро hdmi'
	),
	displayport: port(
		'DisplayPort',
		'Проверьте вывод изображения и доступные режимы экрана.',
		'dp дисплейпорт'
	),
	'mini-dp': port(
		'Mini DisplayPort',
		'Проверьте подключение внешнего монитора через Mini DisplayPort.',
		'mini dp мини dp mdp thunderbolt 1 2'
	),
	vga: port('VGA', 'Проверьте контакты и цвета на внешнем мониторе.', 'd-sub'),
	dvi: port('DVI', 'Осмотрите контакты, проверьте изображение на мониторе.'),
	rj45: port(
		'Ethernet · RJ-45',
		'Проверьте фиксацию кабеля, соединение и передачу данных по сети.',
		'lan сеть интернет витая пара'
	),
	jack: port(
		'Аудио 3,5 мм',
		'Проверьте оба канала наушников и микрофон, если разъём комбинированный.',
		'jack джек 3.5 aux гарнитура'
	),
	rca: port(
		'RCA',
		'Проверьте каждый канал подходящим аудио- или видеосигналом.',
		'тюльпан av композит'
	),
	toslink: port(
		'Оптический аудиоразъём',
		'Проверьте цифровой звук с совместимым приёмником.',
		's/pdif toslink spdif'
	),
	antenna: port(
		'Антенный вход',
		'Подключите подходящую антенну и проверьте приём сигнала.',
		'tv rf коаксиальный'
	),
	sd: port(
		'Картридер SD',
		'Проверьте фиксацию и чтение сервисной карты без форматирования.',
		'слот sdhc sdxc'
	),
	microsd: port(
		'Слот microSD',
		'Проверьте чтение тестовой карты и работу механизма извлечения.',
		'tf микро сд карта памяти'
	),
	sim: port('Лоток SIM', 'Осмотрите лоток и проверьте распознавание карты в каждом слоте.', 'сим'),
	dc: port(
		'Питание · DC',
		'Проверьте посадку штекера и питание от совместимого адаптера.',
		'круглый разъем зарядка блок питания'
	),
	magsafe: port(
		'MagSafe',
		'Проверьте магнитную фиксацию, индикацию и зарядку ноутбука.',
		'макбук магсейф'
	),
	pogo: port(
		'Контакты док-станции',
		'Осмотрите контакты и проверьте работу с совместимым аксессуаром.',
		'pogo pin smart connector магнитный'
	),
	iec: port(
		'Сетевое питание · IEC',
		'Проверьте состояние гнезда и работу с исправным шнуром.',
		'220 c14 сетевой кабель'
	),
	sata: port('SATA', 'Проверьте фиксацию кабеля и обнаружение накопителя.', 'сата'),
	m2: port('Слот M.2', 'Проверьте крепление и обнаружение совместимого накопителя.', 'nvme ssd')
};

type Key = keyof typeof checks;
const entries = new Map<string, Check>(Object.entries(checks));
const item = (key: Key): ChecklistItem => ({
	key,
	label: checks[key].label,
	group: checks[key].group,
	icon: key
});
export const catalog = (Object.keys(checks) as Key[]).map(item);

export function existingCheck(items: ChecklistItem[], choice: ChecklistItem) {
	const label = normalizeSearch(choice.label);
	return items.find(
		(entry) =>
			(entry.key === choice.key && normalizeSearch(entry.label) === label) ||
			(entry.icon === choice.icon && isPort(entry) && normalizeSearch(portName(entry)) === label) ||
			duplicateCheck(entry, choice)
	);
}

export function groupName(items: ChecklistItem[], group: string) {
	const normalized = normalizeSearch(group);
	return items.find((entry) => normalizeSearch(entry.group) === normalized)?.group ?? group;
}

// Копии остаются рядом, новый пункт попадает в конец своего раздела.
export function insertionIndex(items: ChecklistItem[], group: string, after?: string) {
	const last = items.findLastIndex((i) => (after ? i.key === after : i.group === group));
	return last === -1 ? items.length : last + 1;
}

export function hintFor(key: string): string {
	return entries.get(key)?.hint ?? '';
}

function compact(text: string): string {
	return normalizeSearch(text).replace(/[^a-zа-я0-9]/g, '');
}

export type CatalogFilter = 'all' | 'functions' | 'ports';

export function searchCatalog(query: string, filter: CatalogFilter = 'all'): ChecklistItem[] {
	const term = compact(query);
	return catalog.filter(({ key, label, group }) => {
		if (filter !== 'all' && (filter === 'ports') !== (group === portGroup)) return false;
		const aliases = entries.get(key)?.aliases ?? '';
		return [label, group, aliases].some((text) => compact(text).includes(term));
	});
}

const preset = (id: string, name: string, keys: Key[]): ChecklistTemplate => ({
	id,
	name,
	items: keys.map(item)
});

export const builtins = [
	preset('phone', 'Телефон', [
		'body',
		'glass',
		'buttons',
		'power',
		'charge',
		'battery',
		'screen',
		'touch',
		'biometric',
		'earpiece',
		'speakers',
		'mic',
		'vibration',
		'rear',
		'front',
		'flash',
		'cell',
		'wifi',
		'bluetooth',
		'nfc',
		'data',
		'proximity',
		'rotation'
	]),
	preset('laptop', 'Ноутбук', [
		'body',
		'hinges',
		'power',
		'charge',
		'battery',
		'screen',
		'keyboard',
		'touchpad',
		'boot',
		'drive',
		'memory',
		'cooling',
		'wifi',
		'bluetooth',
		'speakers',
		'mic',
		'webcam',
		'usb-a',
		'usb-c',
		'hdmi',
		'jack',
		'rj45',
		'sd'
	]),
	preset('tablet', 'Планшет', [
		'body',
		'glass',
		'buttons',
		'power',
		'charge',
		'battery',
		'screen',
		'touch',
		'stylus',
		'speakers',
		'mic',
		'rear',
		'front',
		'wifi',
		'bluetooth',
		'cell',
		'data',
		'rotation'
	]),
	preset('console', 'Игровая приставка', [
		'body',
		'buttons',
		'seals',
		'power',
		'controller',
		'boot',
		'drive',
		'cooling',
		'optical',
		'wifi',
		'bluetooth',
		'hdmi',
		'usb-a',
		'usb-c',
		'rj45'
	]),
	preset('desktop', 'Компьютер', [
		'body',
		'buttons',
		'seals',
		'power',
		'adapter',
		'boot',
		'drive',
		'memory',
		'gpu',
		'cooling',
		'usb-a',
		'usb-c',
		'hdmi',
		'displayport',
		'jack',
		'rj45'
	]),
	preset('display', 'Монитор / телевизор', [
		'body',
		'buttons',
		'power',
		'screen',
		'remote',
		'speakers',
		'wifi',
		'hdmi',
		'displayport',
		'usb-a',
		'jack',
		'rj45',
		'antenna'
	]),
	preset('watch', 'Часы', [
		'body',
		'glass',
		'strap',
		'buttons',
		'power',
		'battery',
		'screen',
		'touch',
		'speakers',
		'mic',
		'vibration',
		'bluetooth',
		'gps',
		'pulse',
		'pogo'
	]),
	preset('headphones', 'Наушники', [
		'body',
		'buttons',
		'power',
		'charge',
		'battery',
		'case',
		'left',
		'right',
		'mic',
		'anc',
		'bluetooth'
	]),
	preset('speaker', 'Колонка', [
		'body',
		'buttons',
		'power',
		'charge',
		'battery',
		'speakers',
		'mic',
		'bluetooth',
		'jack',
		'usb-c'
	]),
	preset('camera', 'Камера / видеорегистратор', [
		'body',
		'buttons',
		'power',
		'charge',
		'battery',
		'screen',
		'lens',
		'record',
		'mic',
		'wifi',
		'sd',
		'microsd',
		'usb-c',
		'micro-usb'
	]),
	preset('universal', 'Универсальный', ['body', 'buttons', 'kit', 'power', 'adapter'])
];

const devices: [RegExp, string][] = [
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

export function suggestTemplate(deviceType: string): string {
	const type = compact(deviceType);
	return devices.find(([pattern]) => pattern.test(type))?.[1] ?? 'universal';
}
