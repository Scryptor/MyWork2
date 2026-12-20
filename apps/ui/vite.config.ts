import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { svelteTesting } from '@testing-library/svelte/vite';

export default defineConfig({
	resolve: {
		alias: { $api: fileURLToPath(new URL('../../crates/mw-api/bindings', import.meta.url)) }
	},
	plugins: [
		sveltekit({
			version: { pollInterval: 15 * 60_000 },
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			adapter: adapter({ fallback: 'index.html', pages: 'build', assets: 'build' })
		}),
		{
			// Два модуля PDF417 имеют собственную лицензию GPL с Classpath Exception.
			// Проверяем состав выходных файлов до публикации независимо от минификации.
			name: 'check-zxing-licenses',
			apply: 'build',
			generateBundle(_, bundle) {
				for (const chunk of Object.values(bundle)) {
					if (chunk.type !== 'chunk') continue;
					for (const id of chunk.moduleIds) {
						const path = id.replaceAll('\\', '/');
						if (
							path.includes('/@zxing/library/') &&
							/\/core\/util\/(ByteArray)?OutputStream\.js\b/.test(path)
						) {
							this.error(`Недопустимая лицензия модуля в ${chunk.fileName} — ${path}`);
						}
					}
				}
			}
		},
		svelteTesting()
	],
	server: {
		proxy: { '/api': { target: process.env.MW_API_URL ?? 'http://127.0.0.1:8080', ws: true } }
	},
	test: {
		environment: 'jsdom',
		css: { include: [/\.css\?raw/] },
		setupFiles: ['src/test-setup.ts'],
		include: ['src/**/*.test.ts', 'scripts/**/*.test.ts'],
		expect: { requireAssertions: true }
	}
});
