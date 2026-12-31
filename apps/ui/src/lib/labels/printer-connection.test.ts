import { mockIPC } from '@tauri-apps/api/mocks';
import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import { expect, it, afterEach, vi } from 'vitest';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelCatalog } from '$api/LabelCatalog';
import * as api from '#lib/api/labels.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { resetSession } from '#lib/app/session-reset.js';
import { clearToken, setToken } from '#lib/api/session.js';
import Service from './Service.svelte';
import { Station } from './printers.svelte.js';
import PrinterEdit from './PrinterEdit.svelte';
import Printers from './Printers.svelte';
import Profile from './Profile.svelte';
import { newRoll } from './rolls.js';

const stock = { ...newRoll(58, 40, 2, 'D', 300)!, darkness: 8, speed: 3 };
const catalog = { profiles: [stock] } as LabelCatalog;
const printer: LabelPrinter = {
	id: 7,
	version: 2,
	name: 'Наклейки',
	station: 'Приёмка',
	profile: { ...stock, darkness: null, speed: null },
	system: true,
	emulator: false,
	shared: false,
	paired: false,
	pending: false,
	online: false,
	paused: false,
	status: 'Требуется подключение',
	last_seen_seconds: null
};
const queue = 'NIIMBOT B1 Pro (USB)';
const other = 'NIIMBOT B1 Pro (USB) 2';
const button = (name: string) => screen.getByRole('button', { name });
const radio = (name: string) => screen.getByRole('radio', { name });
const input = (name: string, value: string) =>
	fireEvent.input(screen.getByLabelText(name), { target: { value } });
const connect = () => button('Сохранить и подключить');
function setup() {
	let names: string[] = [queue];
	const bind = vi.fn().mockResolvedValue({ ...printer, paired: true });
	const list = vi.fn(() => names.map((name) => ({ name, is_default: true })));
	mockIPC((cmd, args) => {
		if (cmd === 'list_printers') return list();
		if (cmd === 'thermal_bind') return bind(args);
		if (cmd === 'thermal_ports')
			return [{ name: 'GoDEX USB · № 1', target: { kind: 'usb', id: 'usb-1' } }];
		throw new Error(cmd);
	});
	const done = vi.fn();
	const save = vi.spyOn(api, 'saveLabelPrinter').mockResolvedValue(printer);
	const send = vi.spyOn(api, 'submitLabel');
	render(PrinterEdit, { profiles: [stock], printer: null, onsaved: done, oncancel: vi.fn() });
	return {
		save,
		bind,
		send,
		list,
		done,
		installed: (...next: string[]) => {
			names = next;
		}
	};
}
async function measure() {
	await input('Ширина, мм', '43');
	await input('Высота, мм', '15');
}
async function identify() {
	await input('Название принтера', printer.name);
	await input('Рабочее место', printer.station);
}

afterEach(() => {
	vi.restoreAllMocks();
	leaveDesktop();
	clearToken();
	resetSession();
});

it('единственный принтер по умолчанию требует явного выбора, после исчезновения подмена запрещена', async () => {
	const { save, bind, send, done, installed } = setup();
	expect(radio('Через драйвер')).toBeChecked();
	expect(await screen.findByRole('radio', { name: queue })).not.toBeChecked();
	await identify();
	await measure();
	await fireEvent.click(radio('203 dpi'));
	expect(connect()).toBeDisabled();
	await fireEvent.click(radio(queue));
	expect(connect()).toBeEnabled();
	expect(
		screen.queryAllByText(
			/Печать только на|Печатать можно только|Пробу можно напечатать после подключения/i
		)
	).toHaveLength(0);
	expect(screen.getAllByText(queue)).toHaveLength(1);
	const share = screen.getByRole('checkbox', { name: 'Доступен другим рабочим местам' });
	await fireEvent.click(share);
	expect(screen.getByText(/Сотрудники смогут печатать этикетки/)).toBeVisible();
	await fireEvent.click(share);
	expect(screen.queryByText(/Сотрудники смогут печатать этикетки/)).toBeNull();
	installed(other);
	await fireEvent.click(button('Обновить список'));
	expect(await screen.findByRole('radio', { name: other })).not.toBeChecked();
	expect(screen.getByText(/не найден/i)).toHaveTextContent(queue);
	expect(connect()).toBeDisabled();
	installed(queue);
	await fireEvent.click(button('Обновить список'));
	expect(await screen.findByRole('radio', { name: queue })).not.toBeChecked();
	expect(connect()).toBeDisabled();
	await fireEvent.click(radio(queue));
	expect(save).not.toHaveBeenCalled();
	await fireEvent.click(connect());
	await waitFor(() => expect(done).toHaveBeenCalled());
	expect(save).toHaveBeenCalledWith({
		id: null,
		version: 0,
		name: printer.name,
		station: printer.station,
		shared: false,
		system: true,
		emulator: false,
		profile: expect.objectContaining({
			width_mm: 43,
			height_mm: 15,
			dpi: 203,
			window_mm: 43,
			q_length: 15,
			darkness: null,
			speed: null
		})
	});
	expect(bind).toHaveBeenCalledExactlyOnceWith({
		printer: { id: 7, version: 2 },
		target: { kind: 'system', name: queue },
		token: ''
	});
	expect(send).not.toHaveBeenCalled();
});

it('перед регистрацией сверяет наличие выбранного устройства и позволяет повторить поиск после ошибки ОС', async () => {
	const { save, bind, list, installed } = setup();
	await fireEvent.click(await screen.findByRole('radio', { name: queue }));
	await identify();
	await fireEvent.click(radio('600 dpi'));
	expect(screen.getByLabelText('Ширина, мм')).toHaveValue('');
	expect(screen.getByLabelText('Высота, мм')).toHaveValue('');
	expect(connect()).toBeDisabled();
	await measure();
	expect(connect()).toBeEnabled();
	installed(other);
	await fireEvent.click(connect());
	expect(await screen.findByRole('radio', { name: other })).not.toBeChecked();
	expect(connect()).toBeDisabled();
	list.mockImplementationOnce(() => {
		throw new Error('Служба печати недоступна');
	});
	await fireEvent.click(button('Обновить список'));
	expect(await screen.findByText(/Служба печати недоступна/)).toBeVisible();
	installed();
	await fireEvent.click(button('Обновить список'));
	expect(await screen.findByText(/Установите драйвер/i)).toBeVisible();
	installed(queue);
	await fireEvent.click(button('Обновить список'));
	expect(await screen.findByRole('radio', { name: queue })).not.toBeChecked();
	expect(save).not.toHaveBeenCalled();
	expect(bind).not.toHaveBeenCalled();
});

it('после смены сотрудника между сохранением и подключением не передаёт устройство следующему', async () => {
	const { save, bind, done } = setup();
	await fireEvent.click(await screen.findByRole('radio', { name: queue }));
	await identify();
	await measure();
	await fireEvent.click(radio('300 dpi'));
	save.mockImplementationOnce(async () => {
		resetSession();
		return printer;
	});
	await fireEvent.click(connect());
	await waitFor(() => expect(save).toHaveBeenCalledTimes(1));
	expect(bind).not.toHaveBeenCalled();
	expect(done).not.toHaveBeenCalled();
});

it('прямой GoDEX требует выбора USB, при смене способа не запоминает устройство и работает на 300 dpi', async () => {
	const { bind, save } = setup();
	await fireEvent.click(await screen.findByRole('radio', { name: queue }));
	await fireEvent.click(radio('600 dpi'));
	await fireEvent.click(radio('GoDEX GE330'));
	await input('Рабочее место', printer.station);
	const usb = await screen.findByRole('radio', { name: 'GoDEX USB · № 1' });
	expect(usb).not.toBeChecked();
	expect(connect()).toBeDisabled();
	await fireEvent.click(usb);
	expect(connect()).toBeEnabled();
	await fireEvent.click(radio('По локальной сети'));
	expect(connect()).toBeDisabled();
	await input('IP-адрес принтера', '192.168.1.256');
	expect(connect()).toBeDisabled();
	await input('IP-адрес принтера', '127.0.0.1');
	expect(connect()).toBeDisabled();
	await input('IP-адрес принтера', '192.168.1.25');
	await fireEvent.click(connect());
	await waitFor(() => expect(bind).toHaveBeenCalled());
	expect(save).toHaveBeenCalledWith(
		expect.objectContaining({
			system: false,
			emulator: false,
			profile: expect.objectContaining({ dpi: 300 })
		})
	);
	expect(bind).toHaveBeenCalledWith(
		expect.objectContaining({ target: { kind: 'tcp', ip: '192.168.1.25', port: 9100 } })
	);
});

it('эмулятор работает без драйвера и подключения к оборудованию', async () => {
	const { bind, save, send } = setup();
	await fireEvent.click(radio('Эмулятор'));
	await input('Рабочее место', printer.station);
	await fireEvent.click(button('Сохранить и запустить'));
	await waitFor(() => expect(bind).toHaveBeenCalled());
	expect(save).toHaveBeenCalledWith(expect.objectContaining({ system: false, emulator: true }));
	expect(bind).toHaveBeenCalledWith(expect.objectContaining({ target: { kind: 'emulator' } }));
	expect(send).not.toHaveBeenCalled();
});

it('для драйвера профиль без команд GoDEX и без повторной настройки датчика', async () => {
	const onapply = vi.fn();
	render(Profile, { system: true, initial: stock, profiles: [stock], ondone: vi.fn(), onapply });
	for (const name of [
		'Плотность',
		'Скорость',
		'Длина в команде, мм',
		'Окно печати, мм',
		'Повторно настроить датчик зазора',
		'Режим'
	]) {
		expect(screen.queryByLabelText(name)).toBeNull();
	}
	await fireEvent.click(radio('600 dpi'));
	await input('Высота, мм', '23,5');
	await fireEvent.click(button('Применить рулон'));
	expect(onapply).toHaveBeenCalledWith(
		expect.objectContaining({ dpi: 600, height_mm: 23.5, darkness: null, speed: null }),
		false
	);
});

it('точное имя очереди доступно только при локальном управлении, проба открывает предпросмотр по кнопке', async () => {
	setToken('test-user', false, 7);
	const local = { ...printer, paired: true, online: true, status: 'Готов' };
	const queues = vi.fn().mockReturnValue([
		{ id: 7, name: queue },
		{ id: 19, name: other }
	]);
	mockIPC((cmd, args) => {
		if (cmd === 'thermal_local') return [7];
		if (cmd === 'thermal_queues') return queues(args);
		throw new Error(cmd);
	});
	vi.spyOn(api, 'labelPrinters').mockResolvedValue([local]);
	vi.spyOn(api, 'labelRolls').mockResolvedValue([]);
	vi.spyOn(api, 'labelQueue').mockResolvedValue([]);
	const station = new Station(catalog);
	const probe = vi.fn();
	try {
		await station.refresh();
		const ui = render(Printers, {
			station,
			catalog,
			manage: false,
			onprobe: probe,
			onchanged: vi.fn()
		});
		expect(screen.queryByRole('button', { name: 'Управление' })).toBeNull();
		expect(queues).not.toHaveBeenCalled();
		await ui.rerender({ manage: true });
		await fireEvent.click(button('Управление'));
		expect(await screen.findByText(queue)).toBeVisible();
		expect(screen.queryByText(other)).toBeNull();
		expect(queues).toHaveBeenCalledWith({ token: 'test-user' });
		expect(screen.getByText('Очередь доступна')).toBeVisible();
		for (const name of [
			'Прочитать настройки',
			'Подать этикетку',
			'Параметры устройства',
			'Калибровка по фото'
		]) {
			expect(screen.queryByRole('button', { name })).toBeNull();
		}
		expect(probe).not.toHaveBeenCalled();
		await fireEvent.click(button('Пробная печать'));
		expect(probe).toHaveBeenCalledWith(local);
	} finally {
		station.dispose();
	}
});

it('не создаёт вторую запись при повторном подключении после отказа драйвера', async () => {
	const bind = vi
		.fn()
		.mockRejectedValueOnce(new Error('Проверьте подключение'))
		.mockResolvedValueOnce({ ...printer, paired: true });
	const rows: LabelPrinter[] = [];
	mockIPC((cmd, args) => {
		if (cmd === 'thermal_local') return [];
		if (cmd === 'list_printers') return [{ name: queue, is_default: true }];
		if (cmd === 'thermal_bind') return bind(args);
		throw new Error(cmd);
	});
	vi.spyOn(api, 'labelPrinters').mockResolvedValue(rows);
	vi.spyOn(api, 'labelRolls').mockResolvedValue([]);
	vi.spyOn(api, 'labelQueue').mockResolvedValue([]);
	const save = vi.spyOn(api, 'saveLabelPrinter').mockImplementation(async () => {
		rows.push(printer);
		return printer;
	});
	const station = new Station(catalog);
	try {
		await station.refresh();
		render(Printers, { station, catalog, manage: true, onprobe: vi.fn(), onchanged: vi.fn() });
		await fireEvent.click(button('Добавить принтер'));
		await fireEvent.click(await screen.findByRole('radio', { name: queue }));
		await fireEvent.click(radio('300 dpi'));
		await identify();
		await measure();
		await fireEvent.click(connect());
		expect(await screen.findByText(/Проверьте подключение/)).toBeVisible();
		expect(await screen.findByRole('radio', { name: queue })).not.toBeChecked();
		expect(button('Подключить принтер')).toBeDisabled();
		await fireEvent.click(radio(queue));
		await fireEvent.click(button('Подключить принтер'));
		await waitFor(() => expect(bind).toHaveBeenCalledTimes(2));
		expect(bind.mock.calls[1]).toEqual(bind.mock.calls[0]);
		expect(save).toHaveBeenCalledTimes(1);
	} finally {
		station.dispose();
	}
});

it('пустой список объясняет, где найти драйвер для B1 Pro и как сверить ширину печати', async () => {
	const { installed } = setup();
	installed();
	await screen.findByText(/Принтеров в списке нет/);
	expect(screen.getByText(/Windows Driver \(New\)/)).toBeVisible();
	expect(screen.getByText(/48 мм/)).toBeVisible();
	expect(connect()).toBeDisabled();
});

it('в браузере сохраняет своё название и общий доступ к принтеру с драйвером без смены привязки', async () => {
	const save = vi.spyOn(api, 'saveLabelPrinter').mockResolvedValue(printer);
	render(PrinterEdit, {
		printer: { ...printer, paired: true },
		profiles: [stock],
		onsaved: vi.fn(),
		oncancel: vi.fn()
	});
	expect(screen.queryByRole('radiogroup', { name: 'Способ подключения' })).toBeNull();
	await input('Название принтера', 'Стойка');
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Доступен другим рабочим местам' }));
	await fireEvent.click(button('Сохранить принтер'));
	await waitFor(() =>
		expect(save).toHaveBeenCalledWith({
			id: 7,
			version: 2,
			name: 'Стойка',
			station: 'Приёмка',
			shared: true,
			emulator: false,
			system: true,
			profile: printer.profile
		})
	);
});

it('после восстановления проверяет применение рулона на месте и открывает пробу только после подтверждения', async () => {
	const pending = { ...printer, paired: true, online: true, pending: true };
	const ready = { ...pending, pending: false, version: 3 };
	const ticket = vi.spyOn(api, 'labelServiceTicket').mockResolvedValue('ticket');
	const service = vi.fn().mockResolvedValue({ printer: ready, configuration: null });
	mockIPC((cmd, args) => {
		if (cmd === 'thermal_queues') return [{ id: 7, name: queue }];
		if (cmd === 'thermal_service') return service(args);
		throw new Error(cmd);
	});
	const onchange = vi.fn();
	const ui = render(Service, { printer: pending, profiles: [stock], onprobe: vi.fn(), onchange });
	await screen.findByText(queue);
	expect(button('Пробная печать')).toBeDisabled();
	await fireEvent.click(button('Настроить рулон'));
	await fireEvent.click(button('Применить рулон'));
	const confirm = await screen.findByRole('button', { name: 'Применить' });
	expect(screen.queryByText(/датчик|риббон/)).toBeNull();
	expect(ticket).not.toHaveBeenCalled();
	await fireEvent.click(confirm);
	await waitFor(() => expect(onchange).toHaveBeenCalledTimes(1));
	expect(ticket).toHaveBeenCalledWith({
		printer: { id: 7, version: 2 },
		action: { kind: 'apply', profile: printer.profile, sense: false }
	});
	expect(service).toHaveBeenCalledWith({ id: 7, ticket: 'ticket' });
	await ui.rerender({ printer: ready });
	await waitFor(() => expect(button('Пробная печать')).toBeEnabled());
	await fireEvent.click(button('Настроить рулон'));
	await fireEvent.click(button('Применить рулон'));
	expect(await screen.findByText(/Параметры рулона уже сохранены/)).toBeVisible();
	expect(screen.queryByText(/Ожидающие задания будут сняты/)).toBeNull();
	expect(ticket).toHaveBeenCalledTimes(1);
	await ui.rerender({ printer: { ...ready, online: false } });
	expect(button('Пробная печать')).toBeDisabled();
	expect(screen.getByText(/не перенаправит задания/)).toBeVisible();
});

it('при неизвестном результате просит проверить очередь системы и выход этикеток до снятия паузы', async () => {
	mockIPC(() => [{ id: 7, name: queue }]);
	const inspect = vi.spyOn(api, 'confirmLabelInspection');
	render(Service, {
		printer: { ...printer, paired: true, paused: true },
		profiles: [stock],
		onprobe: vi.fn(),
		onchange: vi.fn()
	});
	await screen.findByText(queue);
	expect(screen.queryByRole('button', { name: 'Пробная печать' })).toBeNull();
	await fireEvent.click(button('Проверить ленту'));
	const modal = await screen.findByRole('alertdialog');
	expect(modal).toHaveTextContent(/очередь печати/);
	expect(modal).toHaveTextContent(/не повторится/);
	expect(inspect).not.toHaveBeenCalled();
});

it('без подтверждения местной привязки не даёт применить рулон или открыть пробу для чужого принтера', async () => {
	const queues = vi
		.fn()
		.mockRejectedValueOnce(new Error('Нет доступа к настройке принтеров'))
		.mockResolvedValueOnce([{ id: 19, name: other }])
		.mockResolvedValueOnce([{ id: 7, name: queue }]);
	mockIPC(() => queues());
	render(Service, {
		printer: { ...printer, paired: true, online: true },
		profiles: [stock],
		onprobe: vi.fn(),
		onchange: vi.fn()
	});
	await screen.findByText(/Нет доступа к настройке/);
	expect(button('Пробная печать')).toBeDisabled();
	expect(button('Настроить рулон')).toBeDisabled();
	await fireEvent.click(button('Повторить проверку'));
	await screen.findByText(/Привязка не найдена/);
	expect(screen.queryByText(other)).toBeNull();
	expect(button('Пробная печать')).toBeDisabled();
	expect(button('Настроить рулон')).toBeDisabled();
	await fireEvent.click(button('Повторить проверку'));
	await screen.findByText(queue);
	expect(button('Настроить рулон')).toBeEnabled();
	expect(button('Пробная печать')).toBeEnabled();
});

it('новое подключение не оставляет на экране выбор устройства для предыдущей записи', async () => {
	mockIPC((cmd) => (cmd === 'list_printers' ? [{ name: queue, is_default: true }] : []));
	vi.spyOn(api, 'labelPrinters').mockResolvedValue([printer]);
	vi.spyOn(api, 'labelRolls').mockResolvedValue([]);
	vi.spyOn(api, 'labelQueue').mockResolvedValue([]);
	const station = new Station(catalog);
	try {
		await station.refresh();
		render(Printers, { station, catalog, manage: true, onprobe: vi.fn(), onchanged: vi.fn() });
		await fireEvent.click(button('Управление'));
		await fireEvent.click(await screen.findByRole('radio', { name: queue }));
		expect(button('Подключить принтер')).toBeEnabled();
		await fireEvent.click(button('Добавить принтер'));
		expect(screen.queryByRole('button', { name: 'Подключить принтер' })).toBeNull();
		expect(await screen.findByRole('radio', { name: queue })).not.toBeChecked();
		expect(connect()).toBeDisabled();
	} finally {
		station.dispose();
	}
});
