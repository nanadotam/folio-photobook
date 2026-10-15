// Long-running work (previews, Drive downloads, PDF export) reports progress here; the app listens on one SSE stream.
import { randomUUID } from 'node:crypto';

const jobs = new Map();
const listeners = new Set();

function emit(job) {
  const data = `data: ${JSON.stringify(view(job))}\n\n`;
  for (const res of listeners) res.write(data);
}
const view = ({ id, kind, title, status, done, total, detail, result, error, bookId }) => ({ id, kind, title, status, done, total, detail, result, error, bookId });

export function startJob({ kind, title, total = 0, bookId }, work) {
  const job = { id: randomUUID().slice(0, 8), kind, title, bookId, status: 'running', done: 0, total, detail: '' };
  jobs.set(job.id, job);
  let last = 0;
  const api = {
    set(patch) {
      Object.assign(job, patch);
      const now = Date.now();
      if (now - last > 120 || job.done === job.total) { last = now; emit(job); }
    },
    tick(detail) { api.set({ done: job.done + 1, detail: detail ?? job.detail }); },
  };
  emit(job);
  Promise.resolve()
    .then(() => work(api))
    .then((result) => Object.assign(job, { status: 'done', result, done: job.total || job.done }))
    .catch((e) => { console.error(`[job ${kind}]`, e); Object.assign(job, { status: 'error', error: e.message }); })
    .finally(() => { emit(job); setTimeout(() => jobs.delete(job.id), 10 * 60_000); });
  return view(job);
}

export function streamJobs(req, res) {
  res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-cache', Connection: 'keep-alive' });
  res.write(': hi\n\n');
  for (const j of jobs.values()) res.write(`data: ${JSON.stringify(view(j))}\n\n`);
  listeners.add(res);
  const ping = setInterval(() => res.write(': ping\n\n'), 20_000);
  req.on('close', () => { clearInterval(ping); listeners.delete(res); });
}

/** Run fn over items with a concurrency limit. */
export async function pool(items, limit, fn) {
  let i = 0;
  const run = async () => { while (i < items.length) { const k = i++; await fn(items[k], k); } };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, run));
}
