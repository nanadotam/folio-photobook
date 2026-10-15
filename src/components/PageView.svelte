<script>
  // One page, drawn in mm × scale. Same geometry as the PDF exporter.
  import { pageFrames, pageStyle, photoRect } from '../../shared/geometry.js';
  import { thumbUrl } from '../lib/api.svelte.js';

  let { book, page, scale = 2, interactive = false, selected = -1, thumb = 1200, aspects = {},
        onselect, ondropphoto, onpan, onzoom, onswap } = $props();

  const frames = $derived(pageFrames(book, page));
  const bg = $derived(pageStyle(book, page).background);
  let over = $state(-1);

  function img(i, frame) {
    const slot = page.slots[i];
    const p = slot?.photo && book.photos[slot.photo];
    if (!p) return null;
    const a = p.aspect || aspects[p.id] || 1.5;
    const r = photoRect(frame, a, slot);
    return { src: thumbUrl(p, thumb), x: (r.x - frame.x) * scale, y: (r.y - frame.y) * scale, w: r.w * scale, h: r.h * scale };
  }

  function down(e, i) {
    if (!interactive) return;
    if (selected !== i || !page.slots[i]?.photo) return;
    e.preventDefault();
    let lx = e.clientX, ly = e.clientY;
    const move = (ev) => { onpan?.(i, (ev.clientX - lx) / scale, (ev.clientY - ly) / scale, false); lx = ev.clientX; ly = ev.clientY; };
    const up = () => { removeEventListener('pointermove', move); removeEventListener('pointerup', up); onpan?.(i, 0, 0, true); };
    onpan?.(i, 0, 0, 'start');
    addEventListener('pointermove', move); addEventListener('pointerup', up);
  }
</script>

<div class="page" style:width="{book.size.w * scale}px" style:height="{book.size.h * scale}px" style:background={bg}>
  {#each frames as f, i}
    {@const im = img(i, f)}
    <div class="slot" class:empty={!im} class:sel={interactive && selected === i} class:over={over === i}
      style:left="{f.x * scale}px" style:top="{f.y * scale}px" style:width="{f.w * scale}px" style:height="{f.h * scale}px"
      draggable={interactive && !!im && selected !== i}
      role="button" tabindex="-1"
      onclick={(e) => { e.stopPropagation(); onselect?.(i); }}
      onkeydown={() => {}}
      onpointerdown={(e) => down(e, i)}
      onwheel={(e) => { if (interactive && selected === i && im) { e.preventDefault(); onzoom?.(i, -e.deltaY * 0.004); } }}
      ondragstart={(e) => e.dataTransfer.setData('folio/slot', String(i))}
      ondragover={(e) => { if (interactive) { e.preventDefault(); over = i; } }}
      ondragleave={() => (over = -1)}
      ondrop={(e) => { e.preventDefault(); over = -1;
        const s = e.dataTransfer.getData('folio/slot'); const ph = e.dataTransfer.getData('folio/photo');
        if (s !== '') onswap?.(+s, i); else if (ph) ondropphoto?.(i, JSON.parse(ph)); }}>
      {#if im}
        <img src={im.src} alt="" draggable="false" style:left="{im.x}px" style:top="{im.y}px" style:width="{im.w}px" style:height="{im.h}px" />
      {:else if interactive}
        <i class="ph ph-image"></i>
      {/if}
    </div>
  {/each}
</div>

<style>
  .page { position: relative; overflow: hidden; box-shadow: 0 1px 2px #0002, 0 10px 30px #0001; flex: none; }
  .slot { position: absolute; overflow: hidden; }
  .slot img { position: absolute; max-width: none; user-select: none; pointer-events: none; }
  .empty { background: #1b1e1c0f; display: grid; place-items: center; color: #1b1e1c40; font-size: 22px; outline: 1px dashed #1b1e1c30; outline-offset: -1px; }
  .sel { outline: 2px solid var(--amber); outline-offset: -2px; cursor: grab; z-index: 2; }
  .sel:active { cursor: grabbing; }
  .over { outline: 3px solid var(--teal); outline-offset: -3px; }
</style>
