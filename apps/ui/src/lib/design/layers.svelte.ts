export type LayerKind = 'popup' | 'modal' | 'panel';

interface Entry {
	kind: LayerKind;
	close: () => void;
	/** The element of a modal or panel: what is inside it is on top. */
	element?: () => Element | null;
	/** A popup opened over a modal is inside it (nothing else takes input then) and goes with it. */
	owner?: Entry;
}

/** The modal a popup opened now belongs to: the topmost layer that is not a popup, if it is a modal. */
function ownerModal(): Entry | undefined {
	for (let i = stack.length - 1; i >= 0; i--) {
		const entry = stack[i]!;
		if (entry.kind === 'popup') continue;
		return entry.kind === 'modal' ? entry : undefined;
	}
	return undefined;
}

/**
 * The stack is a plain array. As `$state` it lost entries: a layer that opens while another one closes
 * in the same update (Ctrl K → Enter closes the palette and opens the order panel) was dropped by the
 * closing one, whose teardown read the stack from before the opening. `changed` only makes the getters
 * reactive; nothing reads it to change the stack.
 */
let stack: Entry[] = [];
let changed = $state.raw<Entry[]>([]);
let listening = false;

function setStack(next: Entry[]) {
	stack = next;
	changed = next;
}

// В процессе закрытия вложенного окна стек может измениться до всплытия того же события.
const escapeOwner = new WeakMap<KeyboardEvent, Entry>();
function captureEscape(e: KeyboardEvent) {
	if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
	const top = stack.at(-1);
	if (!top) return;
	if (e.repeat) {
		e.preventDefault();
		e.stopPropagation();
		return;
	}
	escapeOwner.set(e, top);
}

function onKeydown(e: KeyboardEvent) {
	// A bits-ui layer that handled this Escape calls preventDefault (it may already be gone from the
	// stack by now); Escape during IME input cancels the composition.
	if (e.key !== 'Escape' || e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
	const top = stack[stack.length - 1];
	// bits-ui closes popups and modals itself; only panels are ours to close.
	if (top?.kind === 'panel' && escapeOwner.get(e) === top) top.close();
}

/** Stack of open overlays: tells hotkeys to stand down and closes the top panel on Esc. */
export const layers = {
	dismissPopups() {
		for (const entry of [...stack].reverse()) {
			if (entry.kind !== 'popup') break;
			entry.close();
		}
	},
	/** `element`: of a modal or a panel, read when needed (it may render after the layer opens). */
	open(kind: LayerKind, close: () => void, element?: () => Element | null): () => void {
		if (!listening) {
			window.addEventListener('keydown', captureEscape, true);
			window.addEventListener('keydown', onKeydown);
			listening = true;
		}
		const entry: Entry = { kind, close, element };
		if (kind === 'popup') entry.owner = ownerModal();
		setStack([...stack, entry]);
		// A closed modal takes its popups with it: its content (and their teardown) may stay a frame
		// longer while it goes, and the page should not wait for that (N right after «Принять»).
		return () => setStack(stack.filter((x) => x !== entry && x.owner !== entry));
	},
	/**
	 * An open tooltip takes Esc for itself (bits-ui prevents it): the panel under it closes as well, so one Esc
	 * is enough. Popups and modals keep their own Esc.
	 */
	escapeFromTooltip(e: KeyboardEvent): void {
		if (e.isComposing) return;
		const top = stack[stack.length - 1];
		if (top?.kind === 'panel') top.close();
	},
	/**
	 * Whether input of the whole page (a paste, a drop) belongs to `node`: it is inside the topmost modal
	 * or panel, or none is open. Popups float over their layer and do not count; a modal or panel that
	 * does not tell its element keeps the input from everything under it.
	 */
	takesInput(node: Node): boolean {
		for (let i = stack.length - 1; i >= 0; i--) {
			const entry = stack[i]!;
			if (entry.kind === 'popup') continue;
			return entry.element?.()?.contains(node) ?? false;
		}
		return true;
	},
	/** Оставшееся окно или панель, куда можно вернуть фокус. */
	focusSurface(exclude?: Element | null): HTMLElement | null {
		for (let i = stack.length - 1; i >= 0; i--) {
			const root = stack[i]?.element?.();
			if (root instanceof HTMLElement && root.isConnected && root !== exclude) return root;
		}
		return null;
	},
	get topKind(): LayerKind | null {
		void changed;
		return stack[stack.length - 1]?.kind ?? null;
	},
	get blocking(): boolean {
		void changed;
		const k = stack[stack.length - 1]?.kind;
		return k === 'popup' || k === 'modal';
	}
};
