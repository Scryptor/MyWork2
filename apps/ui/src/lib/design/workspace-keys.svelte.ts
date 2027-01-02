import { formatShortcut, isMac, isTextComposition } from './hotkeys.svelte.js';
import { readStorage, removeStorage, writeStorage } from './storage.js';

export const SHORTCUTS_KEY = 'mw.shortcuts.v1';
const defaults = {
	find: 'Mod+F',
	intake: 'N',
	filter: '/',
	malfunction: 'Alt+1',
	workDone: 'Alt+2',
	printAct: 'Mod+P',
	undo: 'Mod+Z',
	help: '?'
};
export type ShortcutAction = keyof typeof defaults;
type Shortcuts = Readonly<typeof defaults>;
type MenuIssue = { message: string };
export type ShortcutIssue = ShortcutAction | 'reserved' | 'modifier' | MenuIssue;
export const shortcutActions = Object.keys(defaults) as ShortcutAction[];

// Only these actions are active while typing, including inside the order forms.
const inFields = new Set<ShortcutAction>(['find', 'malfunction', 'workDone', 'printAct']);
// Editing, zoom, redo, and common system/browser commands that must stay available.
const reserved = new Set([
	'Mod+A',
	'Mod+C',
	'Mod+V',
	'Mod+X',
	'Mod+Y',
	'Mod+Shift+Z',
	'Mod+Shift+V',
	'Mod+0',
	'Mod+W',
	'Mod+Q',
	'Mod+R',
	'Mod+T',
	'Mod+L',
	'Mod+N',
	'Mod+Shift+T',
	'Mod+Shift+W',
	'Alt+F4'
]);

function check(keys: Shortcuts, action: ShortcutAction, spec: string): ShortcutIssue | null {
	const other = shortcutActions.find((id) => id !== action && keys[id] === spec);
	if (other) return other;
	if (reserved.has(spec) || (spec === 'Mod+Z' && action !== 'undo')) return 'reserved';
	if (/^[A-Z0-9/?]$/.test(spec)) return inFields.has(action) ? 'modifier' : null;
	if (!/^(?:Mod\+(?:Alt\+)?|Alt\+)(?:Shift\+)?[A-Z0-9]$/.test(spec)) return 'reserved';
	return null;
}

/** null for an incomplete modifier, empty text for an unsupported key. Match letters by physical code. */
export function captureShortcut(e: KeyboardEvent, mac = isMac()): string | null {
	if (isTextComposition(e, mac) || ['Control', 'Meta', 'Alt', 'Shift', 'AltGraph'].includes(e.key))
		return null;
	if (mac ? e.ctrlKey : e.metaKey) return '';
	const mod = mac ? e.metaKey : e.ctrlKey;
	if (!mod && !e.altKey) {
		if (e.key === '?') return '?';
		if (!e.shiftKey && (e.key === '/' || e.code === 'Slash')) return '/';
	}
	const key = /^(?:Key([A-Z])|Digit([0-9]))$/.exec(e.code);
	if (!key) return '';
	return [mod && 'Mod', e.altKey && 'Alt', e.shiftKey && 'Shift', key[1] ?? key[2]]
		.filter(Boolean)
		.join('+');
}

/** Button titles use a compact spelling. Screen readers expect system modifier names. */
export function shortcutHint(spec: string, mac = isMac()) {
	return {
		title: formatShortcut(spec, { mac }).replaceAll(' ', '+'),
		'aria-keyshortcuts': spec.replace(/^Mod\+/, mac ? 'Meta+' : 'Control+')
	};
}

export function parseShortcuts(raw: string | null): Shortcuts {
	if (!raw) return defaults;
	try {
		const saved: unknown = JSON.parse(raw);
		if (!saved || typeof saved !== 'object') return defaults;
		const keys = { ...defaults };
		for (const id of shortcutActions) {
			if (!Object.hasOwn(saved, id)) continue;
			const key = (saved as Record<string, unknown>)[id];
			if (typeof key !== 'string') return defaults;
			keys[id] = key;
		}
		// Validate the final set, including swaps of two assignments.
		return shortcutActions.some((id) => check(keys, id, keys[id])) ? defaults : keys;
	} catch {
		return defaults;
	}
}

let value = $state.raw<Shortcuts>(parseShortcuts(readStorage(SHORTCUTS_KEY)));
let menuIssue: ((spec: string) => MenuIssue | undefined) | undefined;

export const workspaceKeys = {
	/** Модуль личных меню подключает проверку по профилю текущего сеанса. */
	setMenuCheck(check: (spec: string) => MenuIssue | undefined) {
		menuIssue = check;
	},
	actionFor(spec: string) {
		return shortcutActions.find((id) => value[id] === spec);
	},
	/** Меню строки не должно перехватывать текст сканера или клавиши рабочего места. */
	acceptsMenuShortcut(spec: string, checkCurrent = true): boolean {
		return (
			/^(?:Mod\+(?:Alt\+)?|Alt\+)(?:Shift\+)?[A-Z0-9]$/.test(spec) &&
			!reserved.has(spec) &&
			spec !== 'Mod+Z' &&
			(!checkCurrent || !Object.values(value).includes(spec))
		);
	},
	get value(): Shortcuts {
		return value;
	},
	get changed(): boolean {
		return shortcutActions.some((id) => value[id] !== defaults[id]);
	},
	change(action: ShortcutAction, spec: string): ShortcutIssue | null {
		const issue = check(value, action, spec) ?? menuIssue?.(spec);
		if (issue) return issue;
		value = { ...value, [action]: spec };
		writeStorage(SHORTCUTS_KEY, JSON.stringify(value));
		return null;
	},
	reset(): MenuIssue | undefined {
		for (const action of shortcutActions) {
			if (value[action] === defaults[action]) continue;
			const issue = menuIssue?.(defaults[action]);
			if (issue) return issue;
		}
		value = defaults;
		removeStorage(SHORTCUTS_KEY);
	}
};
