import FolderOpen from '@lucide/svelte/icons/folder-open';
import Copy from '@lucide/svelte/icons/copy';
import UserRound from '@lucide/svelte/icons/user-round';
import MessageSquare from '@lucide/svelte/icons/message-square';
import Phone from '@lucide/svelte/icons/phone';
import Wrench from '@lucide/svelte/icons/wrench';
import Printer from '@lucide/svelte/icons/printer';
import CircleDot from '@lucide/svelte/icons/circle-dot';
import Wallet from '@lucide/svelte/icons/wallet';
import History from '@lucide/svelte/icons/history';
import Plus from '@lucide/svelte/icons/plus';
import Pencil from '@lucide/svelte/icons/pencil';
import ArrowRight from '@lucide/svelte/icons/arrow-right';
import Star from '@lucide/svelte/icons/star';
import Check from '@lucide/svelte/icons/check';
import Box from '@lucide/svelte/icons/box';
import Settings2 from '@lucide/svelte/icons/settings-2';
import Trash2 from '@lucide/svelte/icons/trash-2';
import type { MenuIcon } from './types.js';
export const menuIcons = {
	open: FolderOpen,
	copy: Copy,
	client: UserRound,
	message: MessageSquare,
	phone: Phone,
	tools: Wrench,
	print: Printer,
	status: CircleDot,
	payment: Wallet,
	history: History,
	add: Plus,
	edit: Pencil,
	arrow: ArrowRight,
	star: Star,
	check: Check,
	box: Box,
	settings: Settings2,
	remove: Trash2,
	none: undefined
} satisfies Record<MenuIcon, typeof Copy | undefined>;
