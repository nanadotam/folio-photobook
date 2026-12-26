<script>
  import { onMount } from 'svelte';
  import { api, thumbUrl, aspectOf, waitJob, jobs, BASE, pickGooglePhotos } from '../lib/api.svelte.js';
  import { LAYOUTS, layoutById, slotCount, pageFrames, pageStyle, newPage, setLayout, emptySlot, resizeBook, sizeLabel,
           effectiveDpi, clampFocus, uid, turnedAspect, newText, FONTS, EXTRA_PAGES } from '../../shared/geometry.js';
  import PageView from '../components/PageView.svelte';
  import SizeDialog from '../components/SizeDialog.svelte';
  import LookDialog from '../components/LookDialog.svelte';

  let { id, health } = $props();

  let book = $state(null);
  let pi = $state(0);            // current page
  let sel = $state(-1);          // selected slot on current page
  let selT = $state(-1);         // selected words on current page
  let saved = $state('saved');
  let lists = $state({});        // sourceId → { photos, loading, error }
  let active = $state('all');
  let unusedOnly = $state(false);
  let picked = $state([]);       // selected library photo ids
  let spreads = $state(true);
  let dialog = $state(null);     // 'size' | 'drive' | 'export' | 'addpage'
  let driveUrl = $state('');
  let err = $state('');
  let desk;
  let deskSize = $state({ w: 800, h: 600 });

  /* ── load / save / undo ── */
  let past = [], future = [], timer;
  onMount(async () => {
    book = await api(`/api/books/${id}`);
    for (const s of book.sources) loadSource(s);
    addEventListener('keydown', key);
    return () => { removeEventListener('keydown', key); flush(); };
  });
  $effect(() => {
    if (!desk) return;
    const ro = new ResizeObserver(([e]) => (deskSize = { w: e.contentRect.width, h: e.contentRect.height }));
    ro.observe(desk);
    return () => ro.disconnect();
  });
  const snap = () => JSON.stringify($state.snapshot(book));
  function change(fn, record = true) {
    if (record) { past.push(snap()); if (past.length > 100) past.shift(); future = []; }
    fn();
    save();
  }
  let ver = 0, savedVer = 0;
  function save() { ver++; saved = 'saving'; clearTimeout(timer); timer = setTimeout(flush, 600); }
  async function flush() {
    clearTimeout(timer);
    if (!book || ver === savedVer) return;
    const v = ver;
    try {
      await api(`/api/books/${id}`, { method: 'PUT', body: $state.snapshot(book), keepalive: true });
      savedVer = Math.max(savedVer, v);
      if (ver === savedVer) saved = 'saved'; else flush();
    } catch (e) { saved = 'error'; err = e.message; }
  }
  function undo() { if (!past.length) return; future.push(snap()); book = JSON.parse(past.pop()); fix(); save(); }
  function redo() { if (!future.length) return; past.push(snap()); book = JSON.parse(future.pop()); fix(); save(); }
  const fix = () => { pi = Math.min(pi, book.pages.length - 1); sel = selT = -1; };

  function key(e) {
    if (e.target.matches('input, select, textarea')) return;
    const mod = e.metaKey || e.ctrlKey;
    if (mod && e.key === 'z') { e.preventDefault(); e.shiftKey ? redo() : undo(); }
    else if ((e.key === 'Backspace' || e.key === 'Delete') && (sel >= 0 || selT >= 0)) { e.preventDefault(); selT >= 0 ? removeText() : removePhoto(); }
    else if (e.key === 'ArrowRight' && !mod) go(pi + 1);
    else if (e.key === 'ArrowLeft' && !mod) go(pi - 1);
    else if (e.key === 'Escape') { sel = selT = -1; dialog = null; }
  }
  const go = (i) => { pi = Math.max(0, Math.min(book.pages.length - 1, i)); sel = selT = -1; };

  /* ── photo library ── */
  async function loadSource(s) {
    lists[s.id] = { photos: lists[s.id]?.photos || [], loading: true };
    try {
      const r = s.type === 'drive' ? await api(`/api/drive/list?folder=${s.folderId}`) : await api(`/api/local/list?path=${encodeURIComponent(s.path)}`);
      lists[s.id] = { photos: r.photos, loading: false, offline: r.offline };
      return r.photos;
    } catch (e) { lists[s.id] = { photos: [], loading: false, error: e.message }; return []; }
  }
  async function addSource(src) {
    if (book.sources.some((s) => (s.path && s.path === src.path) || (s.folderId && s.folderId === src.folderId))) { err = 'That folder is already added'; return; }
    const s = { id: uid(), ...src };
    change(() => book.sources.push(s), false);
    active = s.id;
    const photos = await loadSource(s);
    if (photos.length) api('/api/prefetch', { method: 'POST', body: { title: `Preparing previews · ${s.name}`, items: photos } });
  }
  async function addLocal() {
    const { path } = await api('/api/pick-folder', { method: 'POST' });
    if (path) addSource({ type: 'local', path, name: path.split('/').pop() });
  }
  async function addDrive() {
    err = '';
    try {
      const r = await api(`/api/drive/list?folder=${encodeURIComponent(driveUrl)}`);
      dialog = null; driveUrl = '';
      await addSource({ type: 'drive', folderId: r.folderId, name: r.name });
    } catch (e) { err = e.message; }
  }
  async function addGoogle() {
    err = '';
    try {
      const { type, path, name, failed } = await pickGooglePhotos();
      await addSource({ type, path, name });
      if (failed) err = `${failed} of the photos didn’t copy. Choose them again to add them.`;
    } catch (e) { err = e.message; }
  }
  function removeSource(s) { change(() => (book.sources = book.sources.filter((x) => x.id !== s.id))); active = 'all'; }
  async function offlineSource(s) {
    const items = lists[s.id]?.photos || [];
    api('/api/drive/offline', { method: 'POST', body: { title: `Downloading originals · ${s.name}`, items } });
  }
  async function importFiles(files) {
    const done = [];
    for (const f of files) {
      try { done.push(await fetch(`${BASE}/api/books/${id}/import`, { method: 'POST', headers: { 'x-filename': encodeURIComponent(f.name) }, body: f }).then((r) => r.json())); } catch {}
    }
    if (!done.length) return;
    const dir = done[0].path.slice(0, done[0].path.lastIndexOf('/'));
    const s = book.sources.find((x) => x.path === dir);
    if (s) { await loadSource(s); active = s.id; } else addSource({ type: 'local', path: dir, name: 'Imported' });
  }

  const usage = $derived.by(() => {
    const m = {};
    for (const p of book?.pages || []) for (const s of p.slots) if (s.photo) m[s.photo] = (m[s.photo] || 0) + 1;
    return m;
  });
  const shown = $derived.by(() => {
    if (!book) return [];
    const all = active === 'all' ? book.sources.flatMap((s) => lists[s.id]?.photos || []) : lists[active]?.photos || [];
    return unusedOnly ? all.filter((p) => !usage[p.id]) : all;
  });
  let lastPick = -1;
  function pick(e, p, i) {
    if (e.shiftKey && lastPick >= 0) { const [a, b] = [Math.min(lastPick, i), Math.max(lastPick, i)]; picked = [...new Set([...picked, ...shown.slice(a, b + 1).map((x) => x.id)])]; }
    else if (e.metaKey || e.ctrlKey) picked = picked.includes(p.id) ? picked.filter((x) => x !== p.id) : [...picked, p.id];
    else if (sel >= 0) { place(sel, p); return; }
    else picked = picked.length === 1 && picked[0] === p.id ? [] : [p.id];
    lastPick = i;
  }
  const byId = (pid) => shown.find((x) => x.id === pid) || book.sources.flatMap((s) => lists[s.id]?.photos || []).find((x) => x.id === pid);

  /* ── placing photos ── */
  async function record(p) {
    if (!book.photos[p.id]) {
      const r = { id: p.id, type: p.type, name: p.name, aspect: await aspectOf(p), ...(p.type === 'drive' ? { driveId: p.driveId, px: p.px } : { path: p.path }) };
      if (p.type === 'local') api(`/api/meta?path=${encodeURIComponent(p.path)}`).then((px) => (book.photos[p.id].px = px)).catch(() => {});
      book.photos[p.id] = r;
    }
  }
  async function place(i, p, pageIdx = pi) {
    await record(p);
    change(() => { book.pages[pageIdx].slots[i] = { ...emptySlot(p.id) }; });
    sel = i;
  }
  async function fillPage() {
    const items = picked.map(byId).filter(Boolean);
    const page = book.pages[pi];
    for (const p of items) await record(p);
    change(() => {
      let k = 0;
      page.slots.forEach((s, i) => { if (!s.photo && k < items.length) page.slots[i] = emptySlot(items[k++].id); });
    });
    picked = [];
  }
  async function pagesFromPicked(layoutId) {
    const items = picked.map(byId).filter(Boolean);
    for (const p of items) await record(p);
    const n = Math.max(1, slotCount(layoutById(layoutId)));
    change(() => {
      const add = [];
      for (let k = 0; k < items.length; k += n) add.push(newPage(layoutId, items.slice(k, k + n).map((x) => x.id)));
      book.pages.splice(pi + 1, 0, ...add);
    });
    picked = []; dialog = null; go(pi + 1);
  }

  /* ── slot editing ── */
  const page = $derived(book?.pages[pi]);
  const slot = $derived(sel >= 0 ? page?.slots[sel] : null);
  const photo = $derived(slot?.photo ? book.photos[slot.photo] : null);
  const frame = $derived(sel >= 0 && page ? pageFrames(book, page)[sel] : null);
  const dpi = $derived.by(() => {
    if (!photo?.px || !frame) return null;
    const a = turnedAspect(photo.aspect, slot), long = Math.max(photo.px.w, photo.px.h), short = Math.min(photo.px.w, photo.px.h);
    return effectiveDpi(frame, a, slot, a >= 1 ? long : short);
  });

  function pan(i, dx, dy, phase) {
    const s = page.slots[i], a = turnedAspect(book.photos[s.photo].aspect, s), f = pageFrames(book, page)[i];
    if (phase === 'start') { past.push(snap()); future = []; return; }
    if (phase === true) { save(); return; }
    if (s.fit === 'fit') return;
    const big = Math.max(f.w / a, f.h) * (s.zoom || 1); // drawn height
    const c = clampFocus(f, a, { ...s, x: s.x - dx / (big * a), y: s.y - dy / big });
    s.x = c.x; s.y = c.y;
  }
  function zoom(i, d) {
    const s = page.slots[i];
    const lo = s.fit === 'fit' ? 0.2 : 1, hi = s.fit === 'fit' ? 1 : 5;
    change(() => (s.zoom = Math.min(hi, Math.max(lo, (s.zoom || 1) + d))), false);
  }
  function swap(a, b) { change(() => { const s = page.slots; [s[a], s[b]] = [s[b], s[a]]; }); sel = b; }
  function removePhoto() { change(() => (page.slots[sel] = emptySlot())); }
  const setSlot = (patch) => change(() => Object.assign(page.slots[sel], patch));

  const turn = () => setSlot({ turn: ((slot.turn || 0) + 1) % 4, x: 0.5, y: 0.5 });

  /* ── words ── */
  const words = $derived(selT >= 0 ? page?.texts?.[selT] : null);
  function addText() {
    const dark = parseInt(pageStyle(book, page).background.slice(1, 3), 16) < 110;
    change(() => (page.texts = [...(page.texts || []), newText({ color: dark ? '#ffffff' : '#1b1e1c' })]));
    sel = -1; selT = page.texts.length - 1;
  }
  function removeText() { change(() => page.texts.splice(selT, 1)); selT = -1; }
  const setText = (patch) => change(() => Object.assign(page.texts[selT], patch));
  function moveText(i, dx, dy, first) {
    if (first) { past.push(snap()); future = []; }
    const t = page.texts[i];
    t.x = Math.min(1, Math.max(0, t.x + dx)); t.y = Math.min(1, Math.max(0, t.y + dy));
    save();
  }
  const mark = () => { past.push(snap()); future = []; };

  /* ── looks ── */
  const everyPhoto = $derived([...new Map((book?.sources || []).flatMap((s) => lists[s.id]?.photos || []).map((p) => [p.id, p])).values()]);
  const usedPhotos = $derived(everyPhoto.filter((p) => usage[p.id]));
  function applyLook(r) {
    change(() => { book.pages = r.pages; book.defaults = r.defaults; book.photos = r.photos; book.look = r.look; book.seed = r.seed; });
    dialog = null; go(0);
  }

  /* ── pages ── */
  function addPage(layoutId) { change(() => book.pages.splice(pi + 1, 0, newPage(layoutId))); dialog = null; go(pi + 1); }
  function addExtra(x) {
    const say = (t) => t.replaceAll('{name}', 'I am');
    change(() => book.pages.splice(pi + 1, 0, { ...newPage(x.page.layout), ...structuredClone(x.page), id: uid(), texts: x.page.texts.map((t) => ({ ...t, id: uid(), text: say(t.text) })) }));
    dialog = null; go(pi + 1);
  }
  function dupPage() { change(() => book.pages.splice(pi + 1, 0, { ...structuredClone($state.snapshot(page)), id: uid() })); go(pi + 1); }
  function delPage() { if (book.pages.length < 2) return; change(() => book.pages.splice(pi, 1)); go(Math.min(pi, book.pages.length - 1)); }
  function movePage(from, to) { change(() => { const [p] = book.pages.splice(from, 1); book.pages.splice(to, 0, p); }); go(to); }
  function layout(lid) { change(() => (book.pages[pi] = setLayout(page, lid))); sel = -1; }
  const setPage = (patch) => change(() => Object.assign(book.pages[pi], patch));
  function bgAll() { const c = pageStyle(book, page).background; change(() => { book.defaults.background = c; book.pages.forEach((p) => delete p.background); }); }

  function resize({ size, bleed, scaleSpacing }) { change(() => { const b = resizeBook($state.snapshot(book), size, scaleSpacing); b.bleed = bleed; book = b; }); dialog = null; }
  function orient(o) {
    const s = book.size; if ((o === 'landscape') === (s.w > s.h) || s.w === s.h) return;
    change(() => (book = resizeBook($state.snapshot(book), { ...s, w: s.h, h: s.w }, false)));
  }

  /* ── view ── */
  const spreadList = $derived.by(() => {
    if (!book) return [];
    if (!spreads) return book.pages.map((_, i) => [i]);
    const out = [[0]];
    for (let i = 1; i < book.pages.length; i += 2) out.push(book.pages[i + 1] ? [i, i + 1] : [i]);
    return out;
  });
  const spread = $derived(spreadList.find((s) => s.includes(pi)) || [0]);
  const scale = $derived(book ? Math.min((deskSize.w - 80) / (book.size.w * (spreads ? 2 : 1)), (deskSize.h - 60) / book.size.h) : 1);
  const stripScale = $derived(book ? 64 / book.size.h : 0.3);

  const groups = [[1, 'One photo'], [2, 'Two'], [3, 'Three'], [4, 'Four'], [5, 'Five +'], [0, 'Other']];
  const inGroup = (n, g) => (g === 5 ? n >= 5 : g === 0 ? n === 0 : n === g);
  const SWATCHES = ['#ffffff', '#f4f1ea', '#ece4d4', '#1b1e1c', '#000000', '#3f5c58', '#a9743c', '#7a1f2b', '#f2d4d7', '#c9d3c0', '#1f2a44'];

  /* ── export ── */
  let ex = $state({ quality: 'print', mode: 'trim', range: 'all', from: 1, to: 1, dest: 'book', dpi: 300 });
  let exJob = $state(null), exResult = $state(null), exports = $state([]);
  async function openExport() { dialog = 'export'; exResult = null; exJob = null; exports = await api(`/api/books/${id}/exports`).catch(() => []); }
  async function runExport() {
    await flush();
    const pages = ex.range === 'all' ? null : ex.range === 'spread' ? spread : Array.from({ length: ex.to - ex.from + 1 }, (_, k) => ex.from - 1 + k);
    const j = await api(`/api/books/${id}/export`, { method: 'POST', body: { quality: ex.quality, mode: ex.mode, dest: ex.dest, dpi: ex.quality === 'print' ? ex.dpi : null, pages } });
    exJob = j.id;
    try { exResult = await waitJob(j.id); } catch (e) { exResult = { error: e.message }; }
    exJob = null;
  }
  const exProgress = $derived(jobs.list.find((j) => j.id === exJob));
  const mb = (b) => (b / 1e6).toFixed(b > 1e7 ? 0 : 1) + ' MB';
</script>

{#if book}
<div class="ed" ondragover={(e) => e.preventDefault()} ondrop={(e) => { e.preventDefault(); if (e.dataTransfer.files.length) importFiles([...e.dataTransfer.files]); }} role="application">
  <!-- top bar -->
  <header class="top">
    <a class="icon" href="#/" title="All books"><i class="ph ph-arrow-left"></i></a>
    <input class="title" type="text" value={book.name} onchange={(e) => change(() => (book.name = e.target.value))} />
    <button class="btn ghost sm" onclick={() => (dialog = 'size')}><i class="ph ph-ruler"></i> {sizeLabel(book.size)}</button>
    <div class="seg">
      <button class:on={book.size.h > book.size.w} title="Portrait" onclick={() => orient('portrait')}><i class="ph ph-rectangle" style="transform:rotate(90deg)"></i></button>
      <button class:on={book.size.w > book.size.h} title="Landscape" onclick={() => orient('landscape')}><i class="ph ph-rectangle"></i></button>
    </div>
    <span class="grow"></span>
    <button class="icon" title="Undo (⌘Z)" onclick={undo}><i class="ph ph-arrow-u-up-left"></i></button>
    <button class="icon" title="Redo (⇧⌘Z)" onclick={redo}><i class="ph ph-arrow-u-up-right"></i></button>
    <button class="icon" class:on={spreads} title="Show spreads" onclick={() => (spreads = !spreads)}><i class="ph ph-book-open"></i></button>
    <span class="small muted save">{saved === 'saving' ? 'Saving…' : saved === 'error' ? 'Not saved' : 'Saved'}</span>
    <button class="btn ghost" onclick={() => (dialog = 'look')}><i class="ph ph-magic-wand"></i> Looks</button>
    <button class="btn" onclick={openExport}><i class="ph ph-file-pdf"></i> Export PDF</button>
  </header>

  <!-- library -->
  <aside class="lib">
    <div class="row"><span class="kicker grow">Photos</span>
      <button class="icon" title="Add a folder on this Mac" onclick={addLocal}><i class="ph ph-folder-plus"></i></button>
      {#if health?.googlePhotos}<button class="icon" title="Choose from Google Photos" onclick={addGoogle}><i class="ph ph-google-photos-logo"></i></button>{/if}
      <button class="icon" title="Add a Google Drive folder" onclick={() => { dialog = 'drive'; err = ''; }}><i class="ph ph-google-drive-logo"></i></button>
    </div>
    <div class="sources">
      <button class="src" class:on={active === 'all'} onclick={() => (active = 'all')}>All photos</button>
      {#each book.sources as s (s.id)}
        <div class="src" class:on={active === s.id} role="button" tabindex="0" onclick={() => (active = s.id)} onkeydown={() => {}}>
          <i class="ph {s.type === 'drive' ? 'ph-google-drive-logo' : 'ph-folder'}"></i>
          <span class="grow ellipsis" title={s.path || s.name}>{s.name}</span>
          <span class="muted small">{lists[s.id]?.loading ? '…' : lists[s.id]?.error ? '!' : lists[s.id]?.photos.length}</span>
          {#if active === s.id}
            <button class="mini-i" title="Refresh" onclick={() => loadSource(s)}><i class="ph ph-arrow-clockwise"></i></button>
            {#if s.type === 'drive'}<button class="mini-i" title="Download originals for offline use" onclick={() => offlineSource(s)}><i class="ph ph-cloud-arrow-down"></i></button>{/if}
            <button class="mini-i" title="Remove from this book" onclick={(e) => { e.stopPropagation(); removeSource(s); }}><i class="ph ph-x"></i></button>
          {/if}
        </div>
        {#if active === s.id && lists[s.id]?.error}<p class="small warn">{lists[s.id].error}</p>{/if}
        {#if active === s.id && lists[s.id]?.offline}<p class="small muted">Offline — showing the saved list.</p>{/if}
      {/each}
    </div>
    <div class="row small"><label class="row grow"><input type="checkbox" bind:checked={unusedOnly} /> Unused only</label><span class="muted">{shown.length}</span></div>
    {#if picked.length}
      <div class="pickbar">
        <b class="small">{picked.length} selected</b>
        <button class="btn sm" onclick={fillPage}>Fill this page</button>
        <button class="btn sm ghost" onclick={() => (dialog = 'pages')}>Make pages…</button>
        <button class="icon" onclick={() => (picked = [])}><i class="ph ph-x"></i></button>
      </div>
    {/if}
    <div class="thumbs">
      {#each shown as p, i (p.id)}
        <button class="th" class:picked={picked.includes(p.id)} draggable="true" title={p.name}
          ondragstart={(e) => e.dataTransfer.setData('folio/photo', JSON.stringify(p))}
          onclick={(e) => pick(e, p, i)}>
          <img src={thumbUrl(p)} alt="" loading="lazy" />
          {#if usage[p.id]}<span class="used"><i class="ph-fill ph-check-circle"></i>{usage[p.id] > 1 ? usage[p.id] : ''}</span>{/if}
        </button>
      {:else}
        <div class="emptylib small muted">
          <i class="ph ph-images"></i>
          <p>Add a folder from this Mac or a shared Google Drive folder, or drop photos here.</p>
          <button class="btn sm" onclick={addLocal}><i class="ph ph-folder-plus"></i> Folder on this Mac</button>
          <button class="btn sm ghost" onclick={() => (dialog = 'drive')}><i class="ph ph-google-drive-logo"></i> Google Drive folder</button>
        </div>
      {/each}
    </div>
    <p class="small muted hint">{sel >= 0 ? 'Click a photo to put it in the selected frame.' : 'Drag photos onto frames. Shift/⌘-click to select several.'}</p>
  </aside>

  <!-- canvas -->
  <section class="desk" bind:this={desk} onclick={() => (sel = selT = -1)} role="presentation">
    <div class="spread">
      {#if spreads && spread.length === 1 && spread[0] === 0}<div style:width="{book.size.w * scale}px"></div>{/if}
      {#each spread as idx (book.pages[idx].id)}
        <div class="pagewrap" class:cur={idx === pi} onclick={(e) => { if (idx !== pi) { e.stopPropagation(); go(idx); } }} role="presentation">
          <PageView {book} page={book.pages[idx]} {scale} interactive={idx === pi} selected={idx === pi ? sel : -1}
            selectedText={idx === pi ? selT : -1} onselecttext={(i) => { sel = -1; selT = i; }} onmovetext={moveText}
            onselect={(i) => { if (idx !== pi) go(idx); sel = i; selT = -1; }}
            ondropphoto={(i, p) => { pi = idx; place(i, p, idx); }}
            onpan={pan} onzoom={zoom} onswap={swap} />
          <div class="pnum small muted">{idx + 1}</div>
        </div>
      {/each}
      {#if spreads && spread.length === 1 && spread[0] !== 0}<div style:width="{book.size.w * scale}px"></div>{/if}
    </div>
  </section>

  <!-- inspector -->
  <aside class="insp">
    {#if photo}
      <section>
        <div class="row"><span class="kicker grow">Photo</span><button class="icon" title="Remove photo (Delete)" onclick={removePhoto}><i class="ph ph-trash"></i></button></div>
        <div class="small ellipsis">{photo.name}</div>
        {#if dpi}<div class="small dpi" class:low={dpi < 150} class:ok={dpi >= 150 && dpi < 250}>
          <i class="ph {dpi < 150 ? 'ph-warning' : 'ph-check'}"></i> {dpi} DPI at this size {dpi < 150 ? '— may print soft' : dpi < 250 ? '— fine' : '— sharp'}</div>{/if}
        <div class="seg"><button class:on={slot.fit !== 'fit'} onclick={() => setSlot({ fit: 'fill', zoom: 1 })}>Fill frame</button><button class:on={slot.fit === 'fit'} onclick={() => setSlot({ fit: 'fit', zoom: 1 })}>Fit whole photo</button></div>
        <label class="field"><span>{slot.fit === 'fit' ? 'Size' : 'Zoom'}</span>
          <input type="range" min={slot.fit === 'fit' ? 0.2 : 1} max={slot.fit === 'fit' ? 1 : 5} step="0.01" value={slot.zoom || 1}
            onpointerdown={() => { past.push(snap()); future = []; }} oninput={(e) => { slot.zoom = +e.target.value; save(); }} /></label>
        <div class="row"><button class="btn sm ghost" onclick={turn}><i class="ph ph-arrow-clockwise"></i> Turn</button>
          <button class="btn sm ghost" onclick={() => setSlot({ zoom: 1, x: 0.5, y: 0.5 })}><i class="ph ph-arrows-in"></i> Reset crop</button></div>
        <p class="small muted">Drag the photo to move it · scroll to zoom · drag it onto another frame to swap.</p>
      </section>
    {/if}
    {#if words}
      <section>
        <div class="row"><b class="grow">Words</b><button class="icon" title="Remove words (Delete)" onclick={removeText}><i class="ph ph-trash"></i></button></div>
        <textarea rows="4" value={words.text} onfocus={mark} oninput={(e) => { words.text = e.target.value; save(); }}></textarea>
        <select value={words.font} onchange={(e) => setText({ font: e.target.value })} style:font-family="'{words.font}'">
          {#each FONTS as f}<option value={f.name}>{f.name}</option>{/each}</select>
        <label class="field"><span>Size</span><input type="range" min="0.008" max="0.35" step="0.001" value={words.size} onpointerdown={mark} oninput={(e) => { words.size = +e.target.value; save(); }} /></label>
        <label class="field"><span>Line spacing</span><input type="range" min="0.8" max="2.5" step="0.05" value={words.lh ?? 1.2} onpointerdown={mark} oninput={(e) => { words.lh = +e.target.value; save(); }} /></label>
        <label class="field"><span>Tilt · {words.rot || 0}°</span><input type="range" min="-90" max="90" step="1" value={words.rot || 0} onpointerdown={mark} oninput={(e) => { words.rot = +e.target.value; save(); }} /></label>
        <div class="row">
          <div class="seg">{#each ['left', 'center', 'right'] as a}<button class:on={(words.align || 'center') === a} title="Align {a}" onclick={() => setText({ align: a })}><i class="ph ph-text-align-{a}"></i></button>{/each}</div>
          <span class="grow"></span>
          <label class="sw" style:background={words.color} title="Colour"><input type="color" class="hid" value={words.color} onchange={(e) => setText({ color: e.target.value })} /></label>
        </div>
        <div class="row small"><label class="row grow"><input type="checkbox" checked={!!words.bg} onchange={(e) => setText({ bg: e.target.checked ? '#f3f1ec' : null })} /> Paper strip behind</label>
          {#if words.bg}<label class="sw" style:background={words.bg} title="Strip colour"><input type="color" class="hid" value={words.bg} onchange={(e) => setText({ bg: e.target.value })} /></label>{/if}</div>
      </section>
    {/if}
    <section>
      <div class="row"><span class="kicker grow">Page {pi + 1}</span>
        <button class="btn sm ghost" onclick={addText}><i class="ph ph-text-t"></i> Add words</button>
        <button class="icon" title="Duplicate page" onclick={dupPage}><i class="ph ph-copy"></i></button>
        <button class="icon" title="Delete page" onclick={delPage} disabled={book.pages.length < 2}><i class="ph ph-trash"></i></button></div>
      <span class="small muted">Layout</span>
      {#each groups as [g, label]}
        {@const ls = LAYOUTS.filter((l) => inGroup(slotCount(l), g))}
        <div class="small muted glabel">{label}</div>
        <div class="layouts">
          {#each ls as l (l.id)}
            <button class="lay" class:on={page.layout === l.id} title={l.name} onclick={() => layout(l.id)}>
              <svg viewBox="{-book.bleed} {-book.bleed} {book.size.w + 2 * book.bleed} {book.size.h + 2 * book.bleed}" style:aspect-ratio="{book.size.w}/{book.size.h}">
                <rect x="0" y="0" width={book.size.w} height={book.size.h} fill="#fff" />
                {#each pageFrames(book, { ...newPage(l.id), margin: page.layout === l.id ? page.margin : null, gap: page.layout === l.id ? page.gap : null }) as f}
                  <rect x={Math.max(0, f.x)} y={Math.max(0, f.y)} width={Math.min(book.size.w, f.x + f.w) - Math.max(0, f.x)} height={Math.min(book.size.h, f.y + f.h) - Math.max(0, f.y)} fill="#9aa59f" />
                {/each}
              </svg>
            </button>
          {/each}
        </div>
      {/each}
      {#if page.overflow?.length}<p class="small muted">{page.overflow.length} photo(s) didn’t fit this layout. Choose a bigger layout to get them back.</p>{/if}

      <span class="small muted">Background</span>
      <div class="swatches">
        {#each SWATCHES as c}<button class="sw" class:on={pageStyle(book, page).background === c} style:background={c} title={c} onclick={() => setPage({ background: c })}></button>{/each}
        <label class="sw custom" title="Any colour"><i class="ph ph-eyedropper"></i><input type="color" value={pageStyle(book, page).background} onchange={(e) => setPage({ background: e.target.value })} /></label>
      </div>
      <button class="btn sm ghost" onclick={bgAll}>Use this colour on every page</button>

      {#if layoutById(page.layout).kind !== 'bleed'}
        <label class="field"><span>Margin · {pageStyle(book, page).margin.toFixed(1)} mm</span>
          <input type="range" min="0" max={Math.min(book.size.w, book.size.h) / 3} step="0.5" value={pageStyle(book, page).margin}
            onpointerdown={() => { past.push(snap()); future = []; }} oninput={(e) => { page.margin = +e.target.value; save(); }} /></label>
      {/if}
      {#if slotCount(layoutById(page.layout)) > 1}
        <label class="field"><span>Gap · {pageStyle(book, page).gap.toFixed(1)} mm</span>
          <input type="range" min="0" max="30" step="0.5" value={pageStyle(book, page).gap}
            onpointerdown={() => { past.push(snap()); future = []; }} oninput={(e) => { page.gap = +e.target.value; save(); }} /></label>
      {/if}
      {#if page.margin != null || page.gap != null}
        <div class="row"><button class="btn sm ghost" onclick={() => setPage({ margin: null, gap: null })}>Reset spacing</button>
          <button class="btn sm ghost" onclick={() => change(() => { book.defaults.margin = pageStyle(book, page).margin; book.defaults.gap = pageStyle(book, page).gap; })}>Make default</button></div>
      {/if}
    </section>
  </aside>

  <!-- page strip -->
  <footer class="strip">
    {#each spreadList as sp, si}
      <div class="sp">
        {#each sp as idx (book.pages[idx].id)}
          <div class="mini" class:cur={idx === pi} draggable="true" role="button" tabindex="0"
            onclick={() => go(idx)} onkeydown={() => {}}
            ondragstart={(e) => e.dataTransfer.setData('folio/page', String(idx))}
            ondragover={(e) => e.preventDefault()}
            ondrop={(e) => { const f = e.dataTransfer.getData('folio/page'); if (f !== '') { e.stopPropagation(); movePage(+f, idx); } }}>
            <div class="noint"><PageView {book} page={book.pages[idx]} scale={stripScale} thumb={360} /></div>
            <span>{idx + 1}</span>
          </div>
        {/each}
      </div>
    {/each}
    <button class="addp" onclick={() => (dialog = 'addpage')} title="Add page"><i class="ph ph-plus"></i><span class="small">Page</span></button>
  </footer>
</div>

{#if err}<div class="toast" role="alert">{err}<button class="icon" onclick={() => (err = '')}><i class="ph ph-x"></i></button></div>{/if}

{#if dialog === 'look'}
  <LookDialog size={book.size} bleed={book.bleed} look={book.look} seed={book.seed} name={book.name} photos={everyPhoto} used={usedPhotos} onbuilt={applyLook} onclose={() => (dialog = null)} />
{:else if dialog === 'size'}
  <SizeDialog size={book.size} bleed={book.bleed} showScale onsave={resize} onclose={() => (dialog = null)} />
{:else if dialog === 'drive'}
  <div class="modal-bg" onclick={() => (dialog = null)} role="presentation">
    <form class="modal" onclick={(e) => e.stopPropagation()} onsubmit={(e) => { e.preventDefault(); addDrive(); }} role="presentation">
      <h2 class="display" style="font-size:22px">Google Drive folder</h2>
      <p class="small muted">In Drive, share the folder as <b>Anyone with the link → Viewer</b>, copy the link and paste it here. Subfolders are included. Only small previews load while you design; full-quality originals download when you export.</p>
      <input type="text" bind:value={driveUrl} placeholder="https://drive.google.com/drive/folders/…" autofocus />
      {#if err}<p class="small warn">{err}</p>{/if}
      <div class="row"><span class="grow"></span><button type="button" class="btn ghost" onclick={() => (dialog = null)}>Cancel</button><button class="btn" disabled={!driveUrl}>Add folder</button></div>
    </form>
  </div>
{:else if dialog === 'addpage' || dialog === 'pages'}
  <div class="modal-bg" onclick={() => (dialog = null)} role="presentation">
    <div class="modal wide" onclick={(e) => e.stopPropagation()} role="presentation">
      <h2 class="display" style="font-size:22px">{dialog === 'pages' ? `Make pages from ${picked.length} photos` : 'Add a page'}</h2>
      <p class="small muted">{dialog === 'pages' ? 'Pick a layout. Photos go in order, as many pages as needed, after this page.' : 'Pick a layout for the new page.'}</p>
      <div class="layouts big">
        {#if dialog === 'addpage'}{#each EXTRA_PAGES as x (x.id)}
          <button class="lay" title={x.name} onclick={() => addExtra(x)}>
            <div class="noint"><PageView {book} page={{ ...newPage(x.page.layout), ...x.page, texts: x.page.texts.map((t, i) => ({ ...t, id: i })) }} scale={90 / book.size.h} /></div><span class="small">{x.name}</span>
          </button>{/each}{/if}
        {#each LAYOUTS.filter((l) => dialog === 'addpage' || slotCount(l) > 0) as l (l.id)}
          <button class="lay" title={l.name} onclick={() => (dialog === 'pages' ? pagesFromPicked(l.id) : addPage(l.id))}>
            <svg viewBox="0 0 {book.size.w} {book.size.h}" style:aspect-ratio="{book.size.w}/{book.size.h}">
              <rect width={book.size.w} height={book.size.h} fill="#fff" />
              {#each pageFrames(book, newPage(l.id)) as f}<rect x={Math.max(0, f.x)} y={Math.max(0, f.y)} width={Math.min(book.size.w, f.x + f.w) - Math.max(0, f.x)} height={Math.min(book.size.h, f.y + f.h) - Math.max(0, f.y)} fill="#9aa59f" />{/each}
            </svg>
            <span class="small">{l.name}</span>
          </button>
        {/each}
      </div>
    </div>
  </div>
{:else if dialog === 'export'}
  <div class="modal-bg" onclick={() => !exJob && (dialog = null)} role="presentation">
    <div class="modal" onclick={(e) => e.stopPropagation()} role="presentation">
      <h2 class="display" style="font-size:22px">Export PDF</h2>
      {#if exJob}
        <p class="serif" style="font-size:20px;margin:0">{exProgress?.detail || 'Starting…'}</p>
        <div class="bar"><i style:width="{exProgress?.total ? (exProgress.done / exProgress.total) * 100 : 3}%"></i></div>
        <p class="small muted">{exProgress?.done || 0} of {exProgress?.total || '…'} steps. Full-quality originals are used, not the previews.</p>
      {:else if exResult}
        {#if exResult.error}<p class="warn">{exResult.error}</p>
        {:else}
          <p class="serif" style="font-size:20px;margin:0">{exResult.pages} pages · {mb(exResult.bytes)}</p>
          <p class="small muted ellipsis" title={exResult.file}>{exResult.file}</p>
          {#if exResult.warnings.length}<details><summary class="small warn">{exResult.warnings.length} note(s)</summary><ul class="small">{#each exResult.warnings as w}<li>{w}</li>{/each}</ul></details>{/if}
          <div class="row">
            <a class="btn" href="{BASE}/api/download?view&file={encodeURIComponent(exResult.file)}" target="_blank"><i class="ph ph-eye"></i> Open</a>
            <a class="btn ghost" href="{BASE}/api/download?file={encodeURIComponent(exResult.file)}"><i class="ph ph-download-simple"></i> Download</a>
            <button class="btn ghost" onclick={() => api('/api/reveal', { method: 'POST', body: { path: exResult.file } })}><i class="ph ph-folder-open"></i> Show in Finder</button>
          </div>
        {/if}
        <div class="row"><span class="grow"></span><button class="btn ghost" onclick={() => (exResult = null)}>Export again</button><button class="btn" onclick={() => (dialog = null)}>Done</button></div>
      {:else}
        <div class="field"><span>Quality</span>
          <div class="seg"><button class:on={ex.quality === 'print'} onclick={() => (ex.quality = 'print')}>Print · {ex.dpi} DPI</button><button class:on={ex.quality === 'preview'} onclick={() => (ex.quality = 'preview')}>Preview to share · small</button></div></div>
        {#if ex.quality === 'print'}<label class="field"><span>Resolution (DPI)</span><input type="number" min="150" max="600" step="50" bind:value={ex.dpi} /></label>{/if}
        <div class="field"><span>Photos</span>
          <div class="seg"><button class:on={ex.mode === 'trim'} onclick={() => (ex.mode = 'trim')}>Cropped to frames (lighter)</button><button class:on={ex.mode === 'mask'} onclick={() => (ex.mode = 'mask')}>Full photos in masks</button></div>
          <p class="small muted">{ex.mode === 'mask' ? 'Each photo keeps its full size inside a clipping mask, so you can re-crop it in Illustrator. Bigger file.' : 'Each photo is cut to exactly what shows. Still editable in Illustrator, just not re-croppable.'}</p></div>
        <div class="field"><span>Pages</span>
          <div class="row">
            <div class="seg"><button class:on={ex.range === 'all'} onclick={() => (ex.range = 'all')}>All {book.pages.length}</button><button class:on={ex.range === 'spread'} onclick={() => (ex.range = 'spread')}>This spread</button><button class:on={ex.range === 'range'} onclick={() => { ex.range = 'range'; ex.to = book.pages.length; }}>Range</button></div>
            {#if ex.range === 'range'}<input type="number" min="1" max={book.pages.length} bind:value={ex.from} style="width:64px" /> – <input type="number" min="1" max={book.pages.length} bind:value={ex.to} style="width:64px" />{/if}
          </div></div>
        <div class="field"><span>Save to</span>
          <div class="seg"><button class:on={ex.dest === 'book'} onclick={() => (ex.dest = 'book')}>Book folder</button>
            <button class:on={ex.dest === 'drive'} disabled={!health?.driveMount} onclick={() => (ex.dest = 'drive')} title={health?.driveMount ? '' : 'Google Drive for desktop isn’t running'}>Google Drive · Photo Books</button></div>
          {#if ex.dest === 'drive'}<p class="small muted">Saved into your Drive folder on this Mac, so it syncs and you can share the link. Nothing is uploaded by Folio.</p>{/if}</div>
        <p class="small muted">{book.size.w.toFixed(0)} × {book.size.h.toFixed(0)} mm + {book.bleed} mm bleed on every side. The trim box is set, so print shops and Illustrator know where to cut.</p>
        <div class="row"><span class="grow"></span><button class="btn ghost" onclick={() => (dialog = null)}>Cancel</button><button class="btn" onclick={runExport}><i class="ph ph-file-pdf"></i> Export</button></div>
        {#if exports.length}
          <details><summary class="small muted">Earlier exports ({exports.length})</summary>
            {#each exports as f}<div class="row small"><a class="grow ellipsis" href="{BASE}/api/download?view&file={encodeURIComponent(f.file)}" target="_blank">{f.name}</a><span class="muted">{mb(f.bytes)}</span></div>{/each}
          </details>
        {/if}
      {/if}
    </div>
  </div>
{/if}
{/if}

<style>
  .ed { display: grid; grid-template: 52px 1fr 104px / 300px 1fr 280px; height: 100vh; overflow: hidden; }
  .top { grid-column: 1 / -1; display: flex; align-items: center; gap: 10px; padding: 0 12px; border-bottom: 1px solid var(--rule); }
  .title { border: 0 !important; background: none !important; font: 700 15px var(--display) !important; text-transform: uppercase; width: 240px !important; }
  .save { width: 64px; text-align: right; }
  .lib, .insp { overflow-y: auto; padding: 12px; display: flex; flex-direction: column; gap: 10px; }
  .lib { border-right: 1px solid var(--rule); grid-row: 2 / 4; }
  .insp { border-left: 1px solid var(--rule); grid-row: 2 / 4; grid-column: 3; gap: 18px; }
  .insp section { display: grid; gap: 8px; }
  .sources { display: grid; gap: 2px; }
  .src { display: flex; align-items: center; gap: 6px; padding: 6px 8px; border: 0; background: none; text-align: left; cursor: pointer; border-radius: 2px; min-height: 30px; }
  .src:hover { background: #0000000a; } .src.on { background: var(--ink); color: var(--paper); } .src.on .muted { color: #fff9; }
  .mini-i { border: 0; background: none; color: inherit; cursor: pointer; padding: 2px; }
  .ellipsis { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .warn { color: #9c2b1f; margin: 0; }
  .pickbar { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; background: #fff; padding: 8px; border: 1px solid var(--rule); }
  .thumbs { display: grid; grid-template-columns: repeat(3, 1fr); gap: 4px; align-content: start; flex: 1; }
  .th { position: relative; aspect-ratio: 1; padding: 0; border: 0; background: var(--desk); cursor: grab; content-visibility: auto; contain-intrinsic-size: 90px; }
  .th img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .th.picked { outline: 3px solid var(--amber); outline-offset: -3px; }
  .used { position: absolute; right: 3px; bottom: 3px; background: var(--teal); color: #fff; font-size: 11px; border-radius: 9px; padding: 1px 4px; display: flex; gap: 2px; align-items: center; }
  .emptylib { grid-column: 1 / -1; display: grid; gap: 10px; justify-items: center; text-align: center; padding: 30px 10px; }
  .emptylib > i { font-size: 36px; }
  .hint { margin: 0; }
  .desk { background: var(--desk); display: grid; place-items: center; overflow: hidden; position: relative; }
  .spread { display: flex; align-items: flex-start; }
  .pagewrap { position: relative; }
  .pagewrap:not(.cur) { opacity: .75; cursor: pointer; }
  .pnum { position: absolute; left: 0; right: 0; bottom: -20px; text-align: center; }
  .strip { grid-column: 2; border-top: 1px solid var(--rule); display: flex; gap: 14px; align-items: center; padding: 0 14px; overflow-x: auto; }
  .sp { display: flex; flex: none; }
  .mini { position: relative; cursor: pointer; outline-offset: 2px; flex: none; }
  .mini.cur { outline: 2px solid var(--amber); }
  .mini span { position: absolute; bottom: -15px; left: 0; right: 0; text-align: center; font-size: 10px; color: var(--muted); }
  .noint { pointer-events: none; }
  .addp { flex: none; height: 64px; width: 48px; border: 1px dashed var(--muted); background: none; cursor: pointer; display: grid; place-content: center; justify-items: center; }
  .glabel { margin-top: 2px; }
  .layouts { display: grid; grid-template-columns: repeat(4, 1fr); gap: 6px; }
  .layouts.big { grid-template-columns: repeat(auto-fill, minmax(92px, 1fr)); max-height: 60vh; overflow: auto; gap: 14px; }
  .lay { border: 1px solid transparent; background: none; padding: 3px; cursor: pointer; display: grid; gap: 4px; justify-items: center; }
  .lay svg { width: 100%; max-height: 90px; box-shadow: 0 1px 3px #0003; }
  .lay:hover { border-color: var(--rule); } .lay.on { border-color: var(--amber); background: #a9743c18; }
  .swatches { display: flex; flex-wrap: wrap; gap: 6px; }
  .sw { width: 24px; height: 24px; border-radius: 50%; border: 1px solid #0003; cursor: pointer; padding: 0; position: relative; display: grid; place-items: center; }
  .sw.on { outline: 2px solid var(--amber); outline-offset: 2px; }
  .hid { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .sw.custom { background: conic-gradient(red, yellow, lime, cyan, blue, magenta, red); color: #fff; font-size: 12px; }
  .sw.custom input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .dpi { color: var(--teal); } .dpi.ok { color: var(--amber); } .dpi.low { color: #9c2b1f; }
  .modal.wide { width: min(860px, 94vw); }
  .toast { position: fixed; right: 16px; bottom: 16px; background: var(--ink); color: var(--paper); padding: 8px 8px 8px 14px; display: flex; gap: 8px; align-items: center; z-index: 70; }
  .toast .icon { color: var(--paper); }
</style>
