<script lang="ts">
	import { openUrl } from '@tauri-apps/plugin-opener';
	import { onMount } from 'svelte';
	import { Plug } from '$lib/components/icons';
	import { methods } from '$lib/modules/audio/methods';
	import type { WindowsVirtualCableStatus } from '$lib/modules/audio/types';

	let status = $state<WindowsVirtualCableStatus | null>(null);
	let checking = $state(true);
	let issue = $state<string | null>(null);

	const needsRestart = $derived(status?.state === 'rebootRequired' || status?.state === 'removalPendingReboot');
	const incomplete = $derived(status?.state === 'partial');
	const ready = $derived(!!status?.usable && !!status.renderEndpointName && !!status.captureEndpointName);

	function errorMessage(value: unknown): string | null {
		if (!value || typeof value !== 'object' || !('message' in value)) return null;
		return typeof value.message === 'string' && value.message.trim() ? value.message : null;
	}

	async function loadStatus(showLoading = status === null) {
		checking = showLoading;
		try {
			status = await methods.windowsVirtualCableStatus();
			issue = null;
		} catch (error) {
			issue = errorMessage(error) ?? 'Splitwave could not check the Windows virtual microphone status.';
		} finally {
			checking = false;
		}
	}

	async function learnAboutVbCable() {
		try {
			await openUrl('https://vb-cable.com/');
		} catch {
			issue = 'Splitwave could not open the VB-Audio website.';
		}
	}

	onMount(() => {
		void loadStatus();
		const onFocus = () => void loadStatus(false);
		window.addEventListener('focus', onFocus);
		return () => window.removeEventListener('focus', onFocus);
	});
</script>

<section class="flex max-w-3xl flex-col gap-4 rounded-2xl bg-neutral-200 p-5">
	<div class="flex items-start gap-4">
		<div class="flex size-10 shrink-0 items-center justify-center rounded-xl bg-neutral-300">
			<Plug class={['size-5', ready ? 'text-emerald-600 dark:text-emerald-400' : needsRestart || incomplete ? 'text-amber-600' : 'text-neutral-800']} />
		</div>
		<div class="flex min-w-0 flex-1 flex-col gap-1">
			<h2 class="font-medium text-theme">VB-CABLE virtual microphone</h2>
			{#if checking}
				<p class="text-xs text-neutral-900">Checking Windows audio...</p>
			{:else if status?.state === 'installedExternal'}
				<p class="text-xs text-neutral-900">Installed outside Splitwave</p>
			{:else if status?.state === 'unknownOwnership'}
				<p class="text-xs text-neutral-900">Installed, ownership could not be verified</p>
			{:else if ready}
				<p class="text-xs text-emerald-700 dark:text-emerald-300">Ready</p>
			{:else if needsRestart}
				<p class="text-xs text-amber-700 dark:text-amber-300">Restart Windows to finish setup</p>
			{:else if incomplete}
				<p class="text-xs text-amber-700 dark:text-amber-300">Installation incomplete</p>
			{:else if status?.state === 'notInstalled'}
				<p class="text-xs text-neutral-900">Not installed</p>
			{:else}
				<p class="text-xs text-neutral-900">Status unavailable</p>
			{/if}
		</div>
		{#if !checking && (issue || needsRestart || incomplete || status?.state === 'unknownOwnership')}
			<button type="button" class="button-main primary rounded-lg" onclick={() => loadStatus(true)}>Check again</button>
		{/if}
	</div>

	{#if ready}
		<div class="grid gap-2 rounded-xl bg-neutral-100 p-3 sm:grid-cols-2">
			<div class="flex flex-col gap-0.5">
				<span class="text-[10px] font-semibold tracking-wide text-neutral-800 uppercase">Speaker output</span>
				<span class="font-mono text-xs text-theme">{status?.renderEndpointName}</span>
			</div>
			<div class="flex flex-col gap-0.5">
				<span class="text-[10px] font-semibold tracking-wide text-neutral-800 uppercase">Microphone input</span>
				<span class="font-mono text-xs text-theme">{status?.captureEndpointName}</span>
			</div>
		</div>
	{/if}

	{#if needsRestart}
		<p class="text-xs leading-relaxed text-neutral-1000">
			VB-CABLE is present, but Windows has not exposed both audio endpoints yet. Splitwave checks again when this window regains focus.
		</p>
	{:else if status?.state === 'installedExternal'}
		<p class="text-xs leading-relaxed text-neutral-1000">Splitwave will use this installation without claiming or removing it.</p>
	{:else if status?.state === 'unknownOwnership'}
		<p class="text-xs leading-relaxed text-neutral-1000">The existing driver will be preserved and not changed.</p>
	{:else if incomplete}
		<p class="text-xs leading-relaxed text-neutral-1000">Splitwave found only part of the expected VB-CABLE installation and will not modify it.</p>
	{:else if status?.state === 'notInstalled'}
		<p class="text-xs leading-relaxed text-neutral-1000">
			Install VB-CABLE from VB-Audio. Splitwave checks for it when this window regains focus.
		</p>
	{/if}

	{#if status?.detail}
		<p class="text-xs leading-relaxed text-neutral-900">{status.detail}</p>
	{/if}

	{#if issue}
		<p class="rounded-xl border border-red-500/30 bg-red-500/10 px-3 py-2.5 text-xs leading-relaxed text-red-700 dark:text-red-300">{issue}</p>
	{/if}

	<div class="border-t border-neutral-300 pt-3 text-xs leading-relaxed text-neutral-900">
		The origin of VB-CABLE :
		<button type="button" class="text-blue-600 underline-offset-2 hover:underline" onclick={learnAboutVbCable}>www.vb-cable.com</button>. VB-CABLE is a
		donationware, all participations are welcome.
	</div>
</section>
