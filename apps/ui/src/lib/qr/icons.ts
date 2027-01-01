import vk from '../../../../../crates/mw-qr/src/icons/vk.png?inline';
import telegram from '../../../../../crates/mw-qr/src/icons/telegram.png?inline';
import max from '../../../../../crates/mw-qr/src/icons/max.png?inline';
import whatsapp from '../../../../../crates/mw-qr/src/icons/whatsapp.png?inline';
import maps from '../../../../../crates/mw-qr/src/icons/yandex_maps.png?inline';
import gis from '../../../../../crates/mw-qr/src/icons/2gis.png?inline';

export const presets = [
	{ id: 'vk', title: 'ВКонтакте', src: vk },
	{ id: 'telegram', title: 'Telegram', src: telegram },
	{ id: 'max', title: 'MAX', src: max },
	{ id: 'whatsapp', title: 'WhatsApp', src: whatsapp },
	{ id: 'yandex_maps', title: 'Яндекс Карты', src: maps },
	{ id: '2gis', title: '2ГИС', src: gis }
].map(({ id, title, src }) => ({ id, title, png: src.split(',')[1] }));

export const plain = { id: '', title: 'Без значка', png: undefined };

/** Один и тот же рисунок в настройках, свойствах блока и форме этикетки. */
export function iconChoice(value = '') {
	if (value.startsWith('png:')) return { id: 'custom', title: 'Свой значок', png: value.slice(4) };
	return presets.find((icon) => icon.id === value) ?? plain;
}
