import { uploadLabelImage, discardLabelImage } from '#lib/api/labels.js';
import { sessionGuard } from '#lib/orders/write-context.js';
import type { LabelSpec } from '$api/LabelSpec';
import type { Layout } from './editor.js';
export const photoAccept = 'image/png,image/jpeg,.png,.jpg,.jpeg';
export function validatePhoto(photo: Blob) {
	if (photo.size === 0 || photo.size > 10 * 1024 * 1024)
		throw new Error('Выберите PNG или JPEG размером до 10 МБ');
}
export class Images {
	#same = sessionGuard();
	#created = new Set<string>();
	#closed = false;
	async upload(photo: File) {
		validatePhoto(photo);
		if (this.#closed || !this.#same()) throw new Error('Откройте раздел заново');
		const image = await uploadLabelImage(photo);
		if (!this.#same()) throw new Error('Сотрудник сменился');
		if (image.created) this.#created.add(image.id);
		if (this.#closed) {
			this.dispose();
			throw new Error('Редактор закрыт');
		}
		return image;
	}
	keep(spec: LabelSpec) {
		if (spec.template === 'image') this.#created.delete(String(spec.values.image));
		if (spec.template === 'editor')
			for (const layer of (spec.values.layout as Layout).layers)
				if (layer.src) this.#created.delete(layer.src);
	}
	dispose() {
		this.#closed = true;
		if (this.#same()) for (const id of this.#created) void discardLabelImage(id).catch(() => {});
		this.#created.clear();
	}
}
