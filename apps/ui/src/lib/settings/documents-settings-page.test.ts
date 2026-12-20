import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import Page from './DocumentsSettingsHarness.test-helper.svelte';

const updateSettings = vi.hoisted(() => vi.fn());
const openPreview = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/catalogs.js', () => ({ updateSettings }));
vi.mock('#lib/api/logo.js', () => ({ getLogoInfo: async () => null }));
vi.mock('#lib/print/print.svelte.js', () => ({
	documentName: (kind: string) => kind,
	openPreview
}));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: () => true,
		settings: { firm_links: [], firm_phone: '', status_url: '' },
		refreshCatalogs: async () => {}
	}
}));

afterEach(() => {
	vi.clearAllMocks();
	toast.clear();
});

it.each([true, false])(
	'открывает образец и предупреждает только при отказе сохранения, успех — %s',
	async (ok) => {
		if (ok) updateSettings.mockResolvedValue({});
		else updateSettings.mockRejectedValue(new ApiError(0, 'network', 'Нет связи', null));
		render(Page);
		await fireEvent.input(screen.getByRole('textbox', { name: 'Телефон сервиса' }), {
			target: { value: '123' }
		});
		await fireEvent.click(screen.getByRole('button', { name: 'Образец: intake_act' }));
		await waitFor(() => expect(openPreview).toHaveBeenCalledWith('intake_act', {}));
		expect(updateSettings).toHaveBeenCalledWith({ firm_phone: '123' });
		expect(toast.items.map((t) => t.message)).toEqual(
			ok ? [] : ['В образце — сохранённые настройки: последние изменения не сохранены (Нет связи)']
		);
	}
);
