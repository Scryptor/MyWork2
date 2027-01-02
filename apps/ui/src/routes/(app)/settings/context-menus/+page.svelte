<script lang="ts">
	import { page } from '$app/state';
	import { app } from '#lib/app/context.svelte.js';
	import Editor from '#lib/context-menu/Editor.svelte';
</script>

{#key app.me.user_id}
	<Editor
		userId={app.me.user_id}
		statuses={app.statuses}
		requested={page.url.searchParams.get('section')}
	/>
{/key}
