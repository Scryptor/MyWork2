<!-- В приложении окружение подсказок задаёт корневой компонент. -->
<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import IssueDialog from './IssueDialog.svelte';

	let props: ComponentProps<typeof IssueDialog> = $props();
</script>

<Tooltip.Provider>
	<IssueDialog {...props} />
</Tooltip.Provider>
