import type { LabelPreview } from '$api/LabelPreview';
import type { LabelRequest } from '$api/LabelRequest';
import { previewLabel, labelPreviewPage } from '#lib/api/labels.js';
import { errorReason } from '#lib/api/client.js';
import { onSessionReset } from '#lib/app/session-reset.js';
import { sessionGuard } from '#lib/orders/write-context.js';

/** Кнопка действует только для подтверждённого снимка текущей формы и сотрудника. */
export class Preview {
	page = $state.raw<LabelPreview | null>(null);
	error = $state('');
	busy = $state(false);
	#printable = $state(false);
	#controller?: AbortController;
	#same = sessionGuard();
	#reset = onSessionReset(() => this.invalidate());
	get canPrint() {
		return (
			!!this.page &&
			this.#printable &&
			!this.busy &&
			!this.error &&
			!this.page.blockers.length &&
			this.#same()
		);
	}
	invalidate(keepImage = false) {
		this.#controller?.abort();
		if (!keepImage) this.page = null;
		this.busy = false;
		this.#printable = false;
		this.error = '';
	}
	dispose() {
		this.#reset();
		this.invalidate();
	}
	async #read(fetchPage: (signal: AbortSignal) => Promise<LabelPreview>, printable: boolean) {
		this.#controller?.abort();
		const controller = (this.#controller = new AbortController());
		this.busy = true;
		this.error = '';
		try {
			const page = await fetchPage(controller.signal);
			if (!controller.signal.aborted && this.#same()) {
				this.page = page;
				this.#printable = printable;
			}
		} catch (e) {
			if (!controller.signal.aborted && this.#same()) {
				this.error = errorReason(e);
				this.page = null;
			}
		} finally {
			if (!controller.signal.aborted) this.busy = false;
		}
	}
	async load(request: LabelRequest) {
		if (this.#same())
			await this.#read((signal) => previewLabel(request, signal), !!request.printer);
	}
	async go(index: number) {
		const page = this.page;
		if (
			this.busy ||
			!page ||
			!Number.isInteger(index) ||
			index < 0 ||
			index >= page.total ||
			!this.#same()
		)
			return;
		await this.#read(
			(signal) => labelPreviewPage({ token: page.token, index }, signal),
			this.#printable
		);
	}
}
