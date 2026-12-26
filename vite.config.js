import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// `npm run dev` gives the editor hot reload; photos, books and PDFs come from the Rust server on 4848.
const folio = { target: 'http://localhost:4848', changeOrigin: true };
export default defineConfig({ plugins: [svelte()], server: { proxy: { '/api': folio, '/fonts': folio } } });
