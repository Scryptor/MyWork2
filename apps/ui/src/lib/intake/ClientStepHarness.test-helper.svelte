<script lang="ts">
	import { untrack } from 'svelte';
	import { Tooltip } from 'bits-ui';
	import ClientStep from './ClientStep.svelte';
	import { emptyDraft, missingRequired, toNewOrder } from './draft.js';

	let {
		phone = '',
		defaultCountry,
		manual = false,
		clientId = null
	}: {
		defaultCountry?: string;
		phone?: string;
		manual?: boolean;
		clientId?: number | null;
	} = $props();
	let draft = $state({
		...emptyDraft(
			{
				currency_symbol: '₽',
				phone_country: 'RU',
				master_percent: 40,
				diagnostics_overdue_days: 3,
				ready_stale_days: 14,
				default_warranty: '30 дней',
				intake_required_fields: false,
				show_partner_order_number: true,
				issue_required: [],
				default_service_point_id: null,
				default_master_user_id: null,
				firm_name: '',
				firm_phone: '',
				firm_details: '',
				firm_legal_details: '',
				firm_links: [],
				status_url: '',
				intake_terms: '',
				intake_terms_formatted: false,
				issue_terms: '',
				issue_terms_formatted: false,
				client_part_warranty: 'Условия сервиса.',
				timezone: 'UTC'
			},
			[]
		),
		phones: [{ phone: untrack(() => phone), note: '' }],
		clientId: untrack(() => clientId),
		newClient: untrack(() => manual)
	});
</script>

<Tooltip.Provider>
	<ClientStep
		{defaultCountry}
		bind:draft
		missingContact={missingRequired(draft, false, defaultCountry).includes('contact')}
		sources={[]}
		errors={{}}
	/>
</Tooltip.Provider>
<output data-testid="client">{JSON.stringify(toNewOrder(draft, null).client)}</output>
