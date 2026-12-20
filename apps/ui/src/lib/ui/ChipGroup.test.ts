import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import Harness from './FieldHarness.test-helper.svelte';

const options = ['Чехол', 'Зарядка'];

describe('ChipGroup', () => {
	it('click toggles a chip', async () => {
		render(Harness, { kind: 'chips', options });
		const chip = screen.getByRole('button', { name: 'Чехол' });
		await userEvent.click(chip);
		expect(chip).toHaveAttribute('aria-pressed', 'true');
		expect(screen.getByTestId('out')).toHaveTextContent('["Чехол"]');
		await userEvent.click(chip);
		expect(chip).toHaveAttribute('aria-pressed', 'false');
		expect(screen.getByTestId('out')).toHaveTextContent('[]');
	});
});
