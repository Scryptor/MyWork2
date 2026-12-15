import { fireEvent, render, screen, within } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { expect, it, vi } from 'vitest';
import { createDraftMedia } from '#lib/orders/photos.svelte.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { isMac } from '#lib/design/hotkeys.svelte.js';
import { layers } from '#lib/design/layers.svelte.js';
import ChecklistButton from './ChecklistButton.svelte';
import ChecklistWizard from './ChecklistWizard.svelte';
import { blank, mark } from './inspection.js';
import { builtins } from './catalog.js';

vi.mock('#lib/api/checklists.js', () => ({
	loadTemplates: async () => ({ version: 0, templates: [] })
}));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => true } }));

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
	await fireEvent.click(screen.getByRole('button', { name: 'Отменить' }));
	expect(screen.getByRole('group', { name: 'Звук' })).toBeVisible();
	expect(screen.getByRole('button', { name: 'Исправно' })).toHaveAttribute('aria-pressed', 'true');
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
