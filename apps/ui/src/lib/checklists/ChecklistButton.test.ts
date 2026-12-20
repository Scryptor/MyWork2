import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import type { Checklist } from '$api/Checklist';
import type { ChecklistTemplateUsage } from '$api/ChecklistTemplateUsage';
import { loadTemplates, loadTemplateUsage, saveTemplates } from '#lib/api/checklists.js';
import { createDraftMedia } from '#lib/orders/photos.svelte.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { isMac } from '#lib/design/hotkeys.svelte.js';
import { layers } from '#lib/design/layers.svelte.js';
import ChecklistButton from './ChecklistButton.svelte';
import ChecklistWizard from './ChecklistWizard.svelte';
import { blank, mark, ChecklistConflict } from './inspection.js';
import { builtins } from './catalog.js';

const beforeNavigate = vi.hoisted(() => vi.fn());
vi.mock('$app/navigation', () => ({ beforeNavigate }));
vi.mock('#lib/api/checklists.js', () => ({
	loadTemplates: vi.fn(),
	loadTemplateUsage: vi.fn(),
	saveTemplates: vi.fn()
}));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => true } }));

beforeEach(() => {
	vi.resetAllMocks();
	vi.mocked(loadTemplates).mockResolvedValue({ version: 0, templates: [] });
	vi.mocked(loadTemplateUsage).mockResolvedValue([]);
	Element.prototype.scrollIntoView ??= () => {};
});

const port = { key: 'one', label: 'USB-C', icon: 'usb-c', group: 'Разъёмы' };
const basePort = { id: 'my', name: 'Проверка портов', items: [port] };
const mediaForTest = () =>
	createDraftMedia('draft', {
		list: async () => [],
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
const click = async (name: string | RegExp) =>
	fireEvent.click(await screen.findByRole('button', { name }));
const model = { device: 'Ноутбук', brand: 'Lenovo', model: 'X550' };
function show(draft?: Checklist) {
	const ondraft = vi.fn();
	render(
		ChecklistButton,
		{ media: mediaForTest(), ...model, draft, ondraft },
		{ wrapper: Tooltip.Provider }
	);
	return ondraft;
}

it('переход со страницы с несохранённым осмотром удерживается', async () => {
	show(blank(basePort));
	await click('Чек-лист');
	const result = await screen.findByRole('button', { name: 'Исправно' });
	const cancel = vi.fn();
	async function back(path: string, willUnload = false) {
		for (const [guard] of beforeNavigate.mock.calls) {
			guard({
				cancel,
				type: 'popstate',
				delta: -1,
				willUnload,
				to: { url: new URL(path, location.origin) }
			});
		}
		await tick();
	}
	await back('/orders');
	expect(cancel).not.toHaveBeenCalled();
	await fireEvent.click(result);
	await back('/login');
	expect(cancel).not.toHaveBeenCalled();
	await back('/orders', true);
	expect(cancel).toHaveBeenCalledOnce();
	expect(screen.queryByRole('alertdialog')).toBeNull();
	await back('/orders');
	expect(cancel).toHaveBeenCalledTimes(2);
	expect(
		await screen.findByRole('alertdialog', { name: 'Оставить изменения без сохранения?' })
	).toBeVisible();
});

it('только при открытии подбирает форму по истории модели и даёт одно объяснение', async () => {
	vi.mocked(loadTemplateUsage).mockResolvedValue([{ id: 'my', count: 4 }]);
	vi.mocked(loadTemplates).mockResolvedValue({ version: 1, templates: [basePort] });
	show();
	expect(loadTemplateUsage).not.toHaveBeenCalled();
	expect(loadTemplates).not.toHaveBeenCalled();
	await click('Чек-лист');
	expect(loadTemplateUsage).toHaveBeenCalledWith({
		device_type: 'Ноутбук',
		brand: 'Lenovo',
		model: 'X550'
	});
	expect(await screen.findByText('Проверка портов')).toBeVisible();
	expect(screen.getByText('Для Lenovo X550 применяли 4 раза')).toBeVisible();
	expect(screen.getByRole('button', { name: 'Дефект' })).toHaveAttribute('aria-pressed', 'false');
});

it('поздняя рекомендация не вытесняет набранное примечание в общей форме', async () => {
	const usage = Promise.withResolvers<ChecklistTemplateUsage[]>();
	vi.mocked(loadTemplateUsage).mockReturnValue(usage.promise);
	const ondraft = show();
	await click('Чек-лист');
	await click('Итоги');
	await fireEvent.input(screen.getByLabelText('Комментарий для клиента'), {
		target: { value: 'Поверхностный осмотр' }
	});
	usage.resolve([{ id: 'phone', count: 1 }]);
	await tick();
	expect(loadTemplateUsage).toHaveBeenCalledOnce();
	expect(screen.getByText('Ноутбук')).toBeVisible();
	await click('Сохранить');
	expect(ondraft.mock.calls[0]![0]).toMatchObject({
		note: 'Поверхностный осмотр',
		results: [],
		template: { id: 'laptop' }
	});
});

it('поздний ответ оставляет выбранную вручную форму и доступен в библиотеке', async () => {
	const usage = Promise.withResolvers<ChecklistTemplateUsage[]>();
	vi.mocked(loadTemplateUsage).mockReturnValue(usage.promise);
	show();
	await click('Чек-лист');
	await click('Шаблоны');
	await click('Применить шаблон Универсальный');
	usage.resolve([{ id: 'phone', count: 2 }]);
	await tick();
	expect(screen.getByText('Универсальный')).toBeVisible();
	await click('Шаблоны');
	expect(screen.getByText(/Применяли 2 раза/)).toBeVisible();
	expect(loadTemplateUsage).toHaveBeenCalledOnce();
});

it('в черновике загружает историю только для открытой библиотеки и не подменяет текущий состав', async () => {
	vi.mocked(loadTemplateUsage).mockResolvedValue([{ id: 'phone', count: 3 }]);
	show(mark(blank(basePort), 'one', 'defect', 'Люфт'));
	await click('Чек-лист');
	expect(screen.getByRole('textbox')).toHaveValue('Люфт');
	expect(loadTemplateUsage).not.toHaveBeenCalled();
	await click('Шаблоны');
	const library = screen.getByRole('dialog', { name: /Шаблоны чек-листов/ });
	expect(await within(library).findByText(/Применяли 3 раза/)).toBeVisible();
	await fireEvent.click(within(library).getByRole('button', { name: 'Закрыть' }));
	expect(screen.getByRole('textbox')).toHaveValue('Люфт');
	expect(screen.getByText('Проверка портов')).toBeVisible();
});

it('при отказе истории можно работать с общей формой, пустое сохранение не создаёт черновик', async () => {
	vi.mocked(loadTemplateUsage).mockRejectedValue(new Error('Ошибка истории'));
	const ondraft = show();
	await click('Чек-лист');
	expect(await screen.findByText('Ноутбук')).toBeVisible();
	await click('Сохранить');
	expect(ondraft).not.toHaveBeenCalled();
	await click('Итоги');
	await fireEvent.input(screen.getByLabelText('Комментарий для клиента'), {
		target: { value: 'По просьбе клиента' }
	});
	await click('Сохранить');
	expect(ondraft.mock.calls[0]![0].note).toBe('По просьбе клиента');
});

it('не записывает новую пустую выдачу даже через сочетание клавиш', async () => {
	const onsave = vi.fn();
	render(
		ChecklistWizard,
		{
			order: order(11, { checklist: blank(basePort) }),
			media: mediaForTest(),
			deviceType: 'Ноутбук',
			brand: 'Lenovo',
			model: 'X550',
			readonly: false,
			onsave,
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	await click('Выдача');
	expect(await screen.findByRole('group', { name: 'USB-C' })).toBeVisible();
	await fireEvent.keyDown(window, { key: 'Enter', metaKey: isMac(), ctrlKey: !isMac() });
	expect(onsave).not.toHaveBeenCalled();
	expect(loadTemplateUsage).not.toHaveBeenCalled();
});

it('при уточнении расположения из черновика сохраняет ключ, силуэт, ответ, фокус и предупреждение о смене модели', async () => {
	const draft = mark(blank(basePort), 'one', 'defect', 'Люфт');
	const ondraft = vi.fn();
	render(
		ChecklistButton,
		{
			...model,
			draft,
			media: mediaForTest(),
			ondraft,
			templateChange: { source: basePort, enabled: false, deviceChanged: true }
		},
		{ wrapper: Tooltip.Provider }
	);
	await click('Чек-лист');
	await click('Расположение — USB-C');
	await click('Добавить слева');
	await click('Применить');
	const row = screen.getByRole('group', { name: 'USB-C · слева' });
	expect(row.contains(document.activeElement)).toBe(true);
	expect(within(row).getByRole('textbox')).toHaveValue('Люфт');
	expect(screen.getByText(/Устройство изменилось/)).toBeVisible();
	expect(screen.getByRole('checkbox')).not.toBeChecked();
	await click('Сохранить');
	expect(loadTemplateUsage).not.toHaveBeenCalled();
	const [result, change] = ondraft.mock.calls[0]!;
	expect(result.template).toMatchObject({
		outline: 'laptop',
		items: [{ key: 'one', position: { side: 'left' } }]
	});
	expect(change).toMatchObject({ enabled: false, deviceChanged: true });
});

it('удаление проверенного гнезда требует подтверждения с названием, статусом и пояснением', async () => {
	const draft = mark(blank(basePort), 'one', 'defect', 'Люфт');
	show(draft);
	await click('Чек-лист');
	await click('Расположение — USB-C');
	await click('Добавить слева');
	await click('Добавить слева');
	await click('Применить');
	const dialog = await screen.findByRole('alertdialog');
	expect(dialog).toHaveTextContent('USB-C');
	expect(dialog).toHaveTextContent('Дефект');
	expect(dialog).toHaveTextContent('Люфт');
	await fireEvent.click(within(dialog).getByRole('button', { name: 'Отмена' }));
	const positions = screen.getByRole('dialog', { name: 'Расположение разъёмов' });
	const ports = within(positions).getByRole('list', { name: 'Разъёмы в чек-листе' });
	expect(within(ports).getAllByRole('button', { name: /USB-C · слева [12]/ })).toHaveLength(2);
	await click('Применить');
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Изменить' })
	);
	expect(screen.queryByRole('dialog', { name: 'Расположение разъёмов' })).toBeNull();
	expect(screen.queryByDisplayValue('Люфт')).toBeNull();
	expect(screen.getByRole('group', { name: 'USB-C · слева 1' })).toHaveFocus();
});

it('отмена сброса отметок сохраняет изменение состава только в заказе', async () => {
	show(
		mark(
			blank({ ...basePort, items: [port, { ...port, key: 'two', label: 'HDMI', icon: 'hdmi' }] }),
			'one',
			'ok',
			'Тест'
		)
	);
	await click('Чек-лист');
	await click('Шаблоны');
	await click('Изменить только в заказе');
	await click('Убрать USB-C');
	await click('Применить к заказу');
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Отмена' })
	);
	expect(screen.getByRole('button', { name: 'Убрать HDMI' })).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Убрать USB-C' })).toBeNull();
	await click('Применить к заказу');
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Заменить' })
	);
	expect(screen.getByRole('group', { name: 'HDMI' })).toBeVisible();
});

it.each([
	{ present: true, slow: true },
	{ present: true, slow: false },
	{ present: false, slow: false }
])('конфликт при удалении чек-листа %j', async ({ present, slow }) => {
	const checklist = mark(blank(basePort), 'one', 'ok');
	const current = order(7, {
		version: 3,
		checklist: present ? mark(checklist, 'one', 'defect', 'Люфт') : null
	});
	const pending = Promise.withResolvers<void>();
	const conflict = new ChecklistConflict(current);
	const onsave = vi.fn();
	if (slow) onsave.mockReturnValueOnce(pending.promise);
	else onsave.mockRejectedValueOnce(conflict);
	const onclose = vi.fn();
	render(
		ChecklistWizard,
		{
			order: order(7, { checklist }),
			media: mediaForTest(),
			deviceType: 'Ноутбук',
			brand: 'Тест',
			model: 'А',
			readonly: false,
			onsave,
			onclose
		},
		{ wrapper: Tooltip.Provider }
	);
	await click('Итоги');
	await click('Убрать чек-лист');
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Убрать' })
	);
	if (slow) pending.reject(conflict);
	if (present) {
		const dialog = await screen.findByRole('alertdialog');
		expect(dialog).toHaveTextContent('Если продолжить, эта проверка будет удалена.');
		expect(within(dialog).queryByRole('button', { name: 'Заменить моими' })).toBeNull();
		await fireEvent.click(within(dialog).getByRole('button', { name: 'Убрать' }));
		expect(onsave).toHaveBeenNthCalledWith(2, 'intake', null, 3);
	} else expect(onsave).toHaveBeenCalledOnce();
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(onclose).toHaveBeenCalledOnce();
});

it('сохранение как нового шаблона из заказа оставляет дефект на прежнем гнезде', async () => {
	vi.mocked(saveTemplates).mockImplementation(async (data) => ({ ...data, version: 1 }));
	const draft = mark(blank(basePort), 'one', 'defect', 'Люфт');
	const ondraft = show(draft);
	await click('Чек-лист');
	await click('Шаблоны');
	await click('Сохранить как шаблон');
	await click('Сохранить шаблон');
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(screen.getByRole('textbox')).toHaveValue('Люфт');
	await click('Добавить разъём');
	await click('Добавить HDMI');
	expect(screen.getByRole('checkbox', { name: /Обновить шаблон/ })).toBeChecked();
	await click('Сохранить');
	const [saved, change] = ondraft.mock.calls[0]!;
	const published = vi.mocked(saveTemplates).mock.calls[0]![0].templates[0]!;
	expect(saved.template.id).toBe(published.id);
	expect(saved.published_template_id).toBeUndefined();
	expect(change).toEqual({ source: published, enabled: true });
});

it.each(['Приём', 'Выдача'])(
	'после сохранения шаблона из стадии «%s» повторно открытая выдача видит один исправленный дефект',
	async (stage) => {
		const intake = mark(blank(basePort), 'one', 'defect', 'Люфт');
		const outgoing = mark(blank(basePort), 'one', 'ok');
		const onsave = vi.fn();
		function open(checklist: Checklist, outgoing_checklist: Checklist) {
			return render(
				ChecklistWizard,
				{
					order: order(13, { checklist, outgoing_checklist }),
					media: mediaForTest(),
					deviceType: 'Ноутбук',
					brand: 'Lenovo',
					model: 'X550',
					readonly: false,
					onsave,
					onclose: vi.fn()
				},
				{ wrapper: Tooltip.Provider }
			);
		}
		vi.mocked(saveTemplates).mockImplementation(async (data) => ({ ...data, version: 1 }));
		const first = open(intake, outgoing);
		if (stage === 'Приём') await click('Приём');
		await click('Шаблоны');
		await click('Сохранить как шаблон');
		await click('Сохранить шаблон');
		await click('Сохранить');
		const saved: Checklist = onsave.mock.calls[0]![1];
		const library = vi.mocked(saveTemplates).mock.calls[0]![0];
		const published = library.templates[0]!;
		first.unmount();
		vi.mocked(loadTemplates).mockResolvedValue(library);
		if (stage === 'Приём') open(saved, outgoing);
		else open(intake, saved);
		await click('Итоги');
		expect(screen.queryByText('Не перепроверено')).toBeNull();
		const row = screen.getByRole('row', { name: /USB-C/ });
		expect(row).toHaveTextContent('Люфт');
		expect(row).toHaveTextContent('Исправно');
		expect(saved.template.id).toBe(basePort.id);
		expect(saved.published_template_id).toBe(published.id);
		if (stage === 'Приём') await click('Приём');
		await click('Шаблоны');
		const current = screen.getByRole('button', { name: 'Применить шаблон ' + published.name });
		expect(current).toHaveAttribute('aria-current', 'true');
		await fireEvent.click(current);
		expect(screen.queryByRole('alertdialog')).toBeNull();
		await click('Расположение — USB-C');
		await click('Добавить справа');
		await click('Применить');
		await click('Сохранить');
		expect(onsave.mock.calls[1]![1]).toMatchObject({
			template: { id: basePort.id, items: [{ key: 'one', label: 'USB-C · справа' }] },
			published_template_id: published.id,
			results: saved.results
		});
	}
);

it('возврат к опубликованной форме при выдаче восстанавливает сравнение с приёмом без ответов чужой формы', async () => {
	const published = { ...basePort, id: 'saved', name: 'Осмотр модели' };
	const other = { ...basePort, id: 'other', name: 'Другой осмотр' };
	vi.mocked(loadTemplates).mockResolvedValue({ version: 1, templates: [published, other] });
	const onsave = vi.fn();
	const checklist = {
		...mark(blank({ ...published, id: basePort.id }), 'one', 'defect', 'Люфт'),
		published_template_id: 'saved'
	};
	render(
		ChecklistWizard,
		{
			order: order(13, { checklist }),
			media: mediaForTest(),
			deviceType: 'Ноутбук',
			brand: 'Lenovo',
			model: 'X550',
			readonly: false,
			onsave,
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	await click('Выдача');
	expect(screen.getByRole('button', { name: 'Дефект' })).toHaveAttribute('aria-pressed', 'false');
	await click('Шаблоны');
	const current = screen.getByRole('button', { name: 'Применить шаблон Осмотр модели' });
	expect(current).toHaveAttribute('aria-current', 'true');
	await click('Применить шаблон Другой осмотр');
	expect(screen.queryByText(/При приёме.*Люфт/)).toBeNull();
	await click('Дефект');
	await fireEvent.input(screen.getByRole('textbox'), { target: { value: 'Повреждён корпус' } });
	await click('Шаблоны');
	await click('Применить шаблон Осмотр модели');
	expect(screen.getByRole('alertdialog')).toHaveTextContent('Повреждён корпус');
	await click('Заменить');
	expect(screen.queryByRole('textbox')).toBeNull();
	expect(screen.getByText(/При приёме.*Люфт/)).toBeVisible();
	await click('Исправно');
	await click('Итоги');
	expect(screen.queryByText('Не перепроверено')).toBeNull();
	expect(screen.getByRole('row', { name: /USB-C/ })).toHaveTextContent('Люфт');
	await click('Сохранить');
	expect(onsave.mock.calls[0]![1].results).toEqual([{ key: 'one', status: 'ok', note: '' }]);
});

it('в итогах выдачи различает прежнее место перемещённого гнезда и исключённый дефект', async () => {
	const old = { ...port, label: 'USB-C · слева' };
	const missing = { ...port, key: 'hdmi', icon: 'hdmi', label: 'HDMI · справа' };
	const moved = {
		...port,
		label: 'USB-C · сзади',
		position: { side: 'back' as const, offset: 3000 }
	};
	const intake = mark(
		mark(blank({ ...basePort, items: [old, missing] }), 'one', 'defect', 'Люфт'),
		'hdmi',
		'defect',
		'Нет сигнала'
	);
	const outgoing = mark(blank({ ...basePort, items: [moved] }), 'one', 'ok');
	render(
		ChecklistWizard,
		{
			order: order(12, { checklist: intake, outgoing_checklist: outgoing }),
			media: mediaForTest(),
			deviceType: 'Ноутбук',
			brand: 'Lenovo',
			model: 'X550',
			readonly: false,
			onsave: vi.fn(),
			onclose: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	await click('Итоги');
	const row = screen.getByRole('row', { name: /USB-C · сзади/ });
	expect(row).toHaveTextContent('USB-C · слева');
	expect(row).toHaveTextContent('Люфт');
	const removed = screen.getByRole('row', { name: /HDMI · справа/ });
	expect(removed).toHaveTextContent('Нет сигнала');
	expect(removed).toHaveTextContent('Не перепроверено');
	expect(screen.getByText('Проверено · 1')).toBeVisible();
});

it('счётчик «Проверено» на кнопке не включает пропуски и отсутствующие пункты', () => {
	const sheet = mark(blank(basePort), 'one', 'skipped');
	show(sheet);
	expect(screen.getByText(/Проверено · 0 из 1/)).toBeVisible();
});

const progress = () => screen.getByRole('status', { name: 'Сводка проверок' });
function partialInspection() {
	const draft = blank({
		...basePort,
		items: [
			port,
			{ ...port, key: 'hdmi', icon: 'hdmi', label: 'HDMI' },
			{ key: 'body', group: 'Осмотр', label: 'Корпус', icon: 'body' },
			{ key: 'glass', group: 'Осмотр', label: 'Стекло', icon: 'glass' },
			{ key: 'power', group: 'Питание', label: 'Включение', icon: 'power' },
			{ key: 'charge', group: 'Питание', label: 'Зарядка', icon: 'charge' }
		]
	});
	const ports = mark(mark(draft, 'one', 'absent'), 'hdmi', 'ok');
	const body = mark(ports, 'body', 'defect', 'Скол');
	return { ...mark(body, 'charge', 'skipped'), note: 'Корпус опломбирован' };
}
const chooseReason = (name: string) => fireEvent.click(screen.getByRole('radio', { name }));
const submitShortcut = () =>
	fireEvent.keyDown(window, { key: 'Enter', metaKey: isMac(), ctrlKey: !isMac() });

it('в режиме чтения различает проверенные, пропущенные, отсутствующие и оставшиеся пункты', async () => {
	render(
		ChecklistButton,
		{ media: mediaForTest(), draft: partialInspection(), readonly: true },
		{ wrapper: Tooltip.Provider }
	);
	await click('Чек-лист');
	expect(progress()).toHaveTextContent('Проверено 2 из 6');
	expect(progress()).toHaveTextContent('Без отметки 2');
	expect(progress()).toHaveTextContent('Пропущено 1');
	expect(progress()).toHaveTextContent('Нет в модели 1');
	expect(screen.queryByRole('button', { name: /^Пропустить/ })).toBeNull();
});

it('показывает только оставшиеся пункты всех разделов, отмена сохраняет прежний осмотр', async () => {
	const draft = partialInspection();
	const saved = show(draft);
	await click('Чек-лист');
	await click('Пропустить 2 проверки…');
	const dialog = within(screen.getByRole('dialog', { name: 'Причина пропуска' }));
	const items = dialog.getAllByRole('listitem');
	expect(items).toHaveLength(2);
	expect(items[0]).toHaveTextContent('Стекло');
	expect(items[1]).toHaveTextContent('Включение');
	expect(dialog.getByRole('button', { name: 'Пропустить' })).toBeDisabled();
	await chooseReason('Не удалось разблокировать устройство');
	expect(dialog.getByRole('region', { name: 'Комментарий для клиента' }).textContent).toBe(
		'Корпус опломбирован\nПричина пропуска — Не удалось разблокировать устройство'
	);
	await click('Отмена');
	expect(progress()).toHaveTextContent('Без отметки 2');
	await click('Сохранить');
	expect(saved.mock.calls[0]![0]).toEqual(draft);
});

it('отменяет только новый пропуск, после следующей ручной правки отмена недоступна', async () => {
	const draft = partialInspection();
	const saved = show(draft);
	await click('Чек-лист');
	await click('Пропустить 2 проверки…');
	await chooseReason('Устройство не включается');
	await click('Пропустить');
	expect(progress()).toHaveTextContent('Пропущено 3');
	expect(screen.getByText('Только что пропущено 2 проверки')).toBeVisible();
	await click('Отменить пропуск');
	expect(progress()).toHaveTextContent('Пропущено 1');
	await click('Итоги');
	expect(screen.getByLabelText('Комментарий для клиента')).toHaveValue(draft.note);
	await click(/^Проверки/);
	await click('Пропустить 2 проверки…');
	await chooseReason('Клиент попросил не проверять');
	await click('Пропустить');
	const glass = within(screen.getByRole('group', { name: 'Стекло' }));
	await fireEvent.click(glass.getByRole('button', { name: 'Исправно' }));
	expect(screen.queryByRole('button', { name: 'Отменить пропуск' })).toBeNull();
	expect(progress()).toHaveTextContent('Проверено 3 из 6');
	await click('Сохранить');
	expect(saved.mock.calls[0]![0].results).toEqual([
		...draft.results,
		{ key: 'power', status: 'skipped', note: '' },
		{ key: 'glass', status: 'ok', note: '' }
	]);
	expect(saved.mock.calls[0]![0].note).toBe(
		draft.note + '\nПричина пропуска — Клиент попросил не проверять'
	);
});

it('учитывает лимит с прежним комментарием, Ctrl/⌘+Enter подтверждает только допустимую причину', async () => {
	const note = 'я'.repeat(277);
	const saved = show({ ...blank(basePort), note });
	await click('Чек-лист');
	await click('Пропустить 1 проверку…');
	await chooseReason('Своя причина');
	const field = screen.getByRole('textbox', { name: 'Своя причина' });
	const confirm = screen.getByRole('button', { name: 'Пропустить' });
	await fireEvent.input(field, { target: { value: ' ' } });
	expect(confirm).toBeDisabled();
	await fireEvent.input(field, { target: { value: 'Тест' } });
	expect(screen.getByRole('alert')).toHaveTextContent(/Сократите.*«Итоги»/);
	await submitShortcut();
	expect(confirm).toBeDisabled();
	await fireEvent.input(field, { target: { value: 'Нет' } });
	expect(confirm).toBeEnabled();
	const preview = screen.getByRole('region', { name: 'Комментарий для клиента' });
	expect(preview.textContent).toBe(note + '\nПричина пропуска — Нет');
	await submitShortcut();
	expect(saved).not.toHaveBeenCalled();
	expect(progress()).toHaveTextContent('Проверено 0 из 1');
	expect(progress()).toHaveTextContent('Без отметки 0');
	expect(progress()).toHaveTextContent('Пропущено 1');
	await click('Итоги');
	expect(screen.getByLabelText('Комментарий для клиента')).toHaveValue(
		note + '\nПричина пропуска — Нет'
	);
});

it('в итогах и в предпросмотре один символ за пределами BMP занимает один знак из 300', async () => {
	const note = 'я'.repeat(278);
	const saved = show({ ...blank(basePort), note });
	await click('Чек-лист');
	await click('Пропустить 1 проверку…');
	await chooseReason('Своя причина');
	await fireEvent.input(screen.getByRole('textbox', { name: 'Своя причина' }), {
		target: { value: '🔌' }
	});
	expect(screen.getByText('299 / 300')).toBeVisible();
	await click('Пропустить');
	await click('Итоги');
	const field = screen.getByLabelText('Комментарий для клиента');
	const full = note + '\nПричина пропуска — 🔌!';
	await userEvent.type(field, '!');
	expect(field).toHaveValue(full);
	expect(screen.getByRole('button', { name: 'Сохранить' })).toBeEnabled();
	await fireEvent.input(field, { target: { value: full + '🪫' } });
	expect(field).toHaveValue(full + '🪫');
	expect(field).toHaveAttribute('aria-invalid', 'true');
	expect(screen.getByRole('button', { name: 'Сохранить' })).toBeDisabled();
	await submitShortcut();
	expect(saved).not.toHaveBeenCalled();
	await fireEvent.input(field, { target: { value: full } });
	await submitShortcut();
	expect(saved.mock.calls[0]![0].note).toBe(full);
});

it('перед возвратом к исходному шаблону спрашивает о потере добавленного пункта без отметки', async () => {
	const base = builtins.find((t) => t.id === 'laptop')!;
	const draft = blank({
		...base,
		items: [...base.items, { key: 'vga', icon: 'vga', label: 'VGA', group: 'Разъёмы' }]
	});
	const media = createDraftMedia('draft', {
		list: async () => [],
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
	render(
		ChecklistButton,
		{ media, draft, templateChange: { source: base, enabled: true } },
		{ wrapper: Tooltip.Provider }
	);
	const click = async (name: string) =>
		fireEvent.click(await screen.findByRole('button', { name }));
	await click('Чек-лист');
	await click('Шаблоны');
	const initial = screen.getByRole('button', { name: 'Применить шаблон Ноутбук' });
	expect(initial).not.toHaveAttribute('aria-current', 'true');
	await fireEvent.click(initial);
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Отмена' })
	);
	expect(screen.getByRole('group', { name: 'VGA' })).toBeVisible();
	expect(screen.getByRole('checkbox', { name: /Сохранить шаблон/ })).toBeChecked();
	await click('Шаблоны');
	await click('Применить шаблон Ноутбук');
	await fireEvent.click(
		within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Заменить' })
	);
	expect(screen.queryByRole('group', { name: 'VGA' })).toBeNull();
	expect(screen.queryByRole('checkbox', { name: /Сохранить шаблон/ })).toBeNull();
});

it('после локального переименования и повторного открытия черновика не включает общую запись', async () => {
	Element.prototype.scrollIntoView ??= () => {};
	const draft = blank({
		id: 'one',
		name: 'Ноутбук',
		items: [{ key: 'hdmi', icon: 'hdmi', group: 'Разъёмы', label: 'HDMI' }]
	});
	const media = createDraftMedia('draft', {
		list: async () => [],
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
	const ondraft = vi.fn();
	const view = render(ChecklistButton, { media, draft, ondraft }, { wrapper: Tooltip.Provider });
	const click = async (name: string) =>
		fireEvent.click(await screen.findByRole('button', { name }));
	await click('Чек-лист');
	await click('Шаблоны');
	await click('Изменить только в заказе');
	await fireEvent.input(screen.getByLabelText('Название шаблона'), {
		target: { value: 'Только этот заказ' }
	});
	await click('Применить к заказу');
	expect(screen.queryByRole('checkbox', { name: /Сохранить шаблон/ })).toBeNull();
	await click('Сохранить');
	const [updated, templateChange] = ondraft.mock.calls[0]!;
	await view.rerender({ draft: updated, templateChange });
	await click('Чек-лист');
	await click('Добавить разъём');
	await click('Добавить VGA');
	expect(await screen.findByRole('checkbox', { name: /Сохранить шаблон/ })).not.toBeChecked();
	await click('Сохранить');
	expect(ondraft.mock.calls[1]![1]).toEqual({ source: draft.template, enabled: false });
});

function reopen() {
	const at = '2026-12-15T12:15:00';
	const current = blank({
		id: 'one',
		name: 'Новый приём',
		items: [{ key: 'hdmi', icon: 'hdmi', group: 'Разъёмы', label: 'HDMI' }]
	});
	const old = blank({
		id: 'two',
		name: 'Старая выдача',
		items: [{ key: 'sound', icon: 'sound', group: 'Звук', label: 'Звук' }]
	});
	const onsave = vi.fn();
	const onclose = vi.fn();
	render(
		ChecklistWizard,
		{
			order: order(10, {
				received_by: { at: '2026-12-15T00:00:00', user_id: null, name: 'Мастер' },
				checklist: mark(current, 'hdmi', 'defect', 'Нет сигнала'),
				checklist_stamp: { at, by: 'Мастер', previous_intake: false },
				outgoing_checklist: mark(old, 'sound', 'ok'),
				outgoing_checklist_stamp: { at, by: 'Мастер', previous_intake: true }
			}),
			media: createDraftMedia('draft', {
				list: async () => [],
				upload: vi.fn(),
				caption: vi.fn(),
				remove: vi.fn()
			}),
			deviceType: 'Ноутбук',
			brand: 'Тест',
			model: 'А',
			readonly: false,
			onclose,
			onsave
		},
		{ wrapper: Tooltip.Provider }
	);
	return { onsave, onclose };
}

it('после повторного приёма задним числом выдача начинается по текущему составу, отмена возвращает прошлый', async () => {
	reopen();
	await screen.findByRole('group', { name: 'HDMI' });
	expect(screen.getByRole('button', { name: 'Приём' })).toHaveAttribute('aria-pressed', 'true');
	await fireEvent.click(screen.getByRole('button', { name: 'Выдача' }));
	expect(screen.getByRole('group', { name: 'Звук' })).toBeVisible();
	await fireEvent.click(screen.getByRole('button', { name: 'Начать заново' }));
	expect(screen.getByRole('group', { name: 'HDMI' })).toBeVisible();
	expect(screen.getByRole('button', { name: 'Дефект' })).toHaveAttribute('aria-pressed', 'false');
	await click('Вернуть прошлую проверку');
	expect(screen.getByRole('button', { name: 'Начать заново' })).toBeVisible();
	expect(screen.getByRole('group', { name: 'Звук' })).toBeVisible();
	expect(screen.getByRole('button', { name: 'Исправно' })).toHaveAttribute('aria-pressed', 'true');
});

it('отмена пропуска после перезапуска сохраняет текущую выдачу и сравнение с дефектом при приёме', async () => {
	reopen();
	await click('Выдача');
	await click('Начать заново');
	await click('Пропустить 1 проверку…');
	await chooseReason('Устройство не включается');
	await click('Пропустить');
	expect(screen.queryByRole('button', { name: 'Вернуть прошлую проверку' })).toBeNull();
	expect(screen.queryByRole('button', { name: 'Начать заново' })).toBeNull();
	await click('Итоги');
	expect(screen.getByRole('row', { name: /HDMI/ })).toHaveTextContent(
		/Нет сигнала.*Пропущено.*Не перепроверено/
	);
	await click(/^Проверки/);
	await click('Отменить пропуск');
	expect(screen.queryByRole('button', { name: 'Начать заново' })).toBeNull();
	expect(screen.getByRole('group', { name: 'HDMI' })).toHaveTextContent('Нет сигнала');
	expect(progress()).toHaveTextContent('Без отметки 1');
});

it('после первой отметки новой выдачи не предлагает сброс повторно, при сохранении защищает прошлую проверку', async () => {
	const { onsave } = reopen();
	await click('Выдача');
	await click('Начать заново');
	await click('Исправно');
	expect(screen.queryByRole('button', { name: 'Начать заново' })).toBeNull();
	expect(screen.queryByText(/Эта проверка относится к прошлому обращению/)).toBeNull();
	await click('Сохранить');
	expect(onsave).not.toHaveBeenCalled();
	expect(screen.getByRole('alertdialog', { name: 'Заменить прошлую проверку?' })).toBeVisible();
});

it('начало новой выдачи по гарантии переносит только состав без служебного комментария и не затирает прошлый осмотр', async () => {
	const { onsave } = reopen();
	await click('Выдача');
	await click('Начать заново');
	await click('Итоги');
	const note = screen.getByLabelText('Комментарий для клиента');
	expect(note).toHaveValue('');
	expect(screen.getByRole('button', { name: 'Сохранить' })).toBeDisabled();
	await fireEvent.keyDown(window, { key: 'Enter', metaKey: isMac(), ctrlKey: !isMac() });
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(onsave).not.toHaveBeenCalled();
	await fireEvent.input(note, { target: { value: 'Ограниченный осмотр' } });
	await click('Сохранить');
	await click('Заменить');
	expect(onsave.mock.calls[0]![1]).toMatchObject({
		template: { id: 'one' },
		results: [],
		photos: [],
		note: 'Ограниченный осмотр'
	});
});

it('Ctrl/⌘+Enter в окне камеры не закрывает мастер под ним', async () => {
	const { onsave, onclose } = reopen();
	await screen.findByRole('button', { name: 'Исправно' });
	await fireEvent.click(screen.getByRole('button', { name: /Фото дефектов/ }));
	const close = layers.open('modal', () => {});
	try {
		await fireEvent.keyDown(window, { key: 'Enter', metaKey: isMac(), ctrlKey: !isMac() });
		expect(onsave).not.toHaveBeenCalled();
		expect(onclose).not.toHaveBeenCalled();
	} finally {
		close();
	}
	await fireEvent.keyDown(window, { key: 'Enter', metaKey: isMac(), ctrlKey: !isMac() });
	expect(onsave).toHaveBeenCalledTimes(1);
});

it('при приёме отмена оставляет правку, а «Не сохранять» закрывает чек-лист без изменения черновика', async () => {
	const media = createDraftMedia('draft', {
		list: async () => [],
		upload: vi.fn(),
		caption: vi.fn(),
		remove: vi.fn()
	});
	const draft = blank({
		id: 'one',
		name: 'Ноутбук',
		items: [{ key: 'hdmi', icon: 'hdmi', group: 'Разъёмы', label: 'HDMI' }]
	});
	const ondraft = vi.fn();
	render(ChecklistButton, { media, draft, ondraft }, { wrapper: Tooltip.Provider });
	const open = () => fireEvent.click(screen.getByRole('button', { name: 'Чек-лист' }));
	const result = () => screen.findByRole('button', { name: 'Исправно' });
	await open();
	await fireEvent.click(await result());
	const checklist = screen.getByRole('dialog', { name: 'Чек-лист устройства' });
	async function close(action: string) {
		await fireEvent.click(within(checklist).getByRole('button', { name: 'Закрыть' }));
		const confirm = within(await screen.findByRole('alertdialog'));
		await fireEvent.click(confirm.getByRole('button', { name: action }));
	}
	await close('Отмена');
	expect(await result()).toHaveAttribute('aria-pressed', 'true');
	await close('Не сохранять');
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(checklist).not.toBeInTheDocument();
	expect(ondraft).not.toHaveBeenCalled();
	await open();
	expect(await result()).toHaveAttribute('aria-pressed', 'false');
});
