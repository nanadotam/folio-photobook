# Folio: photo book maker

Lays photos into page templates and exports a print PDF you can still edit in Illustrator. No cloud storage.

```
npm install
npm start          # builds, then serves http://localhost:4848
npm run dev        # hot reload
```

- **Books** live in `~/PhotoBooks/<book>/`: `book.json` holds the layout and where every photo comes from
  (a path on this Mac or a Google Drive file id), `imported/` holds photos dropped into the app, `exports/` holds PDFs.
  Deleted books go to `~/PhotoBooks/.trash`.
- **Photos** come from folders on this Mac (native picker), shared Google Drive folders ("Anyone with the link",
  API key `GOOGLE_API_KEY` in `.env.local`, same as FrameTV), or files dropped onto the window.
  Only small previews load while you design (cached in `~/PhotoBooks/.cache`, so they work offline).
  Full originals download only at export time, or ahead of time with the cloud button on a Drive folder.
- **Export**: trim size + bleed (default 3 mm) with TrimBox/BleedBox set. Photos are either cropped to their frames
  (lighter) or kept whole inside clipping masks (re-croppable in Illustrator). Print = 300 DPI, Preview = small file to share.
  "Save to Google Drive" writes into the Drive for desktop folder `My Drive/Photo Books/`.
- **Hosted copy** (Vercel) is the same editor; it talks to the server on this Mac at `localhost:4848`, so `npm start` must be running.
- Layouts, sizes and crop maths are in `shared/geometry.js`, shared by the editor and the exporter. `npm test` runs its tests;
  `node scripts/ui-test.mjs <url> <bookId>` is a headless smoke test.
