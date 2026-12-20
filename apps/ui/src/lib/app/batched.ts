/** Серия вызовов запускает одно обновление через wait мс от первого события. */
export function batched(run: () => void, wait = 300) {
	let timer: ReturnType<typeof setTimeout> | undefined;
	return {
		call() {
			if (timer !== undefined) return;
			timer = setTimeout(() => {
				timer = undefined;
				run();
			}, wait);
		},
		cancel() {
			clearTimeout(timer);
			timer = undefined;
		}
	};
}
