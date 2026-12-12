<script lang="ts">
	import { app } from '#lib/app/context.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Network from '#lib/settings/Network.svelte';
</script>

<h1>{ru.settings.network}</h1>
<Network
	settings
	manage={app.can('settings_manage') && app.can('users_manage')}
	openMode={app.me.open_mode}
/>

<style>
	h1 {
		margin: 0;
		font-size: var(--text-xl);
		font-weight: 600;
	}
</style>
