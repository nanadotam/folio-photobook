<script>
  import { PAGE_SIZES, makeSize, toMM, fromMM } from '../../shared/geometry.js';
  let { title = 'Book size', name = null, size, bleed = 3, showScale = false, onsave, onclose } = $props();

  let preset = $state(size?.preset || 'a4');
  let orient = $state(size && size.w > size.h ? 'landscape' : 'portrait');
  let unit = $state(size?.unit || 'mm');
  let w = $state(+fromMM(size?.w || 210, size?.unit || 'mm').toFixed(2));
  let h = $state(+fromMM(size?.h || 297, size?.unit || 'mm').toFixed(2));
  let bl = $state(bleed);
  let scaleSpacing = $state(true);
  let bookName = $state(name ?? '');

  function pick(id) {
    preset = id;
    if (id !== 'custom') { const s = makeSize(id, orient, unit); w = +fromMM(s.w, unit).toFixed(2); h = +fromMM(s.h, unit).toFixed(2); }
  }
  function flip(o) { if (o !== orient) { orient = o; [w, h] = [h, w]; } }
  function setUnit(u) { w = +fromMM(toMM(w, unit), u).toFixed(2); h = +fromMM(toMM(h, unit), u).toFixed(2); unit = u; }
  function save() {
    onsave({ name: bookName.trim() || 'Untitled book', size: { preset, w: toMM(w, unit), h: toMM(h, unit), unit }, bleed: +bl, scaleSpacing });
  }
</script>

<div class="modal-bg" onclick={onclose} role="presentation">
  <form class="modal" onclick={(e) => e.stopPropagation()} onsubmit={(e) => { e.preventDefault(); save(); }} role="presentation">
    <h2 class="display" style="font-size:22px">{title}</h2>
    {#if name !== null}
      <label class="field"><span>Name</span><input type="text" bind:value={bookName} placeholder="2026" autofocus /></label>
    {/if}
    <label class="field"><span>Book size</span>
      <select value={preset} onchange={(e) => pick(e.target.value)}>
        {#each PAGE_SIZES as p}<option value={p.id}>{p.name}</option>{/each}
        <option value="custom">Custom size…</option>
      </select>
    </label>
    <div class="row">
      <div class="seg">
        <button type="button" class:on={orient === 'portrait'} onclick={() => flip('portrait')}><i class="ph ph-rectangle" style="transform:rotate(90deg)"></i> Portrait</button>
        <button type="button" class:on={orient === 'landscape'} onclick={() => flip('landscape')}><i class="ph ph-rectangle"></i> Landscape</button>
      </div>
      <span class="grow"></span>
      <div class="seg">{#each ['mm', 'cm', 'in'] as u}<button type="button" class:on={unit === u} onclick={() => setUnit(u)}>{u}</button>{/each}</div>
    </div>
    <div class="row">
      <label class="field grow"><span>Width ({unit})</span><input type="number" step="any" bind:value={w} oninput={() => (preset = 'custom')} /></label>
      <label class="field grow"><span>Height ({unit})</span><input type="number" step="any" bind:value={h} oninput={() => (preset = 'custom')} /></label>
      <label class="field grow"><span>Bleed (mm)</span><input type="number" step="0.5" min="0" bind:value={bl} /></label>
    </div>
    {#if showScale}
      <label class="row small"><input type="checkbox" bind:checked={scaleSpacing} /> Scale margins and gaps with the page</label>
    {/if}
    <div class="row"><span class="grow"></span><button type="button" class="btn ghost" onclick={onclose}>Cancel</button><button class="btn">{name !== null ? 'Create book' : 'Apply'}</button></div>
  </form>
</div>
