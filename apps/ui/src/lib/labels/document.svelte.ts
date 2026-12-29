import { SvelteSet } from 'svelte/reactivity';
import {
	EditorHistory,
	makeLayer,
	moveBox,
	type Layout,
	type Layer,
	type Kind,
	type Box
} from './editor.js';
import { editorSpec, paperSize } from './forms.js';
import type { LabelProfile } from '$api/LabelProfile';
import type { LabelImage } from '$api/LabelImage';
/** История остаётся открытой при переходе в другую вкладку раздела. */
export class LabelDocument {
	readonly invalidFields = new SvelteSet<string>();
	#history: EditorHistory;
	value = $state.raw<Layout>() as Layout;
	selected = $state(-1);
	undoable = $state(false);
	redoable = $state(false);
	#original = $state.raw<Layout>() as Layout;
	get current() {
		return this.value.layers[this.selected];
	}
	get dirty() {
		return this.value !== this.#original;
	}
	get spec() {
		return editorSpec(this.value);
	}
	constructor(layout: Layout) {
		this.#history = new EditorHistory(layout);
		this.#original = layout;
		this.#sync();
	}
	#sync() {
		this.value = this.#history.value;
		this.selected = this.#history.selected;
		this.undoable = this.#history.canUndo;
		this.redoable = this.#history.canRedo;
	}
	select(i: number) {
		this.#history.select(i);
		this.#sync();
	}
	saved() {
		this.#original = this.value;
	}
	reset(layout: Layout, dirty = false) {
		this.#history = new EditorHistory(layout);
		if (!dirty) this.#original = layout;
		this.#sync();
	}
	add(kind: Kind, extra: Partial<Layer> = {}) {
		this.#history.add({ ...makeLayer(kind, this.value), ...extra });
		this.#sync();
	}
	image(pic: LabelImage) {
		const w = Math.min(this.value.width * 0.8, (this.value.height * 0.8 * pic.width) / pic.height);
		const h = (w * pic.height) / pic.width;
		this.add('image', {
			x: (this.value.width - w) / 2,
			y: (this.value.height - h) / 2,
			w,
			h,
			src: pic.id,
			ratio: pic.width / pic.height
		});
	}
	update(patch: Partial<Layer>, coalesce?: string) {
		this.#history.update(patch, coalesce);
		this.#sync();
	}
	moveBy(dx: number, dy: number) {
		if (this.current) this.update(moveBox(this.value, this.current, dx, dy, false));
	}
	resize(p: LabelProfile) {
		const size = paperSize(p, this.value.width < this.value.height);
		if (size.width === this.value.width && size.height === this.value.height) return;
		this.#history.resize(size);
		this.#sync();
	}
	turn() {
		this.#history.turn();
		this.#sync();
	}
	move(step: number) {
		this.#history.move(step);
		this.#sync();
	}
	duplicate() {
		this.#history.duplicate();
		this.#sync();
	}
	remove() {
		this.#history.remove();
		this.#sync();
	}
	undo() {
		this.#history.undo();
		this.#sync();
	}
	redo() {
		this.#history.redo();
		this.#sync();
	}
	start() {
		this.#history.dragStart();
	}
	drag(patch: Partial<Box>) {
		this.#history.drag(patch);
		this.#sync();
	}
	stop(cancel = false) {
		this.#history.dragEnd(cancel);
		this.#sync();
	}
}
