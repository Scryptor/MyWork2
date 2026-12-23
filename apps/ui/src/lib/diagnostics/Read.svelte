<script lang="ts" generics="T">
	import type { Snippet } from 'svelte';
	import { errorReason } from '#lib/api/client.js';
	import { lostAccess } from './inbox.svelte.js';
	import { ru } from '#lib/i18n/ru.js';
	import Callout from '#lib/ui/Callout.svelte';
	import Button from '#lib/ui/Button.svelte';
	import Spinner from '#lib/ui/Spinner.svelte';

	let { load, children }: { load: (signal: AbortSignal) => Promise<T>; children: Snippet<[T]> } =
		$props();
	let result = $state.raw<{ data: T } | { error: string } | null>(null);
	let refresh = $state(0);

	$effect(() => {
		void refresh;
		result = null;
		const controller = new AbortController();
		const { signal } = controller;
		load(signal).then(
			(data) => {
				if (!signal.aborted) result = { data };
			},
			(error) => {
				if (!signal.aborted && !lostAccess(error)) result = { error: errorReason(error) };
			}
		);
		return () => controller.abort();
	});
</script>

{#if !result}
	<Spinner />
{:else if 'error' in result}
	<Callout tone="danger"
		>{result.error}
		{#snippet actions()}<Button size="sm" onclick={() => refresh++}>{ru.common.retry}</Button
			>{/snippet}
	</Callout>
{:else}
	{@render children(result.data)}
{/if}
