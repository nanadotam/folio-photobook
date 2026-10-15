<script>
  import { onMount } from 'svelte';
  import { api, listenJobs, jobs, BASE } from './lib/api.svelte.js';
  import { sizeLabel } from '../shared/geometry.js';
  import SizeDialog from './components/SizeDialog.svelte';
  import PageView from './components/PageView.svelte';
  import Editor from './routes/Editor.svelte';

  let route = $state(location.hash);
  let books = $state([]);
  let health = $state(null);
  let offline = $state(false);
  let creating = $state(false);
  let confirmDel = $state(null);

  const bookId = $derived(route.match(/^#\/book\/(.+)$/)?.[1]);

  async function load() {
    try { health = await api('/api/health'); books = await api('/api/books'); offline = false; }
    catch { offline = true; }
  }
  onMount(() => {
    addEventListener('hashchange', () => { route = location.hash; if (!bookId) load(); });
    load(); const es = listenJobs(); return () => es.close();
  });

  async function create({ name, size, bleed }) {
    const b = await api('/api/books', { method: 'POST', body: { name, size } });
    if (bleed !== 3) await api(`/api/books/${b.id}`, { method: 'PUT', body: { ...b, bleed } });
    creating = false; location.hash = `#/book/${b.id}`;
  }
  async function del(id) { await api(`/api/books/${id}`, { method: 'DELETE' }); confirmDel = null; load(); }
</script>

{#if offline}
  <main class="home">
    <h1 class="display">Folio</h1>
    <p class="serif lead">The Folio app on your Mac isn’t running.</p>
    <p class="muted">Open Terminal and run <code>cd ~/Developer/photobook && npm start</code>, then reload this page.<br />{#if BASE}If Chrome asks to let this site <b>access devices on your local network</b>, click Allow — that’s how it reaches your Mac. Or just use <a href="http://localhost:4848">localhost:4848</a>.<br />{/if}Your photos and books stay on your computer; this page only draws the editor.</p>
    <button class="btn" onclick={load}><i class="ph ph-arrow-clockwise"></i> Try again</button>
  </main>
{:else if bookId}
  {#key bookId}<Editor id={bookId} {health} />{/key}
{:else}
  <main class="home">
    <header class="row">
      <div class="grow"><div class="kicker">Photo book maker</div><h1 class="display">Folio</h1></div>
      <button class="btn" onclick={() => (creating = true)}><i class="ph ph-plus"></i> New book</button>
    </header>
    <p class="muted small">Books are saved in <code>{health?.booksDir}</code>{health && !health.driveKey ? ' · No Google API key in .env.local' : ''}</p>
    <div class="grid">
      {#each books as b (b.id)}
        <div class="card">
          <a class="cover" href="#/book/{b.id}">
            <div class="mini" style:aspect-ratio="{b.size.w}/{b.size.h}" style:background={b.background}>
              {#if b.cover}<img src={(BASE) + (b.cover.type === 'drive' ? `/api/thumb?type=drive&id=${b.cover.driveId}&s=480` : `/api/thumb?path=${encodeURIComponent(b.cover.path)}&s=480`)} alt="" />{/if}
            </div>
          </a>
          <div class="row"><div class="grow"><b>{b.name}</b><div class="small muted">{sizeLabel(b.size)} · {b.pages} pages</div></div>
            {#if confirmDel === b.id}<button class="btn sm" onclick={() => del(b.id)}>Delete</button><button class="btn sm ghost" onclick={() => (confirmDel = null)}>Keep</button>
            {:else}<button class="icon" title="Delete book" onclick={() => (confirmDel = b.id)}><i class="ph ph-trash"></i></button>{/if}
          </div>
        </div>
      {/each}
      <button class="card new" onclick={() => (creating = true)}><i class="ph ph-plus"></i><span>New book</span></button>
    </div>
  </main>
{/if}

{#if creating}<SizeDialog title="New book" name="" size={null} oncancel={() => (creating = false)} onclose={() => (creating = false)} onsave={create} />{/if}

{#if jobs.list.length}
  <aside class="jobs">
    {#each jobs.list as j (j.id)}
      <div class="job">
        <div class="row small"><b class="grow">{j.title}</b>{#if j.total}<span class="muted">{j.done}/{j.total}</span>{/if}
          {#if j.status === 'error'}<button class="icon" onclick={() => (jobs.list = jobs.list.filter((x) => x.id !== j.id))}><i class="ph ph-x"></i></button>{/if}</div>
        <div class="bar"><i style:width="{j.status === 'done' ? 100 : j.total ? (j.done / j.total) * 100 : 8}%"></i></div>
        <div class="small muted ellipsis">{j.status === 'error' ? j.error : j.status === 'done' ? 'Done' : j.detail}</div>
      </div>
    {/each}
  </aside>
{/if}

<style>
  .home { max-width: 1100px; margin: 0 auto; padding: 56px 32px; display: grid; gap: 20px; }
  .home h1 { font-size: 64px; }
  .lead { font-size: 28px; margin: 0; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 28px; margin-top: 12px; }
  .card { display: grid; gap: 10px; align-content: start; }
  .cover { display: grid; place-items: center; background: var(--desk); aspect-ratio: 1; padding: 22px; }
  .mini { height: 100%; max-width: 100%; box-shadow: 0 8px 24px #0002; overflow: hidden; }
  .mini img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .new { aspect-ratio: 1; border: 1px dashed var(--rule); background: none; place-items: center; place-content: center; cursor: pointer; color: var(--muted); font-size: 13px; }
  .new i { font-size: 28px; }
  .new:hover { border-color: var(--ink); color: var(--ink); }
  .jobs { position: fixed; left: 16px; bottom: 16px; z-index: 60; display: grid; gap: 8px; width: 300px; }
  .job { background: var(--paper); padding: 12px; box-shadow: 0 8px 30px #0003; display: grid; gap: 6px; }
  .ellipsis { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  code { background: #0000000d; padding: 1px 5px; }
</style>
