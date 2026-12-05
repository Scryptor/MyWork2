<script lang="ts">
	import DateTimeInput from './DateTimeInput.svelte';

	let { value = $bindable(null) }: { value?: string | null } = $props();
	let invalid = $state(false);
</script>

<DateTimeInput label="Крайний срок" bind:value bind:invalid />
<output data-testid="value">{JSON.stringify(value)}</output>
<output data-testid="invalid">{String(invalid)}</output>
