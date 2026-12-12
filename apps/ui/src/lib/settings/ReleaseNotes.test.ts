import { render, screen } from '@testing-library/svelte';
import { expect, it } from 'vitest';
import ReleaseNotes from './ReleaseNotes.svelte';
import { releasePage } from '#lib/platform/updates.js';

it('показывает заголовки, список, выделение и код, не запускает HTML и ссылки из заметок', () => {
	const notes =
		'## Печать\n\n- **Сумма** в акте\n- Поле `total`\n<script>alert(1)</script>\n[Внешняя](javascript:window.close())\n![Картинка](https://example.test/a.png)';
	const view = render(ReleaseNotes, { notes });
	expect(screen.getByRole('heading', { name: 'Печать' })).toBeVisible();
	expect(screen.getAllByRole('listitem')).toHaveLength(2);
	expect(screen.getByText('Сумма').tagName).toBe('STRONG');
	expect(screen.getByText('total').tagName).toBe('CODE');
	expect(view.container.querySelector('script,img,a')).toBeNull();
});

it('открывает только страницу выпуска проекта', () => {
	const root = 'https://github.com/Scryptor/MyWork2/releases';
	expect(releasePage(root + '/tag/v0.1.0-rc.2')).toBe(root + '/tag/v0.1.0-rc.2');
	for (const bad of [
		'javascript:window.close()',
		'https://example.test/',
		root + '/tag/../other'
	]) {
		expect(releasePage(bad)).toBe(root);
	}
});
