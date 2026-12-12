<!-- В приложении окружение подсказок задаёт корневой компонент. -->
<script lang="ts">
	import { Tooltip } from 'bits-ui';
	import type { ComponentProps } from 'svelte';
	import DocumentPreview from './DocumentPreview.svelte';

	let props: ComponentProps<typeof DocumentPreview> = $props();
</script>

<Tooltip.Provider>
	<DocumentPreview {...props} />
</Tooltip.Provider>
