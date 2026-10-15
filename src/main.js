import { mount } from 'svelte';
import '@phosphor-icons/web/regular';
import '@phosphor-icons/web/fill';
import './app.css';
import App from './App.svelte';

mount(App, { target: document.getElementById('app') });

// Hosted copy: fonts come from the Folio server on this Mac.
import { BASE } from './lib/api.svelte.js';
if (BASE) {
  const css = [...document.styleSheets].flatMap((s) => { try { return [...s.cssRules]; } catch { return []; } });
  const st = document.createElement('style');
  st.textContent = css.filter((r) => r instanceof CSSFontFaceRule).map((r) => r.cssText.replace(/url\("?\/fonts\//g, `url("${BASE}/fonts/`)).join('\n');
  document.head.append(st);
}
