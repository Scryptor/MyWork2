import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import NetworkAddress from './NetworkAddress.svelte';

const choices = (addresses: string[]) => addresses.map((value) => ({ value, label: value }));

it('показывает единственный IP и объясняет, как телефон найдёт компьютер', () => {
	const ip = '10.20.30.40';
	render(NetworkAddress, { options: choices([ip]), value: ip, device: 'phone' });
	expect(screen.getByText(ip)).toBeVisible();
	expect(screen.getByText(/IP-адрес.*этого компьютера/)).toBeVisible();
	expect(screen.getByText(/уже выбран/)).toBeVisible();
	expect(screen.queryByRole('radio')).toBeNull();
	expect(screen.queryByText(/порт/i)).toBeNull();
});

it('для второго компьютера сохраняет порт в каждом варианте и объясняет цифры', async () => {
	const user = userEvent.setup();
	const addresses = ['192.168.37.5:8444', '10.9.4.2:8444'];
	render(NetworkAddress, { options: choices(addresses), value: null, device: 'computer' });
	const options = screen.getAllByRole('radio');
	expect(options).toHaveLength(2);
	for (const address of addresses) {
		const option = screen.getByRole('radio', { name: address });
		expect(option).not.toBeChecked();
		expect(option).toHaveAttribute('value', address);
	}
	expect(screen.getByText(/192\.168\.37.*подсказка/)).toBeVisible();
	expect(screen.getByText(/8444.*порт MyWork/)).toBeVisible();
	await user.tab();
	expect(options[0]).toHaveFocus();
	await user.keyboard('{ArrowDown}');
	expect(options[1]).toBeChecked();
	await user.click(screen.getByText(addresses[0]!));
	expect(options[0]).toBeChecked();
	expect(options[1]).not.toBeChecked();
	const help = screen.getByRole('button', { name: 'Где посмотреть IP-адрес второго компьютера?' });
	expect(help).toHaveAttribute('aria-expanded', 'false');
	await user.click(help);
	expect(screen.getByText(/Windows/)).toBeVisible();
	expect(screen.getByText(/Mac/)).toBeVisible();
	expect(screen.getByText(/VPN/)).toBeVisible();
});

it('на шаге телефона показывает пример из его сети и сохраняет выбор во время проверки', async () => {
	const addresses = ['10.8.12.45', '192.168.0.4'];
	render(NetworkAddress, {
		options: choices(addresses),
		value: addresses[1]!,
		device: 'phone',
		disabled: true
	});
	expect(screen.getByText(/10\.8\.12.*подсказка/)).toBeVisible();
	expect(screen.getByRole('radio', { name: '192.168.0.4' })).toBeChecked();
	expect(screen.getByRole('radio', { name: '10.8.12.45' })).toBeDisabled();
	await userEvent.click(screen.getByRole('button', { name: 'Где посмотреть IP-адрес телефона?' }));
	expect(screen.getByText(/iPhone/)).toBeVisible();
	expect(screen.getByText(/Android/)).toBeVisible();
	expect(screen.queryByText(/Windows/)).toBeNull();
});

it('показывает подсеть по адресу, без схемы и подсказки для разных портов', () => {
	render(NetworkAddress, {
		options: [
			{ value: 'http://192.168.10.8:8080', label: 'Сеть 1' },
			{ value: 'https://192.168.10.8:8443', label: 'Сеть 2' }
		],
		value: null,
		device: 'phone'
	});
	expect(screen.getByText(/например 192\.168\.10\./)).toBeVisible();
	expect(screen.queryByText(/порт MyWork/)).toBeNull();
	expect(screen.getByRole('radio', { name: 'Сеть 2' })).toHaveAttribute(
		'value',
		'https://192.168.10.8:8443'
	);
});
