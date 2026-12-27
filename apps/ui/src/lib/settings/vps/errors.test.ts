// @vitest-environment node
import { expect, it } from 'vitest';
import { issueText } from './errors.js';

it.each([
	['verify', 'не удалось проверить сертификат TLS. Сверьте адрес и центр сертификации.'],
	['expired', 'сертификат не действует на дату этого компьютера.'],
	['interrupted', 'связь прервалась при проверке сертификата. Повторите проверку.']
])('объясняет причину ошибки TLS с кодом %s', (code, text) => {
	const message = issueText({
		stage: 'tls',
		code,
		resource: '192.0.2.1:8443',
		source: 'workstation',
		checked_at: 0,
		expected: null,
		actual: null
	});
	expect(message).toContain(text);
});
