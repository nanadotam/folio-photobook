#!/usr/bin/env python3
"""Make a Folio book from every photo in ~/Pictures/Folio/Google Photos * folders, one section per month.
usage: fill_book.py "Book name" LOOK [density] [skip_similar 0/1]"""
import json, sys, os, glob, time, urllib.request, urllib.parse, datetime

API = "http://localhost:4848"
name, look = sys.argv[1], sys.argv[2]
density = float(sys.argv[3]) if len(sys.argv) > 3 else 1.0
skip = len(sys.argv) > 4 and sys.argv[4] == "1"

def call(path, body=None, method=None):
    req = urllib.request.Request(API + path, data=None if body is None else json.dumps(body).encode(),
                                 headers={"content-type": "application/json"}, method=method)
    return json.load(urllib.request.urlopen(req, timeout=600))

photos, seen = [], set()
for d in sorted(glob.glob(os.path.expanduser("~/Pictures/Folio/Google Photos 2026-12-30 *"))):
    for p in call("/api/local/list?path=" + urllib.parse.quote(d))["photos"]:
        key = (p["name"].lower(), p["bytes"])
        if key in seen: continue
        seen.add(key); photos.append(p)
photos.sort(key=lambda p: p["mtime"])
months = {}
for p in photos:
    m = datetime.datetime.fromtimestamp(p["mtime"] / 1000)
    if m.year != 2026: continue
    months.setdefault(m.month, []).append(p["id"])
sections = [{"title": datetime.date(2026, m, 1).strftime("%B"), "photos": ids} for m, ids in sorted(months.items())]
print(len(photos), "photos;", {s["title"]: len(s["photos"]) for s in sections}, flush=True)

size = {"w": 210, "h": 297}
job = call("/api/autobuild", {"look": look, "size": size, "bleed": 3, "photos": photos, "sections": sections,
                              "title": name, "sub": "2026", "dividers": True, "skip_similar": skip, "density": density, "seed": 1})
jid = job["id"]
result = None
while result is None:
    time.sleep(5)
    with urllib.request.urlopen(API + "/api/jobs/stream", timeout=30) as r:
        t0 = time.time()
        for line in r:
            line = line.decode().strip()
            if not line.startswith("data:"): continue
            j = json.loads(line[5:])
            if j.get("id") != jid: continue
            if j["status"] == "done": result = j["result"]; break
            if j["status"] == "error": sys.exit("build failed: " + j.get("error", ""))
            if time.time() - t0 > 20: print("…", j.get("done"), "/", j.get("total"), flush=True); break

book = call("/api/books", {"name": name, "size": {**size, "preset": "a4", "unit": "mm"}, "bleed": 3})
book.update({"pages": result["pages"], "photos": result["photos"], "look": result["look"], "seed": result["seed"]})
book["defaults"] = {**book.get("defaults", {}), **result["defaults"]}
call("/api/books/" + book["id"], book, "PUT")
print("book", book["id"], "pages", len(result["pages"]), "placed", result["placed"], "skipped", result["skipped"] if isinstance(result["skipped"], int) else len(result["skipped"]))
