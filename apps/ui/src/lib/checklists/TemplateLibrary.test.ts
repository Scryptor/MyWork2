import { render, screen, within, fireEvent, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import type { ChecklistDevice } from '$api/ChecklistDevice';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import type { ChecklistTemplates } from '$api/ChecklistTemplates';
import type { ChecklistTemplateUsage } from '$api/ChecklistTemplateUsage';
import { ApiError } from '#lib/api/client.js';
import { loadTemplates, loadTemplateUsage, saveTemplates } from '#lib/api/checklists.js';
import { builtins } from './catalog.js';
import { combineTemplates } from './suggestions.js';
import TemplateLibrary from './TemplateLibrary.svelte';

const can = vi.hoisted(() => vi.fn());
const beforeNavigate = vi.hoisted(() => vi.fn());
vi.mock('$app/navigation', () => ({ beforeNavigate }));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can } }));
vi.mock('#lib/api/orders.js', () => ({ orderValues: vi.fn(async () => []) }));
vi.mock('#lib/api/catalogs.js', () => ({
	listDictionary: vi.fn(async () => []),
	dictionaryUsage: vi.fn()
}));
vi.mock('#lib/api/checklists.js', () => ({
	loadTemplates: vi.fn(),
	saveTemplates: vi.fn(),
	loadTemplateUsage: vi.fn()
}));

const original: ChecklistTemplate = { id: 'a', name: 'Киоск', items: [builtins[0]!.items[0]!] };
const other = { ...original, id: 'b', name: 'Браслет' };
const conflict = new ApiError(409, 'conflict', 'Версия изменилась', null);
function show(
	settings = true,
	current: ChecklistTemplate = original,
	device?: ChecklistDevice,
	stored: ChecklistTemplate[] = [original],
	usage?: ChecklistTemplateUsage[]
) {
	const onchange = vi.fn<(v: ChecklistTemplates) => void>();
	const onselect = vi.fn<(v: ChecklistTemplate, mode?: 'local' | 'published') => void>();
	render(
		TemplateLibrary,
		{
			settings,
			device,
			usage,
			library: { templates: stored, version: 1 },
			current,
			templates: combineTemplates(stored),
			onchange,
			onselect,
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	return { onchange, onselect };
}

beforeEach(() => {
	vi.resetAllMocks();
	can.mockReturnValue(true);
	Element.prototype.scrollIntoView ??= () => {};
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	vi.mocked(saveTemplates).mockImplementation(async (data) => ({
		...data,
		version: data.version + 1
	}));
});

async function rename() {
	const calls = show();
	await fireEvent.click(await screen.findByLabelText('Редактировать Киоск'));
	await fireEvent.input(await screen.findByLabelText('Название шаблона'), {
		target: { value: 'Киоск новый' }
	});
	return calls;
}
const submit = async () =>
	fireEvent.click(await screen.findByRole('button', { name: 'Сохранить шаблон' }));

it('переход назад с несохранёнными правками запрашивает подтверждение', async () => {
	show();
	await fireEvent.click(await screen.findByLabelText('Редактировать Киоск'));
	const name = await screen.findByLabelText('Название шаблона');
	const cancel = vi.fn();
	function back() {
		for (const [guard] of beforeNavigate.mock.calls) {
			guard({
				cancel,
				type: 'popstate',
				delta: -1,
				willUnload: false,
				to: { url: new URL('/settings', location.origin) }
			});
		}
	}
	back();
	expect(cancel).not.toHaveBeenCalled();
	await fireEvent.input(name, { target: { value: 'Киоск новый' } });
	back();
	expect(cancel).toHaveBeenCalledOnce();
	expect(
		await screen.findByRole('alertdialog', { name: 'Закрыть редактор шаблона?' })
	).toBeVisible();
	expect(name).toHaveValue('Киоск новый');
});

it('в настройках подтверждение крестика появляется поверх редактора и даёт отменить закрытие', async () => {
	await rename();
	const editor = screen.getByRole('dialog', { name: 'Шаблон мастерской' });
	async function close(action: string) {
		await fireEvent.click(within(editor).getByRole('button', { name: 'Закрыть' }));
		const confirm = await screen.findByRole('alertdialog');
		// У окон одинаковый z-index. Верхним оказывается последнее окно в документе.
		expect(editor.compareDocumentPosition(confirm) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
		await fireEvent.click(within(confirm).getByRole('button', { name: action }));
	}
	await close('Отмена');
	expect(screen.getByLabelText('Название шаблона')).toHaveValue('Киоск новый');
	await close('Не сохранять');
	expect(editor).not.toBeInTheDocument();
	expect(saveTemplates).not.toHaveBeenCalled();
});

it('обозначает текущий шаблон и считает результаты фильтра', async () => {
	show(false);
	expect(await screen.findByLabelText('Применить шаблон Киоск')).toHaveAttribute(
		'aria-current',
		'true'
	);
	await fireEvent.input(screen.getByLabelText('Найти шаблон'), { target: { value: 'КИОСК' } });
	expect(screen.getByText('1 из 12')).toBeInTheDocument();
	expect(screen.queryByLabelText('Применить шаблон Ноутбук')).toBeNull();
});

it('при конфликте другой формы сохраняет обе правки и использует свежую версию', async () => {
	const { onchange, onselect } = await rename();
	vi.mocked(saveTemplates).mockRejectedValueOnce(conflict);
	vi.mocked(loadTemplates).mockResolvedValueOnce({ templates: [original, other], version: 2 });
	await submit();
	await waitFor(() => expect(onchange).toHaveBeenCalled());
	expect(onselect).not.toHaveBeenCalled();
	expect(onchange).toHaveBeenLastCalledWith({
		version: 3,
		templates: expect.arrayContaining([other, { ...original, name: 'Киоск новый' }])
	});
	expect(saveTemplates).toHaveBeenLastCalledWith({
		version: 2,
		templates: expect.arrayContaining([other, { ...original, name: 'Киоск новый' }])
	});
});

it('при одновременной правке одной формы предлагает отдельную копию и сохраняет чужую версию', async () => {
	const { onselect, onchange } = await rename();
	const remote = { ...original, name: 'Вторая смена' };
	vi.mocked(saveTemplates).mockRejectedValueOnce(conflict);
	vi.mocked(loadTemplates).mockResolvedValueOnce({ templates: [remote], version: 2 });
	await submit();
	const copy = await screen.findByRole('button', { name: 'Сохранить копию' });
	expect(screen.getByLabelText('Название шаблона')).toHaveValue('Киоск новый');
	expect(onselect).not.toHaveBeenCalled();
	await fireEvent.click(copy);
	await waitFor(() => expect(onchange).toHaveBeenCalledTimes(2));
	const value = onchange.mock.calls[1]![0].templates[1]!;
	expect(value.id).not.toBe('a');
	expect(value.name).toContain('Киоск новый');
	expect(saveTemplates).toHaveBeenLastCalledWith({ version: 2, templates: [remote, value] });
});

it('повтор после обрыва связи не теряет черновик и не дублирует запись', async () => {
	const { onselect, onchange } = await rename();
	vi.mocked(saveTemplates).mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
	await submit();
	expect(await screen.findByRole('alert')).toHaveTextContent('Нет связи');
	expect(screen.getByLabelText('Название шаблона')).toHaveValue('Киоск новый');
	await submit();
	await waitFor(() => expect(onchange).toHaveBeenCalled());
	expect(onselect).not.toHaveBeenCalled();
	expect(vi.mocked(saveTemplates).mock.calls[0]).toEqual(vi.mocked(saveTemplates).mock.calls[1]);
});

it('не удаляет заново изменённую форму и отменяет подтверждение без записи', async () => {
	const { onchange } = show();
	await fireEvent.click(await screen.findByLabelText('Удалить Киоск'));
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Отмена' })
	);
	expect(saveTemplates).not.toHaveBeenCalled();
	await fireEvent.click(await screen.findByLabelText('Удалить Киоск'));
	const latest = { version: 2, templates: [{ ...original, name: 'Правка мастера' }] };
	vi.mocked(saveTemplates).mockRejectedValueOnce(conflict);
	vi.mocked(loadTemplates).mockResolvedValueOnce(latest);
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Удалить' })
	);
	expect(await screen.findByRole('alert')).toHaveTextContent(/измен/);
	expect(onchange).toHaveBeenCalledWith(latest);
	expect(saveTemplates).toHaveBeenCalledTimes(1);
});

const device: ChecklistDevice = { device_type: 'Ноутбук', brand: 'Орион', model: 'Серия 3' };
const linked: ChecklistTemplate = { ...original, device };
const click = async (name: string) => fireEvent.click(await screen.findByRole('button', { name }));

it('кнопка «Отмена» после изменения состава запрашивает подтверждение и игнорирует Ctrl+Enter', async () => {
	show();
	await click('Редактировать Киоск');
	await click('Добавить HDMI');
	await click('Отмена');
	const confirm = await screen.findByRole('alertdialog');
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(saveTemplates).not.toHaveBeenCalled();
	expect(confirm).toBeVisible();
	await fireEvent.click(within(confirm).getByRole('button', { name: 'Отмена' }));
	expect(await screen.findByLabelText('Убрать HDMI')).toBeVisible();
	await click('Отмена');
	await click('Не сохранять');
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(saveTemplates).not.toHaveBeenCalled();
});

it.each(['Отмена', 'Закрыть', 'Escape'])(
	'закрывает редактор без вопроса, если ничего не меняли или вернули как было (%s)',
	async (action) => {
		show();
		await click('Редактировать Киоск');
		const name = await screen.findByLabelText('Название шаблона');
		await fireEvent.input(name, { target: { value: 'На время' } });
		await fireEvent.input(name, { target: { value: 'Киоск' } });
		await fireEvent.input(screen.getByLabelText('Найти проверку'), { target: { value: 'HDMI' } });
		if (action === 'Escape') await userEvent.keyboard('{Escape}');
		else await click(action);
		expect(screen.queryByRole('alertdialog')).toBeNull();
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(saveTemplates).not.toHaveBeenCalled();
	}
);

it('защищает и незавершённое заполнение модели', async () => {
	show();
	await click('Редактировать Киоск');
	await fireEvent.click(await screen.findByRole('checkbox', { name: 'Предлагать для модели' }));
	await fireEvent.input(screen.getByRole('combobox', { name: /Бренд/ }), {
		target: { value: 'Орион' }
	});
	await click('Отмена');
	expect(await screen.findByRole('alertdialog')).toBeVisible();
});

const standard = builtins.find((t) => t.id === 'universal')!;
const override = { ...standard, name: 'Краткая форма', items: standard.items.slice(1) };
async function restoreFromEditor() {
	await click('Восстановить стандартный');
	const confirm = await screen.findByRole('alertdialog');
	const editor = screen.getByLabelText('Название шаблона');
	expect(editor.compareDocumentPosition(confirm) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(saveTemplates).not.toHaveBeenCalled();
	expect(confirm).toBeVisible();
	await fireEvent.click(within(confirm).getByRole('button', { name: 'Восстановить' }));
	expect(screen.getByLabelText('Название шаблона')).toHaveValue(standard.name);
	expect(saveTemplates).not.toHaveBeenCalled();
}

it('нажатие «Сохранить» без изменений встроенного шаблона закрывает редактор без записи копии', async () => {
	show();
	await click('Редактировать Универсальный');
	await submit();
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(saveTemplates).not.toHaveBeenCalled();
});

it('восстановление из редактора убирает только изменённый вариант и сохраняет параллельную правку другого шаблона', async () => {
	const { onchange } = show(true, original, undefined, [original, override]);
	await click('Редактировать Краткая форма');
	await restoreFromEditor();
	vi.mocked(saveTemplates).mockRejectedValueOnce(conflict);
	vi.mocked(loadTemplates).mockResolvedValueOnce({
		version: 2,
		templates: [original, override, other]
	});
	await submit();
	await waitFor(() =>
		expect(onchange).toHaveBeenLastCalledWith({ version: 3, templates: [original, other] })
	);
	expect(saveTemplates).toHaveBeenLastCalledWith({ version: 2, templates: [original, other] });
});

it('при восстановлении не затирает чужую правку того же шаблона даже после повторного нажатия «Сохранить»', async () => {
	const { onchange } = show(true, original, undefined, [override]);
	await click('Редактировать Краткая форма');
	await restoreFromEditor();
	const latest = { version: 2, templates: [{ ...override, name: 'Работа коллеги' }] };
	vi.mocked(saveTemplates).mockImplementation(async (v) => {
		if (v.version === 1) throw conflict;
		return { ...v, version: v.version + 1 };
	});
	vi.mocked(loadTemplates).mockResolvedValue(latest);
	await submit();
	expect(await screen.findByRole('alert')).toHaveTextContent(/измен/);
	await submit();
	expect(onchange).toHaveBeenLastCalledWith(latest);
	expect(saveTemplates).not.toHaveBeenCalledWith({ version: 2, templates: [] });
});

it('отмена разового изменения возвращает к списку, восстановление только в заказе не трогает библиотеку', async () => {
	const { onselect } = show(false, override, undefined, [override]);
	await click('Изменить только в заказе');
	await click('Отмена');
	await click('Изменить только в заказе');
	await restoreFromEditor();
	await click('Отмена');
	const confirm = await screen.findByRole('alertdialog');
	await fireEvent.click(within(confirm).getByRole('button', { name: 'Отмена' }));
	await click('Применить к заказу');
	expect(onselect).toHaveBeenCalledWith(standard, 'local');
	expect(saveTemplates).not.toHaveBeenCalled();
});

it('предлагает готовые шаблоны для модели первым разделом, ищет по бренду и модели', async () => {
	show(false, original, device, [other, linked]);
	expect(await screen.findByRole('heading', { name: 'Для Орион Серия 3' })).toBeVisible();
	expect(screen.getAllByLabelText(/^Применить шаблон /)[0]).toHaveAccessibleName(
		'Применить шаблон Киоск'
	);
	expect(screen.queryByLabelText('Редактировать Киоск')).toBeNull();
	expect(screen.queryByRole('button', { name: 'Новый шаблон' })).toBeNull();
	await fireEvent.input(screen.getByLabelText('Найти шаблон'), {
		target: { value: 'сеРИя оРИОН' }
	});
	expect(screen.getByText('1 из 13')).toBeVisible();
	expect(screen.getByLabelText('Применить шаблон Киоск')).toBeVisible();
});

it('делает отдельный шаблон с текущими разъёмами и привязкой к модели заказа', async () => {
	const items = [{ key: 'usb-a-left-1', icon: 'usb-a', label: 'USB-A · слева', group: 'Разъёмы' }];
	const { onselect } = show(false, { ...original, items }, device);
	await click('Сохранить как шаблон');
	expect(screen.getByLabelText('Название шаблона')).toHaveValue('Ноутбук Орион Серия 3');
	expect(screen.getByRole('checkbox', { name: 'Предлагать для Орион Серия 3' })).toBeChecked();
	await submit();
	await waitFor(() => expect(onselect).toHaveBeenCalled());
	const value = onselect.mock.calls[0]![0];
	expect(value.id).not.toBe(original.id);
	expect(value).toMatchObject({ name: 'Ноутбук Орион Серия 3', items, device });
	expect(saveTemplates).toHaveBeenCalledWith({ version: 1, templates: [original, value] });
});

it('не связывает копию с другой моделью и позволяет отключить предложение', async () => {
	const { onselect } = show(false, { ...linked, device: { ...device, brand: 'Иная' } }, device);
	await click('Сохранить как шаблон');
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Предлагать для Орион Серия 3' }));
	await submit();
	await waitFor(() => expect(onselect).toHaveBeenCalled());
	expect(onselect.mock.calls[0]![0].device).toBeUndefined();
});

it('сохраняет локальную привязку без права менять общие шаблоны', async () => {
	can.mockReturnValue(false);
	const { onselect } = show(false, linked, { ...device, model: 'Новая' });
	await screen.findByLabelText('Найти шаблон');
	expect(screen.queryByRole('button', { name: 'Сохранить как шаблон' })).toBeNull();
	await click('Изменить только в заказе');
	expect(screen.queryByRole('checkbox', { name: /Предлагать/ })).toBeNull();
	await click('Применить к заказу');
	expect(onselect).toHaveBeenCalledWith(linked, 'local');
	expect(saveTemplates).not.toHaveBeenCalled();
});

it('открывает список в настройках без диалога, даёт просмотреть состав без прав записи', async () => {
	can.mockReturnValue(false);
	show(true, original, undefined, [linked]);
	expect(screen.queryByRole('dialog')).toBeNull();
	expect(
		screen.queryByRole('button', {
			name: /Изменить только|Сохранить как|Новый шаблон|Копировать|Удалить|Редактировать/
		})
	).toBeNull();
	await click('Посмотреть Киоск');
	const view = within(await screen.findByRole('dialog'));
	expect(view.getByText(original.items[0]!.label)).toBeVisible();
	expect(view.queryByRole('button', { name: 'Сохранить шаблон' })).toBeNull();
});

it('копирование из настроек не назначает второй шаблон для той же модели без явного выбора', async () => {
	show(true, original, undefined, [linked]);
	await click('Копировать Киоск');
	expect(await screen.findByRole('checkbox', { name: 'Предлагать для модели' })).not.toBeChecked();
	await submit();
	await waitFor(() => expect(saveTemplates).toHaveBeenCalled());
	expect(vi.mocked(saveTemplates).mock.calls[0]![0].templates[1]!.device).toBeUndefined();
});

it('не меняет порядок при сохранении ранее созданного шаблона', async () => {
	show(true, original, undefined, [original, other]);
	await click('Редактировать Киоск');
	await submit();
	expect(saveTemplates).toHaveBeenCalledWith({ version: 1, templates: [original, other] });
});

it('при лимите мастерской позволяет менять сохранённые шаблоны, а встроенные открывает для просмотра', async () => {
	const stored = Array.from({ length: 64 }, (_, i) => ({
		...original,
		id: 'saved' + i,
		name: 'Тест ' + i
	}));
	show(true, original, undefined, stored);
	expect(screen.getByRole('button', { name: 'Новый шаблон' })).toBeDisabled();
	expect(screen.getByLabelText('Копировать Тест 0')).toBeDisabled();
	expect(screen.getByLabelText('Редактировать Тест 0')).toBeEnabled();
	expect(screen.getByLabelText('Посмотреть Телефон')).toBeEnabled();
	expect(screen.getByRole('status')).toHaveTextContent('64');
});

it('при неполных данных о модели сохраняет выбранный состав как универсальный', async () => {
	const { onselect } = show(false, linked);
	await click('Сохранить как шаблон');
	expect(screen.getByLabelText('Название шаблона')).toHaveValue('Киоск');
	expect(screen.queryByRole('checkbox', { name: /Предлагать/ })).toBeNull();
	await submit();
	await waitFor(() => expect(onselect).toHaveBeenCalled());
	expect(onselect.mock.calls[0]![0].device).toBeUndefined();
});

it('показывает назначения до истории и число применений, находит вторую модель', async () => {
	const shared = { ...linked, other_devices: [{ ...device, brand: 'Lenovo', model: 'X550' }] };
	show(
		false,
		original,
		shared.other_devices[0],
		[other, shared],
		[
			{ id: 'b', count: 7 },
			{ id: 'a', count: 2 }
		]
	);
	const choices = await screen.findAllByLabelText(/^Применить шаблон /);
	expect(choices[0]).toHaveAccessibleName('Применить шаблон Киоск');
	expect(choices[0]).toHaveTextContent(/Назначен.*2 раза/);
	expect(choices[0]).toHaveTextContent('Lenovo X550');
	expect(choices[1]).toHaveAccessibleName('Применить шаблон Браслет');
	expect(choices[1]).toHaveTextContent(/применяли 7 раз/i);
	await fireEvent.input(screen.getByLabelText('Найти шаблон'), {
		target: { value: 'x550 lenovo' }
	});
	expect(screen.getByText('1 из 13')).toBeVisible();
	expect(screen.getByLabelText('Применить шаблон Киоск')).toBeVisible();
	await fireEvent.input(screen.getByLabelText('Найти шаблон'), {
		target: { value: 'x550 Орион' }
	});
	expect(screen.getByText('0 из 13')).toBeVisible();
});

it('явная копия в настройках сохраняет силуэт и точку, даёт гнезду собственный ключ', async () => {
	const item = {
		key: 'port',
		icon: 'hdmi',
		group: 'Разъёмы',
		label: 'HDMI · слева',
		position: { side: 'left' as const, offset: 222 }
	};
	const source = { ...linked, outline: 'desktop' as const, items: [item] };
	const { onchange } = show(true, original, undefined, [source]);
	await click('Копировать Киоск');
	await submit();
	await waitFor(() => expect(onchange).toHaveBeenCalled());
	const copy = onchange.mock.calls[0]![0].templates[1]!;
	expect(copy.outline).toBe('desktop');
	expect(copy.items[0]).toMatchObject({ position: item.position, label: item.label });
	expect(copy.items[0]!.key).not.toBe(item.key);
	expect(copy.device).toBeUndefined();
});

it('сохранение состава заказа сохраняет точки и силуэт, не меняет связь гнезда с ответом', async () => {
	const item = {
		key: 'port',
		icon: 'hdmi',
		group: 'Разъёмы',
		label: 'HDMI · слева',
		position: { side: 'left' as const, offset: 123 }
	};
	const { onselect } = show(false, { ...original, items: [item], outline: 'tablet' }, device);
	await click('Сохранить как шаблон');
	await submit();
	await waitFor(() => expect(onselect).toHaveBeenCalled());
	expect(onselect).toHaveBeenCalledWith(
		expect.objectContaining({ outline: 'tablet', items: [item], device }),
		'published'
	);
});

it('в настройках запрашивает частоту только после выбора модели и не подменяет ответ запоздалым', async () => {
	const second = { ...device, model: 'X560' };
	const first = Promise.withResolvers<ChecklistTemplateUsage[]>();
	vi.mocked(loadTemplateUsage)
		.mockReturnValueOnce(first.promise)
		.mockResolvedValueOnce([{ id: 'a', count: 11 }]);
	show(true, original, undefined, [
		{ ...linked, other_devices: [second] },
		{ ...other, device: { ...second, brand: 'ОРИОН' } }
	]);
	expect(loadTemplateUsage).not.toHaveBeenCalled();
	const select = screen.queryByRole('combobox', { name: 'Применения по модели' });
	expect(select).toBeVisible();
	const choose = async (label: string) => {
		select!.focus();
		await userEvent.keyboard('{Enter}');
		const options = await screen.findAllByRole('option', { hidden: true });
		expect(options).toHaveLength(3);
		await userEvent.click(options.find((o) => o.textContent?.includes(label))!);
	};
	await choose('Серия 3');
	await choose('X560');
	expect(loadTemplateUsage).toHaveBeenLastCalledWith(second);
	const card = () => screen.getByLabelText('Редактировать Киоск');
	await waitFor(() => expect(card()).toHaveTextContent(/применяли 11 раз/i));
	first.resolve([{ id: 'a', count: 1 }]);
	await first.promise;
	await tick();
	expect(card()).toHaveTextContent(/применяли 11 раз/i);
	await choose('Все модели');
	expect(card()).not.toHaveTextContent(/применяли/i);
	expect(loadTemplateUsage).toHaveBeenCalledTimes(2);
});

it('при копировании встроенного шаблона сохраняет его силуэт под новым идентификатором', async () => {
	const { onchange } = show();
	await click('Копировать Ноутбук');
	await submit();
	await waitFor(() => expect(onchange).toHaveBeenCalled());
	const copy = onchange.mock.calls[0]![0].templates[1]!;
	expect(copy.id).toBeTruthy();
	expect(builtins.map((t) => t.id)).not.toContain(copy.id);
	expect(copy.outline).toBe('laptop');
	const usb = copy.items.find((i) => i.icon === 'usb-c');
	expect(usb?.key).toBeTruthy();
	expect(usb!.key).not.toBe('usb-c');
});
