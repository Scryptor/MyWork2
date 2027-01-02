import { afterEach, expect, it, vi } from 'vitest';
import { menuRuntime, rowMenu } from './runtime.svelte.js';
import { resetSession } from '#lib/app/session-reset.js';
import type { RowContext } from './types.js';
import { menuPreferences } from './preferences.svelte.js';
const button = document.createElement('button');
const grid = document.createElement('div');
grid.append(button);
document.body.append(grid);
const open = vi.fn();
function trigger(target: HTMLElement) {
	return target.dispatchEvent(
		new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 21, clientY: 73 })
	);
}
const context: RowContext = { section: 'orders', commands: { open: { run: open } }, fields: {} };
afterEach(() => {
	resetSession();
	open.mockClear();
	localStorage.clear();
});
it('показывает настройки только с подключённым обработчиком и разрешением строки', () => {
	const action = rowMenu(grid, () => context);
	const settings = () => {
		trigger(button);
		return menuRuntime.current?.items.find((item) => item.label === 'Настроить меню…');
	};
	const setup = vi.fn();
	const off = menuRuntime.onSetup(setup);
	try {
		const item = settings();
		expect(item).toBeDefined();
		menuRuntime.select(menuRuntime.current!, item!);
		expect(setup).toHaveBeenCalledExactlyOnceWith('orders');
		action.update(() => ({ ...context, commands: { ...context.commands, setup: false } }));
		expect.soft(settings()).toBeUndefined();
		action.update(() => context);
		off();
		expect(settings()).toBeUndefined();
	} finally {
		off();
		action.destroy();
	}
});
it('оставляет системное меню в поле, снимает цель при исчезновении элемента и смене сеанса', () => {
	const input = document.createElement('input');
	grid.append(input);
	const action = rowMenu(grid, () => context);
	expect(trigger(input)).toBe(true);
	expect(menuRuntime.current).toBeNull();
	expect(trigger(button)).toBe(false);
	const shown = menuRuntime.current!;
	expect(shown).toMatchObject({ x: 21, y: 73 });
	resetSession();
	expect(menuRuntime.current).toBeNull();
	menuRuntime.select(
		shown,
		shown.items.find((c) => c.label === 'Открыть заказ')!
	);
	expect(open).not.toHaveBeenCalled();
	expect(trigger(button)).toBe(false);
	action.destroy();
	expect(menuRuntime.current).toBeNull();
});
it('ярлык работает для текущей строки, не забирает ввод в поле и не выполняется дважды', async () => {
	await menuPreferences.load(null);
	await menuPreferences.save({
		version: 1,
		sections: { orders: [{ kind: 'command', action: 'open', shortcut: 'Mod+Alt+J' }] }
	});
	const action = rowMenu(grid, () => context);
	const input = document.createElement('textarea');
	grid.append(input);
	function press(target: HTMLElement, repeat = false) {
		return target.dispatchEvent(
			new KeyboardEvent('keydown', {
				bubbles: true,
				cancelable: true,
				repeat,
				key: 'j',
				code: 'KeyJ',
				ctrlKey: true,
				altKey: true
			})
		);
	}
	expect(press(input)).toBe(true);
	expect(press(button)).toBe(false);
	press(button, true);
	expect(open).toHaveBeenCalledOnce();
	action.destroy();
});
it('по назначенному сочетанию открывает список выбора команды с вариантами', async () => {
	await menuPreferences.load(null);
	await menuPreferences.save({
		version: 1,
		sections: { orders: [{ kind: 'command', action: 'status', shortcut: 'Alt+J' }] }
	});
	const action = rowMenu(grid, () => ({
		...context,
		commands: { status: { children: [{ label: 'Принят', run: vi.fn() }] } }
	}));
	button.dispatchEvent(
		new KeyboardEvent('keydown', {
			bubbles: true,
			cancelable: true,
			key: 'j',
			code: 'KeyJ',
			altKey: true
		})
	);
	expect(menuRuntime.current?.items.map((i) => i.label)).toEqual(['Принят']);
	action.destroy();
});

it('после Shift+F10 дожидается вариантов и сохраняет клавиатурный выбор', async () => {
	const ready = Promise.withResolvers<void>();
	const action = rowMenu(grid, () => ({
		...context,
		commands: {
			open: {
				async loadChoices() {
					await ready.promise;
					return [{ label: 'Вариант', run: open }];
				}
			}
		}
	}));
	try {
		button.focus();
		button.dispatchEvent(
			new KeyboardEvent('keydown', { bubbles: true, key: 'F10', shiftKey: true })
		);
		const menu = menuRuntime.current!;
		const selected = menuRuntime.select(
			menu,
			menu.items.find((i) => i.label === 'Открыть заказ')!
		);
		button.dispatchEvent(new KeyboardEvent('keyup', { bubbles: true, key: 'Enter' }));
		ready.resolve();
		await selected;
		const choices = menuRuntime.current!;
		expect(choices.keyboard).toBe(true);
		expect(choices.items.map((item) => item.label)).toEqual(['Вариант']);
		// Enter на кнопке вызывает click. Слушатель от завершённого запроса уже снят.
		button.addEventListener('click', () => void menuRuntime.select(choices, choices.items[0]!), {
			once: true
		});
		button.click();
		expect(open).toHaveBeenCalledOnce();
		expect(button).toHaveFocus();
	} finally {
		action.destroy();
	}
});
