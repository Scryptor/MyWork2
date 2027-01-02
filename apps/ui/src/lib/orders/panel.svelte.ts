import { pushRecent } from '#lib/app/recent.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import type { DocumentKind } from '$api/DocumentKind';

export type PanelAction =
	| { kind: 'issue' | 'comment' | 'prepay' | 'pay' | 'parts' | 'resume' | 'warranty' | 'delete' }
	| { kind: 'status'; statusId: number; version?: number }
	| { kind: 'print' | 'pdf' | 'preview'; document: DocumentKind };

export interface PanelOptions {
	action?: PanelAction;
	/** Сразу открыть обращение по гарантии для выбранного заказа. */
	warranty?: boolean;
	/** The numbers of the list the order was opened from, as they are now: ‹ › and ↑↓ go along them. */
	neighbors?: () => number[];
	/** Where «Назад» of the panel leads, when it was opened from another screen. */
	back?: { label: string; href: string };
}

/** Asked before the panel leaves its order: true lets it go, false keeps it (a save failed). */
export type LeaveGuard = () => Promise<boolean>;

/**
 * The order panel of the `(app)` layout: it opens from any screen (the list, Ctrl K, the scanner).
 * The panel itself reads `id`, sets the guard and calls `close` and `next`. Without a guard every
 * change happens at once; with one, leaving an order waits for it.
 */
class OrderPanel {
	action = $state.raw<PanelAction | null>(null);
	#actionRevision = 0;
	id = $state<number | null>(null);
	expanded = $state(false);
	warrantyFor = $state<number | null>(null);
	back = $state.raw<PanelOptions['back'] | null>(null);
	#neighbors: (() => number[]) | undefined;
	#guard: LeaveGuard | null = null;
	/** The order of the full card on screen: it has its own editor there. */
	#card: number | null = null;

	/** Смена страницы отменяет и ожидание открытия, и команду, уже ждущую сохранения. */
	cancelAction(): void {
		this.#actionRevision++;
		this.action = null;
	}

	actionGuard(): () => boolean {
		const revision = this.#actionRevision;
		return () => revision === this.#actionRevision;
	}

	/** The panel saves its order before another one is shown or the panel closes; returns the removal. */
	guard(fn: LeaveGuard): () => void {
		this.#guard = fn;
		return () => {
			if (this.#guard === fn) this.#guard = null;
		};
	}

	/** Leaves the open order for `to` (null: closes) once the guard allows; resolves to whether it did. */
	#leave(to: number | null, go: () => void): Promise<boolean> {
		this.cancelAction();
		const active = this.actionGuard();
		const guard = this.#guard;
		if (!guard || this.id === null || this.id === to) {
			go();
			return Promise.resolve(true);
		}
		return guard().then(
			(ok) => {
				if (!active()) return false;
				if (ok) go();
				return ok;
			},
			() => false
		);
	}

	/**
	 * The full card shows this order: the panel does not open it too (two editors of one order would
	 * argue) and makes way for the card instead; returns the removal.
	 */
	cardShows(id: number): () => void {
		this.#card = id;
		if (this.id === id) void this.close();
		return () => {
			if (this.#card === id) this.#card = null;
		};
	}

	open(id: number, opts: PanelOptions = {}): Promise<boolean> {
		if (id === this.#card) return this.close();
		return this.#leave(id, () => {
			this.id = id;
			this.warrantyFor = opts.warranty ? id : null;
			this.action = opts.action ?? null;
			this.back = opts.back ?? null;
			this.#neighbors = opts.neighbors;
			pushRecent(id);
		});
	}

	close(): Promise<boolean> {
		return this.#leave(null, () => this.#shut());
	}

	#shut(): void {
		this.id = null;
		this.expanded = false;
		this.warrantyFor = null;
		this.back = null;
		this.#neighbors = undefined;
	}

	/** The user signed out: no order is open, no guard or card is left from their screens. */
	reset(): void {
		this.cancelAction();
		this.#shut();
		this.#guard = null;
		this.#card = null;
	}

	#neighbor(dir: 1 | -1): number | undefined {
		if (this.id === null || !this.#neighbors) return undefined;
		const list = this.#neighbors();
		const at = list.indexOf(this.id);
		return at < 0 ? undefined : list[at + dir];
	}

	/** Is there a neighbouring order in this direction. */
	hasNext(dir: 1 | -1): boolean {
		return this.#neighbor(dir) !== undefined;
	}

	/** The neighbouring order of the list, if there is one. */
	next(dir: 1 | -1): Promise<boolean> {
		const target = this.#neighbor(dir);
		if (target === undefined) return Promise.resolve(false);
		// The card behind shows that order: the panel makes way for it, as in `open`.
		if (target === this.#card) return this.close();
		return this.#leave(target, () => {
			// Counted again: the list or the order may have changed while the guard was saving.
			const id = this.#neighbor(dir);
			if (id === undefined) return;
			if (id === this.#card) return this.#shut();
			this.id = id;
			this.warrantyFor = null;
			this.action = null;
			pushRecent(id);
		});
	}
}

export const orderPanel = new OrderPanel();

onSessionReset(() => orderPanel.reset());
