import { getSettings } from '#lib/api/catalogs.js';

/** Вкладка могла оставаться открытой, пока на другом рабочем месте сменили страну.
 * Обновляем только подсказку для пустых строк. У начатой строки есть собственный выбор. */
export class PhoneDefault {
	#fetched = $state.raw<{ country?: string }>();
	#revision = 0;
	#initial: () => string | undefined;

	constructor(initial: () => string | undefined) {
		this.#initial = initial;
	}

	get country(): string | undefined {
		return this.#fetched ? this.#fetched.country : this.#initial();
	}

	async refresh(reopen = false): Promise<void> {
		if (reopen) this.#fetched = undefined;
		const revision = ++this.#revision;
		try {
			const settings = await getSettings();
			if (revision === this.#revision) this.#fetched = { country: settings.phone_country };
		} catch {
			// Если связь прервалась, ввод остаётся доступным с последней известной настройкой.
		}
	}
}
