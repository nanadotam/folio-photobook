<script>
  // One page, drawn in mm × scale. Same geometry as the PDF exporter.
  import { pageFrames, pageStyle, photoRect, turnedAspect, blockRect } from '../../shared/geometry.js';
  import { thumbUrl } from '../lib/api.svelte.js';

  let { book, page, scale = 2, interactive = false, selected = -1, thumb = 1200, aspects = {},
        selectedText = -1, onselect, ondropphoto, onpan, onzoom, onswap, onselecttext, onmovetext } = $props();

  const frames = $derived(pageFrames(book, page));
  const style = $derived(pageStyle(book, page));
  const at = (r) => `left:${r.x * scale}px;top:${r.y * scale}px;width:${r.w * scale}px;height:${r.h * scale}px`;
  const shift = { left: '0', right: '-100%', center: '-50%' };
  let over = $state(-1);

  function img(i, frame) {
    const slot = page.slots[i];
    const p = slot?.photo && book.photos[slot.photo];
    if (!p) return null;
    const a = p.aspect || aspects[p.id] || 1.5;
    const r = photoRect(frame, turnedAspect(a, slot), slot);
    const turn = slot.turn || 0;
    // A sideways photo is drawn at its own shape, then turned about the centre of where it belongs.
    const [w, h] = turn % 2 ? [r.h, r.w] : [r.w, r.h];
    return { src: thumbUrl(p, thumb), x: (r.x - frame.x + (r.w - w) / 2) * scale, y: (r.y - frame.y + (r.h - h) / 2) * scale, w: w * scale, h: h * scale, turn };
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
  function grabText(e, i) {
    if (!interactive) return;
    e.stopPropagation(); e.preventDefault();
    onselecttext?.(i);
    let lx = e.clientX, ly = e.clientY, moved = false;
    const move = (ev) => {
      if (!moved && Math.hypot(ev.clientX - lx, ev.clientY - ly) < 3) return;
      onmovetext?.(i, (ev.clientX - lx) / scale / book.size.w, (ev.clientY - ly) / scale / book.size.h, !moved);
      moved = true; lx = ev.clientX; ly = ev.clientY;
    };
    const up = () => { removeEventListener('pointermove', move); removeEventListener('pointerup', up); };
    addEventListener('pointermove', move); addEventListener('pointerup', up);
  }
</script>

<div class="page" style:width="{book.size.w * scale}px" style:height="{book.size.h * scale}px" style:background={style.background}>
  {#each frames as f}{#if f.mat}<div class="block mat" style={at(f.mat)} style:background={style.mat.color}></div>{/if}{/each}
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
        <img src={im.src} alt="" draggable="false" style:left="{im.x}px" style:top="{im.y}px" style:width="{im.w}px" style:height="{im.h}px" style:transform={im.turn ? `rotate(${im.turn * 90}deg)` : null} />
      {:else if interactive}
        <i class="ph ph-image"></i>
      {/if}
    </div>
  {/each}
  {#each page.blocks || [] as b}<div class="block" style={at(blockRect(book, b))} style:background={b.color}></div>{/each}
  {#each page.texts || [] as t, i (t.id)}
    {@const em = t.size * book.size.h * scale}
    <div class="text" class:live={interactive} class:sel={interactive && selectedText === i} role="button" tabindex="-1"
      style:left="{t.x * 100}%" style:top="{t.y * 100}%" style:font-family="'{t.font}'" style:font-size="{em}px" style:line-height={t.lh ?? 1.2}
      style:color={t.color} style:text-align={t.align || 'center'} style:background={t.bg || null} style:padding={t.bg ? `0 ${em * 0.22}px` : null}
      style:transform="rotate({t.rot || 0}deg) translate({shift[t.align || 'center']}, -50%)"
      onpointerdown={(e) => grabText(e, i)} onclick={(e) => { if (interactive) e.stopPropagation(); }} onkeydown={() => {}}>{t.text}</div>
  {/each}
</div>

<style>
  .block { position: absolute; pointer-events: none; }
  .mat { box-shadow: 0 1px 3px #0002; }
  .text { position: absolute; white-space: pre; transform-origin: 0 0; pointer-events: none; width: max-content; z-index: 3; }
  .text.live { pointer-events: auto; cursor: move; user-select: none; }
  .text.live:hover { outline: 1px dashed var(--amber); }
  .text.sel { outline: 2px solid var(--amber) !important; }
  .page { position: relative; overflow: hidden; box-shadow: 0 1px 2px #0002, 0 10px 30px #0001; flex: none; }
  .slot { position: absolute; overflow: hidden; }
  .slot img { position: absolute; max-width: none; user-select: none; pointer-events: none; }
  .empty { background: #8a8f8a2e; display: grid; place-items: center; color: #8a8f8a; font-size: 22px; outline: 1px dashed #8a8f8a90; outline-offset: -1px; }
  .sel { outline: 2px solid var(--amber); outline-offset: -2px; cursor: grab; z-index: 2; }
  .sel:active { cursor: grabbing; }
  .over { outline: 3px solid var(--teal); outline-offset: -3px; }
</style>
