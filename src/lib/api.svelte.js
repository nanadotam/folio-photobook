// Same origin when served by the local server; the Vercel copy talks to the server on this Mac.
export const BASE = ['localhost', '127.0.0.1'].includes(location.hostname) ? '' : 'http://localhost:4848';

export async function api(path, opts = {}) {
  const res = await fetch(BASE + path, {
    ...opts,
    headers: opts.body && !(opts.body instanceof Blob) && !(opts.body instanceof File) ? { 'Content-Type': 'application/json', ...opts.headers } : opts.headers,
    body: opts.body && typeof opts.body === 'object' && !(opts.body instanceof Blob) ? JSON.stringify(opts.body) : opts.body,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || res.statusText);
  return data;
}

export const thumbUrl = (p, s = 360) => p.type === 'drive'
  ? `${BASE}/api/thumb?type=drive&id=${p.driveId}&s=${s}`
  : `${BASE}/api/thumb?path=${encodeURIComponent(p.path)}&s=${s}`;

/* jobs: one SSE stream for all progress bars */
export const jobs = $state({ list: [] });
export function listenJobs() {
  const es = new EventSource(BASE + '/api/jobs/stream');
  es.onmessage = (e) => {
    const j = JSON.parse(e.data);
    const i = jobs.list.findIndex((x) => x.id === j.id);
    // Work that finished before this page opened is replayed on connect; keep it for waitJob, but don't show it.
    if (i >= 0) jobs.list[i] = { ...j, quiet: jobs.list[i].quiet }; else jobs.list.push({ ...j, quiet: j.status !== 'running' });
    if (j.status === 'done') setTimeout(() => (jobs.list = jobs.list.filter((x) => x.id !== j.id)), 4000);
  };
  return es;
}
export function waitJob(id) {
  return new Promise((ok, fail) => {
    const t = setInterval(() => {
      const j = jobs.list.find((x) => x.id === id);
      if (j?.status === 'done') { clearInterval(t); ok(j.result); }
      if (j?.status === 'error') { clearInterval(t); fail(new Error(j.error)); }
    }, 200);
  });
}

/** Aspect ratio of a photo from its preview (cached). */
const aspects = new Map();
export function aspectOf(p) {
  if (aspects.has(p.id)) return Promise.resolve(aspects.get(p.id));
  return new Promise((ok) => {
    const img = new Image();
    img.onload = () => { const a = img.naturalWidth / img.naturalHeight; aspects.set(p.id, a); ok(a); };
    img.onerror = () => ok(1.5);
    img.src = thumbUrl(p);
  });
}

/** Sign in to Google, choose photos in its window, and get them back as a folder on this Mac. */
export async function pickGooglePhotos() {
  // Opened straight away: browsers block windows that open after a wait.
  const win = window.open('', '_blank');
  try {
    const { url, job } = await api('/api/google-photos/start', { method: 'POST' });
    if (!win) throw new Error('Your browser blocked the Google window. Allow pop-ups for this page and try again.');
    win.opener = null;
    win.location = url;
    return await waitJob(job);
  } catch (e) { if (win && !win.closed) win.close(); throw e; }
}
