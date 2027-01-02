import BookOpen from '@lucide/svelte/icons/book-open';
import CircleDot from '@lucide/svelte/icons/circle-dot';
import DatabaseBackup from '@lucide/svelte/icons/database-backup';
import FileText from '@lucide/svelte/icons/file-text';
import FolderInput from '@lucide/svelte/icons/folder-input';
import Info from '@lucide/svelte/icons/info';
import Keyboard from '@lucide/svelte/icons/keyboard';
import ListChecks from '@lucide/svelte/icons/list-checks';
import ListOrdered from '@lucide/svelte/icons/list-ordered';
import MapPin from '@lucide/svelte/icons/map-pin';
import MousePointerClick from '@lucide/svelte/icons/mouse-pointer-click';
import Network from '@lucide/svelte/icons/network';
import Palette from '@lucide/svelte/icons/palette';
import Printer from '@lucide/svelte/icons/printer';
import ShieldCheck from '@lucide/svelte/icons/shield-check';
import Settings2 from '@lucide/svelte/icons/settings-2';
import Users from '@lucide/svelte/icons/users';
import type { Component } from 'svelte';
import type { Path } from '$app/types';
import { ru } from '#lib/i18n/ru.js';

export interface SettingsSection {
	id: string;
	label: string;
	icon: Component;
	/** The route of the subsection; `resolve` turns it into the address. */
	href: Extract<Path, `settings/${string}`>;
}

/** Subsections of «Настройки», in order. A new subsection is one entry here plus its route. */
export const SETTINGS_SECTIONS: readonly SettingsSection[] = [
	{ id: 'general', label: ru.settings.general, icon: Settings2, href: 'settings/general' },
	{ id: 'appearance', label: ru.settings.appearance, icon: Palette, href: 'settings/appearance' },
	{ id: 'shortcuts', label: ru.shortcuts.settings, icon: Keyboard, href: 'settings/shortcuts' },
	{
		id: 'context-menus',
		label: 'Контекстные меню',
		icon: MousePointerClick,
		href: 'settings/context-menus'
	},
	{ id: 'orders', label: ru.settings.ordersTitle, icon: ListOrdered, href: 'settings/orders' },
	{
		id: 'checklists',
		label: ru.settings.checklists,
		icon: ListChecks,
		href: 'settings/checklists'
	},
	{ id: 'documents', label: ru.settings.documents, icon: FileText, href: 'settings/documents' },
	{ id: 'print', label: ru.settings.print, icon: Printer, href: 'settings/print' },
	{
		id: 'dictionaries',
		label: ru.settings.dictionaries,
		icon: BookOpen,
		href: 'settings/dictionaries'
	},
	{ id: 'statuses', label: ru.settings.statuses, icon: CircleDot, href: 'settings/statuses' },
	{ id: 'points', label: ru.settings.points, icon: MapPin, href: 'settings/points' },
	{ id: 'users', label: ru.settings.users, icon: Users, href: 'settings/users' },
	{ id: 'roles', label: ru.settings.roles, icon: ShieldCheck, href: 'settings/roles' },
	{ id: 'import', label: ru.settings.import, icon: FolderInput, href: 'settings/import' },
	{ id: 'backups', label: ru.settings.backups, icon: DatabaseBackup, href: 'settings/backups' },
	{ id: 'network', label: ru.settings.network, icon: Network, href: 'settings/network' },
	{ id: 'about', label: ru.settings.about, icon: Info, href: 'settings/about' }
];
