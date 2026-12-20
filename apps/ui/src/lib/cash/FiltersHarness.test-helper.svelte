<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import { createListFilter } from '#lib/app/list-filter.svelte.js';
	import { clearFilters, viewFromSearch, viewToSearch, type CashView } from './view.js';
	import Filters from './Filters.svelte';

	let { onview }: { onview: (v: CashView) => void } = $props();
	let view = $state.raw(viewFromSearch(new URLSearchParams(), null));
	function send(next: CashView) {
		view = viewFromSearch(new URLSearchParams(viewToSearch(next)), null);
		onview(view);
	}
	const filter = createListFilter({
		query: () => view.search ?? '',
		send: (value) => send({ ...view, search: value })
	});
	function change(fn: (v: CashView) => CashView) {
		filter.cancel();
		send(fn({ ...view, search: filter.text || undefined }));
	}
	function reset() {
		filter.cancel();
		filter.text = '';
		send(clearFilters(view));
	}
</script>

<Tooltip.Provider>
	<Filters {view} {filter} book={null} onchange={change} onreset={reset} />
</Tooltip.Provider>
