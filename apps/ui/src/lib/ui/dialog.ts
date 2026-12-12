import { tick } from 'svelte';
import { layers } from '#lib/design/layers.svelte.js';

/**
 * `onInteractOutside` of a modal: toasts are pressed with the dialog open («Отменить» of what the dialog
 * just did), and the dialog stays.
 */
export function keepOpenOnToasts(e: Event): void {
	// `data-mw-toaster` marks the toast region in Toaster.svelte.
	if (e.target instanceof Element && e.target.closest('[data-mw-toaster]')) e.preventDefault();
}

const CONTROL =
	'button, a[href], input, select, textarea, summary, [tabindex], [contenteditable]:not([contenteditable="false"])';

/** The control the last pointer press landed on; a key since then makes it stale. */
let pressed: Element | null = null;
let tracking = false;

function track(): void {
	if (tracking || typeof document === 'undefined') return;
	tracking = true;
	document.addEventListener(
		'pointerdown',
		(e) => (pressed = e.target instanceof Element ? e.target.closest(CONTROL) : null),
		true
	);
	document.addEventListener('keydown', () => (pressed = null), true);
}

/**
 * Focus after a dialog closes: back to the element that opened it, or to `<main>` (tabindex="-1") when
 * that element is gone (its draft was deleted, its row left the list) or there was none (`<body>`).
 * A click focuses the button in Chromium but not in WebKit, which leaves focus on an element around it
 * (`<main>`, a panel) or on `<body>`: then the pressed button is the opener.
 */
export function dialogFocus(content?: () => HTMLElement | null) {
	track();
	let opener: Element | null = null;
	let parent: HTMLElement | null = null;
	const main = () => document.querySelector<HTMLElement>('main');
	return {
		/** When the dialog opens, before it takes focus. */
		opened(): void {
			parent = layers.focusSurface(content?.());
			const active = document.activeElement;
			const press = pressed?.isConnected ? pressed : null;
			opener =
				press && (!active || active === document.body || active.contains(press)) ? press : active;
		},
		/** `onCloseAutoFocus`, as the dialog goes. */
		closed(e: Event): void {
			const target = opener instanceof HTMLElement && opener !== document.body ? opener : null;
			opener = null;
			const closing = content?.();
			const surface = layers.focusSurface(closing);
			const stayed = surface === parent;
			const back =
				target?.isConnected && (stayed || !surface || surface.contains(target))
					? target
					: (surface ?? main());
			if (!back) return;
			e.preventDefault();
			// При быстрой смене диалогов не сбиваем фокус в новом окне.
			if (!stayed && surface?.contains(document.activeElement)) return;
			back.focus({ preventScroll: true });
			void tick().then(() => {
				if (document.activeElement !== document.body) return;
				const current = layers.focusSurface(closing);
				const fallback =
					back.isConnected && current === surface && !back.matches(':disabled')
						? back
						: (current ?? main());
				fallback?.focus({ preventScroll: true });
			});
		}
	};
}
