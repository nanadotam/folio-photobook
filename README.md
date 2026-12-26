# Folio

A photo book maker that runs on your own Mac. Point it at a folder, pick a look, and it lays the whole book out. Change anything, then export a PDF a print shop can use. Nothing is uploaded.

```
./folio      # builds itself when needed, starts, and opens http://localhost:4848
```

Needs macOS, Rust and Node (Node only to build the editor). Photos on your Mac work straight away. For Google, copy `.env.example` to `.env.local` and fill in what you want:

- **Drive folders**: `GOOGLE_API_KEY`, from a Google Cloud project with the Drive API on.
- **Google Photos**: `GOOGLE_OAUTH_CLIENT_ID` and `GOOGLE_OAUTH_CLIENT_SECRET`, from a *Web application* OAuth client in a project with the Google Photos Picker API on. Add `http://localhost:4848/api/google-photos/callback` as an authorised redirect URI. You choose photos in Google's window and Folio copies only those, into `~/Pictures/Folio`. The sign-in isn't saved.

## Making a book

1. **New book**: choose a look, a size, and a folder on this Mac, photos from Google Photos, or a Drive folder shared as "Anyone with the link".
2. **Build**: near-identical shots are dropped (the sharpest stays), photos go in date order, and each page gets the layout that crops them least. Faces are found on this Mac and kept in frame. Pages always come to a multiple of four, which stapled books need.
3. **Edit**: drag photos between frames, scroll to zoom, turn them, change layouts, add words. **Looks** restyles or reshuffles the whole book; Undo brings the old one back.
4. **Export PDF**: Print (300 DPI originals) or Preview (small, to share).

| Look | |
|---|---|
| Proof I Went Outside | The 2025 book, rebuilt from photos of its pages |
| White Space | One or two photos a page, serif title |
| Contact Sheet | Black pages, tight grids, orange date stamps |
| The Issue | Magazine: photos to the edge, big headlines |
| Scrapbook | Cream paper, instant-print borders, handwriting |

Layout advice and what to ask the print shop: [docs/GUIDE.md](docs/GUIDE.md).

## How it fits together

- `rust/` is the server, one binary with the editor inside: `photos` (reading, previews), `drive`, `google_photos`, `faces` (Apple Vision), `auto` (the book builder), `pdf`, `jobs`.
- `src/` is the Svelte editor. `shared/layouts.json` and `shared/looks.json` are read by both sides: add a layout or a look there and it appears everywhere.
- `shared/geometry.js` and `rust/geometry.rs` do the same maths. `npm test` checks they agree.
- Books live in `~/PhotoBooks/<book>/` (`book.json`, `imported/`, `exports/`). Deleted books go to `~/PhotoBooks/.trash`. `~/PhotoBooks/.cache` can be deleted any time.
- In the PDF, photos keep their own colour profile, words are outlines, and TrimBox and BleedBox are set.
- The server only answers this Mac and the hosted editor at folio-photobook.vercel.app.

`npm run dev` gives the editor hot reload (keep `./folio` running too). `node scripts/ui-test.mjs http://localhost:4848 <photo folder>` walks through the app in a browser. The Node version of the server is tagged `node-v1`.

Fonts in `fonts/` are open licence (SIL OFL or Apache 2.0), from Google Fonts and Inter.
