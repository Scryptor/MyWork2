// Подключаем очистку компонентов и проверки DOM только в браузерном окружении.
if (typeof document !== 'undefined') {
	await import('@testing-library/jest-dom/vitest');
	await import('@testing-library/svelte/vitest');
}

export {};
