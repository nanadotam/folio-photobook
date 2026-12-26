<script>
  // Pick a look, point at photos, get a laid-out book. Used for a new book and to restyle one that exists.
  import { onMount } from 'svelte';
  import { api, waitJob, pickGooglePhotos } from '../lib/api.svelte.js';
  import { LOOKS, PAGE_SIZES, makeSize, lookPreview, toMM } from '../../shared/geometry.js';
  import PageView from './PageView.svelte';

  let { fresh = false, health = null, size: given = null, bleed = 3, look: current = null, seed: from = 0, name: known = '',
        photos: all = [], used = [], onbuilt, oncreate, onclose } = $props();

  const year = new Date().getFullYear();
  let look = $state(current || 'outside');
  let name = $state(known || String(year));
  let title = $state(''), sub = $state('');
  let preset = $state('a4'), orient = $state('portrait'), cw = $state(21), ch = $state(29.7);
  let sources = $state([]);              // { type, path | folderId, name, photos }
  let link = $state(''), adding = $state(false);
  let which = $state(used.length ? 'used' : 'all');
  let dividers = $state(false), similar = $state(true), density = $state(1);
  let busy = $state(false), err = $state(''), partial = $state(null);

  const size = $derived(!fresh ? given : preset === 'custom' ? { preset: 'custom', w: toMM(cw || 21, 'cm'), h: toMM(ch || 29.7, 'cm'), unit: 'cm' } : makeSize(preset, orient));
  const L = $derived(LOOKS.find((l) => l.id === look));
  const photos = $derived(fresh ? [...new Map(sources.flatMap((s) => s.photos).map((p) => [p.id, p])).values()] : which === 'used' ? used : all);
  const words = $derived({ title: title || undefined, sub: sub || undefined, year });

  onMount(() => { const k = (e) => e.key === 'Escape' && !busy && onclose(); addEventListener('keydown', k); return () => removeEventListener('keydown', k); });

  async function add(get) {
    err = ''; adding = true;
    try {
      const s = await get();
      if (s && !sources.some((x) => (x.path || x.folderId) === (s.path || s.folderId))) sources.push(s);
    } catch (e) { err = e.message; }
    adding = false;
  }
  const addFolder = () => add(async () => {
    const { path } = await api('/api/pick-folder', { method: 'POST' });
    if (!path) return null;
    const r = await api(`/api/local/list?path=${encodeURIComponent(path)}`);
    return { type: 'local', path, name: r.name, photos: r.photos };
  });
  const addDrive = () => add(async () => {
    const r = await api(`/api/drive/list?folder=${encodeURIComponent(link)}`);
    link = '';
    return { type: 'drive', folderId: r.folderId, name: r.name, photos: r.photos };
  });

  let google = $state(false);
  async function addGoogle() {
    err = ''; google = true;
    try {
      const { type, path, name, photos, failed } = await pickGooglePhotos();
      sources.push({ type, path, name, photos });
      if (failed) err = `${failed} of the photos didn’t copy. Choose them again to add them.`;
    } catch (e) { err = e.message; }
    google = false;
  }

  async function finish(built) {
    if (fresh) await oncreate({ name, size, bleed, built, sources: sources.map(({ photos, ...s }) => ({ id: Math.random().toString(36).slice(2, 10), ...s })) });
    else onbuilt(built);
  }
  async function go(empty = false) {
    busy = true; err = ''; partial = null;
    try {
      let built = null;
      if (!empty) {
        const j = await api('/api/autobuild', { method: 'POST', body: { look, size: { w: size.w, h: size.h }, bleed, photos, title, sub, dividers, skip_similar: similar, density, seed: (from || 0) + 1 } });
        built = await waitJob(j.id);
      }
      // Never quietly leave photos out: say so and let them choose.
      if (built?.problems.length) partial = built; else await finish(built);
    } catch (e) { err = e.message; }
    busy = false;
  }
</script>

<div class="modal-bg" onclick={() => !busy && onclose()} role="presentation">
  <div class="modal look" onclick={(e) => e.stopPropagation()} role="presentation">
    <h2 class="display" style="font-size:22px">{fresh ? 'New book' : 'Change the look'}</h2>
    <div class="looks">
      {#each LOOKS as l (l.id)}
        {@const p = lookPreview(l, size, l.id === look ? words : { year })}
        <button class="card" class:on={look === l.id} onclick={() => (look = l.id)}>
          <div class="fan">
            <PageView book={p} page={p.pages[0]} scale={132 / Math.max(size.h, size.w)} />
            <div class="ins">{#each p.pages.slice(1, 3) as x}<PageView book={p} page={x} scale={62 / Math.max(size.h, size.w)} />{/each}</div>
          </div>
          <b>{l.name}</b>
        </button>
      {/each}
    </div>
    <p class="small muted blurb">{L.blurb}</p>

    <div class="cols">
      <div class="col">
        {#if fresh}
          <label class="field"><span>Name</span><input type="text" bind:value={name} /></label>
          <div class="field"><span>Size</span><div class="row">
            <select bind:value={preset}>{#each PAGE_SIZES as s}<option value={s.id}>{s.name}</option>{/each}<option value="custom">Custom size…</option></select>
            {#if preset === 'custom'}<input type="number" step="any" min="2" bind:value={cw} />×<input type="number" step="any" min="2" bind:value={ch} />cm
            {:else}<select bind:value={orient}><option value="portrait">Portrait</option><option value="landscape">Landscape</option></select>{/if}
          </div></div>
        {/if}
        <label class="field"><span>Cover title</span><textarea rows="2" bind:value={title} placeholder={L.title.replace('{year}', year)}></textarea></label>
        <label class="field"><span>Cover small print</span><textarea rows="2" bind:value={sub} placeholder={L.sub}></textarea></label>
      </div>
      <div class="col">
        <div class="field"><span>Photos</span>
          {#if fresh}
            {#each sources as s, i}<div class="row small src"><i class="ph {s.type === 'drive' ? 'ph-google-drive-logo' : 'ph-folder'}"></i><span class="grow">{s.name}</span><span class="muted">{s.photos.length}</span><button class="icon" title="Remove" onclick={() => sources.splice(i, 1)}><i class="ph ph-x"></i></button></div>{/each}
            <button class="btn sm ghost" onclick={addFolder} disabled={adding}><i class="ph ph-folder-plus"></i> Folder on this Mac</button>
            {#if health?.googlePhotos}<button class="btn sm ghost" onclick={addGoogle}><i class="ph ph-google-photos-logo"></i> {google ? 'Waiting for Google Photos… (click to start over)' : 'Google Photos'}</button>{/if}
            {#if health?.driveKey}<form class="row" onsubmit={(e) => { e.preventDefault(); if (link) addDrive(); }}><input type="text" bind:value={link} placeholder="Or paste a Google Drive folder link" /><button class="btn sm ghost" disabled={!link || adding}>Add</button></form>{/if}
          {:else}
            <div class="seg"><button class:on={which === 'used'} disabled={!used.length} onclick={() => (which = 'used')}>In the book now · {used.length}</button><button class:on={which === 'all'} onclick={() => (which = 'all')}>Everything in the library · {all.length}</button></div>
          {/if}
        </div>
        <div class="field"><span>Pages</span><div class="seg">{#each [[0.65, 'Airy'], [1, 'As designed'], [1.6, 'Packed']] as [v, n]}<button class:on={density === v} onclick={() => (density = v)}>{n}</button>{/each}</div></div>
        <label class="row small"><input type="checkbox" bind:checked={similar} /> Skip near-identical shots, keep the sharpest</label>
        <label class="row small"><input type="checkbox" bind:checked={dividers} /> Divider page for each month</label>
      </div>
    </div>

    {#if partial}<div class="row small" style="background:#fff;padding:10px"><span class="grow">{partial.problems.length} photo{partial.problems.length > 1 ? 's' : ''} couldn’t be read, usually because the connection dropped. First one: {partial.problems[0]}</span><button class="btn sm ghost" onclick={() => finish(partial)}>Use the book without them</button><button class="btn sm" onclick={() => go()}>Try again</button></div>{/if}
    {#if err}<p class="small" style="color:#9c2b1f;margin:0">{err}</p>{/if}
    {#if !fresh}<p class="small muted" style="margin:0">This replaces every page, including words and crops you changed. Undo brings them back.</p>{/if}
    <div class="row"><span class="grow"></span><button class="btn ghost" onclick={onclose} disabled={busy}>Cancel</button>
      {#if fresh}<button class="btn ghost" onclick={() => go(true)} disabled={busy}>Start empty</button>{/if}
      <button class="btn" onclick={() => go()} disabled={busy || !photos.length}><i class="ph ph-magic-wand"></i> {busy ? 'Building…' : fresh ? `Build from ${photos.length} photos` : look === current ? 'Shuffle' : 'Apply look'}</button></div>
  </div>
</div>

<style>
  .look { width: min(980px, 95vw); }
  .looks { display: grid; grid-template-columns: repeat(5, 1fr); gap: 10px; }
  .card { border: 1px solid transparent; background: none; padding: 10px 6px; cursor: pointer; display: grid; gap: 10px; justify-items: center; font-size: 12px; }
  .card:hover { border-color: var(--rule); } .card.on { border-color: var(--ink); background: #fff8; }
  .fan { display: flex; gap: 6px; align-items: flex-end; pointer-events: none; height: 134px; }
  .ins { display: grid; gap: 6px; }
  .blurb { margin: 0; min-height: 1.4em; }
  .cols { display: grid; grid-template-columns: 1fr 1fr; gap: 28px; } .col { display: grid; gap: 14px; align-content: start; }
  .src { background: #fff; padding: 2px 4px 2px 10px; }
  .seg button:disabled { opacity: .4; }
  @media (max-width: 760px) { .looks { grid-template-columns: repeat(2, 1fr); } .cols { grid-template-columns: 1fr; } }
</style>
