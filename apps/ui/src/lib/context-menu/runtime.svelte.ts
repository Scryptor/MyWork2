import { onSessionReset } from '#lib/app/session-reset.js';
import { isEditableTarget, matchShortcut } from '#lib/design/hotkeys.svelte.js';
import { layers } from '#lib/design/layers.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { defaults } from './catalog.js';
import { copyTemplate, copyText, menuClipboard } from './clipboard.svelte.js';
import { resolveMenu, type MenuSection, type ResolvedItem, type RowContext } from './model.js';
import { menuPreferences } from './preferences.svelte.js';

interface OpenMenu {
	owner: HTMLElement;
	focus: HTMLElement;
	anchor: HTMLElement;
	valid: () => boolean;
	section: MenuSection;
	items: ResolvedItem[];
	x: number;
	y: number;
	keyboard: boolean;
}
type GetRow = (target: Element, keyboard: boolean) => RowContext | null;
let current = $state.raw<OpenMenu | null>(null);
let setup: ((section: MenuSection) => void) | undefined;
let pending:
	{ owner: HTMLElement; controller: AbortController; listeners: AbortController } | undefined;

function close(menu = current, refocus = false) {
	if (!menu || current !== menu) return;
	current = null;
	if (refocus && menu.focus.isConnected) menu.focus.focus({ preventScroll: true });
}
function reset() {
	pending?.listeners.abort();
	pending?.controller.abort();
	pending = undefined;
	close();
	menuClipboard.reset();
}
onSessionReset(reset);

// Исходное меню уже закрыто. Пока идёт запрос, пользователь может уйти со строки.
function watchChoice(menu: OpenMenu) {
	const listeners = new AbortController();
	const options = { capture: true, signal: listeners.signal };
	const view = menu.owner.ownerDocument.defaultView ?? window;
	view.addEventListener('pointerdown', reset, options);
	view.addEventListener('click', reset, options);
	view.addEventListener('resize', reset, options);
	view.addEventListener(
		'focusin',
		(event) => {
			if (event.target !== menu.focus) reset();
		},
		options
	);
	view.addEventListener(
		'scroll',
		(event) => {
			const target = event.target;
			if (target === view || (target instanceof Node && target.contains(menu.anchor))) reset();
		},
		options
	);
	view.addEventListener(
		'keydown',
		(event) => {
			if (event.isComposing || event.keyCode === 229) return;
			if (event.key === 'Escape') {
				event.preventDefault();
				event.stopPropagation();
				reset();
			} else if (event.key === 'Tab') reset();
			// DataTable меняет активную строку, оставляя фокус на самой сетке.
			else if (
				event.target === menu.owner &&
				!event.altKey &&
				!event.ctrlKey &&
				!event.metaKey &&
				['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End'].includes(event.key)
			)
				reset();
		},
		options
	);
	return listeners;
}

async function run(menu: OpenMenu, action: ResolvedItem) {
	if (action.disabled || !menu.valid()) return;
	const controller = action.loadChoices ? new AbortController() : undefined;
	try {
		if (!action.loadChoices || !controller) {
			await action.run?.();
			return;
		}
		pending = { owner: menu.owner, controller, listeners: watchChoice(menu) };
		const valid = () => !controller.signal.aborted && menu.valid();
		const items = await action.loadChoices(controller.signal, valid);
		if (items?.length && valid()) current = { ...menu, items };
	} catch {
		if (!controller || (!controller.signal.aborted && menu.valid()))
			toast.show({ message: 'Не удалось выполнить действие.', tone: 'danger' });
	} finally {
		if (pending && pending.controller === controller) {
			pending.listeners.abort();
			pending = undefined;
		}
	}
}
function select(menu: OpenMenu, item: ResolvedItem) {
	if (current !== menu || item.disabled) return;
	close(menu, true);
	return run(menu, item);
}
export const menuRuntime = {
	get current() {
		return current;
	},
	select,
	close,
	reset,
	onSetup(handler: (section: MenuSection) => void) {
		setup = handler;
		return () => {
			if (setup === handler) setup = undefined;
		};
	}
};

function withCell(row: RowContext, target: Element, keyboard: boolean) {
	const selector = '[data-menu-column],td,th,[role="gridcell"]';
	let cell = target.closest<HTMLElement>(selector);
	const selection = window.getSelection();
	// В виртуальной таблице клавиши получает сетка, а выделен текст в ячейке.
	if (!cell && keyboard && selection && !selection.isCollapsed && row.anchor) {
		const start = selection.anchorNode;
		const element = start instanceof Element ? start : start?.parentElement;
		const selectedCell = element?.closest<HTMLElement>(selector);
		if (
			selectedCell &&
			row.anchor.contains(selectedCell) &&
			selectedCell.contains(selection.focusNode)
		)
			cell = selectedCell;
	}
	const value = (cell?.innerText ?? cell?.textContent ?? '').trim();
	const selected =
		selection &&
		!selection.isCollapsed &&
		cell?.contains(selection.anchorNode) &&
		cell.contains(selection.focusNode)
			? selection.toString()
			: '';
	return {
		...row,
		commands: {
			cell: !!value && value !== '—' && { run: () => copyText(value) },
			selection: !!selected && selected !== value && { run: () => copyText(selected) },
			...row.commands
		}
	};
}
function findShortcut(items: ResolvedItem[], event: KeyboardEvent): ResolvedItem | undefined {
	for (const item of items) {
		if (item.disabled) continue;
		if (item.shortcut && matchShortcut(event, item.shortcut)) return item;
		if (item.children) {
			const nested = findShortcut(item.children, event);
			if (nested) return nested;
		}
	}
}

/** Локальный обработчик. Вне строки и в редакторах остаётся обычное меню системы. */
export function rowMenu(owner: HTMLElement, getRow: GetRow) {
	function handle(event: MouseEvent | KeyboardEvent) {
		const target = event.target;
		if (event.defaultPrevented || !(target instanceof Element) || isEditableTarget(target)) return;
		const keyboard = event instanceof KeyboardEvent;
		const menuKey =
			keyboard &&
			(event.key === 'ContextMenu' ||
				(event.key === 'F10' &&
					event.shiftKey &&
					!event.altKey &&
					!event.metaKey &&
					!event.ctrlKey));
		const shortcut = keyboard && !menuKey;
		if (keyboard && (event.isComposing || event.keyCode === 229 || event.repeat)) return;
		if (
			shortcut &&
			((!event.altKey && !event.ctrlKey && !event.metaKey) ||
				layers.blocking ||
				!layers.takesInput(target))
		)
			return;
		// Без настроенных сочетаний не строим меню при обычной работе с клавиатурой.
		if (shortcut && !Object.keys(menuPreferences.profile.sections).length) return;
		const raw = getRow(target, keyboard);
		if (!raw) return;
		if (menuPreferences.loading) {
			if (!shortcut) {
				event.preventDefault();
				event.stopPropagation();
				toast.show({ message: 'Дождитесь загрузки личных меню.', tone: 'neutral' });
			}
			return;
		}
		const profile = menuPreferences.profile;
		const anchor = raw.anchor ?? owner;
		const valid = () =>
			owner.isConnected &&
			anchor.isConnected &&
			profile === menuPreferences.profile &&
			!menuPreferences.loading &&
			raw.valid?.() !== false;
		if (!valid()) return;
		const row = { ...withCell(raw, target, keyboard), valid };
		const entries = profile.sections[row.section] ?? defaults[row.section];
		const items = resolveMenu(row, entries, {
			copy: (entry) => copyTemplate(row, entry),
			setup: setup && (() => setup?.(row.section))
		});
		if (!items.length) return;
		const command = shortcut ? findShortcut(items, event) : undefined;
		if (shortcut && !command) return;
		event.preventDefault();
		event.stopPropagation();
		layers.dismissPopups();
		reset();
		const rect = anchor.getBoundingClientRect();
		const focus = target.closest<HTMLElement>('button,a[href],input,[tabindex]') ?? owner;
		const menu = {
			owner,
			anchor,
			valid,
			focus,
			section: row.section,
			items: command?.children ?? items,
			x: keyboard ? Math.max(8, rect.left + 12) : event.clientX,
			y: keyboard ? Math.max(8, rect.top + rect.height / 2) : event.clientY,
			keyboard
		};
		if (command && !command.children) void run(menu, command);
		else current = menu;
	}
	owner.addEventListener('contextmenu', handle);
	owner.addEventListener('keydown', handle);
	return {
		update(next: GetRow) {
			getRow = next;
		},
		destroy() {
			owner.removeEventListener('contextmenu', handle);
			owner.removeEventListener('keydown', handle);
			if (current?.owner === owner) close();
			if (pending?.owner === owner) reset();
		}
	};
}
