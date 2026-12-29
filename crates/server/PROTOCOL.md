# FastPencil online: the protocol

One server, one volume. It keeps designs, versions and keys, and tells who watches. It never reads a design: the CLI
sends each version as blobs, and the browser draws them. JSON in and out, but for blobs. Errors are
`{"error": "<what happened and what to do>"}` with the right status.

## Who may do what

| Who | How | May |
|---|---|---|
| A key | `Authorization: Bearer fp_<43 base64url characters>` | its role: `view`, `edit` or `admin`, each with all of the one before |
| A browser signed in | cookie `fp_session`, given by `POST /api/login` | the role of its key, until the key is revoked |
| A share link | cookie `fp_share_<design>`, given by `GET /s/<token>` | read that one design, watch it and be seen on it |

| Anyone, on an open server | nothing, and their name in `X-Fastpencil-Name` | `edit` |

A server with `FASTPENCIL_OPEN=1` is for a network that is itself the lock, such as a VPN: a request with no key may do what
an `edit` key does, and no admin key is needed to start. `X-Fastpencil-Name` is UTF-8, percent-encoded, held to the rules of
a name, and is the `by` of what is sent, before the name of a key too; with none it is `Guest`. It proves nothing, and a
server that is not open does not read it. As a browser has nothing to be known by there, such a request must ask for the
host of `FASTPENCIL_URL` (421), and one that writes and has an `Origin` must have ours (403). `GET /api/me` says `"open":true`.

Keys, sessions and share tokens are 32 random bytes. The server keeps only their SHA-256. A key is shown once, when made.
The first admin key comes from `FASTPENCIL_ADMIN_KEY` (at least 32 characters, any form). It works while it is set and is
never stored, and the sessions it opened end when it changes. Cookies are `HttpOnly; SameSite=Lax; Path=/`, and `Secure` when `FASTPENCIL_URL` is https. A request that
writes and is known by a cookie must have an `Origin` equal to that of `FASTPENCIL_URL`, or is refused with 403; so is a
login that sends another `Origin`. Only the `Bearer` scheme of `Authorization` is a key, and it comes before any cookie.
Failed logins and unknown keys are limited to 10 a minute for an address, then a wrong one is 429 with `Retry-After` until
the minute ends. A right key always opens, as a whole office can be behind one address. The address is the last of `X-Forwarded-For` only when
`FASTPENCIL_PROXY=1`. What a caller may not see is 404 for a share or a `view` key where its
being there would tell something, 401 without a valid identity, 403 when the role is too low.

## What there is

A **design** has `id` (16 of `a-z2-7`, random), `name`, `folder` (the workspace it was pushed from, may be empty), `version`
(the latest number, from 1), `updated` (ms since 1970), `by` (who sent that version) and `author` (who sent the first). A **version** is a **manifest**, never changed after:

```json
{"fig": {"hash": "<sha256 hex>", "size": 1},
 "media": [{"name": "images/<sha1>", "hash": "<sha256>", "size": 1, "type": "image/png"}],
 "pages": [{"id": "0:1", "name": "Home", "pack": "<sha256>", "size": 1, "layers": 12}]}
```

`fig` is the design without its media. `pack` is a page ready to draw, a gzip stream. All three kinds are blobs, known by the
SHA-256 of their bytes as sent. The server checks a manifest: hashes are 64 lower hex, sizes are those of the blobs, all
blobs are there, at most 1000 pages and 10000 media, names of at most 200 characters and without control characters, and
`type` one of image/png image/jpeg image/gif image/webp video/mp4 video/quicktime. A field it does not know is refused. A
page `id` is held to the same rule as a name, and so are a design's `name` (not empty), its `folder` and `who`. `layers` are
10000 ids at most, of 64 characters each. A JSON body is 8 MB at most, and 4 KB for `login`.

## Requests

| Request | Role | Answer |
|---|---|---|
| `GET /health` | none | `{"ok":true,"version":"0.1.0"}` once the database answers |
| `POST /api/login` `{"key"}` | none | 204 and the session cookie, for 30 days |
| `POST /api/logout` | session | 204. A key has no session to end: 400. A share: 403 |
| `GET /api/me` | any | `{"name","role"}`; for a share `{"name":"Guest","role":"share"}` |
| `GET /api/designs` | view | `{"designs":[design]}`, newest first. `?folder=` and `?name=` keep exact ones |
| `POST /api/designs` `{"name","folder","manifest","who"?}` | edit | 201, the design. The same folder and name twice is 409 with `{"error","id"}` |
| `GET /api/designs/<id>` | view, share | the design with `"manifest"` of its latest version; `?version=n` for another, with `version`, `updated` and `by` of that one. A share gets the latest, or one that was the latest less than a minute ago |
| `PATCH /api/designs/<id>` `{"name"?,"folder"?}` | edit | the design |
| `DELETE /api/designs/<id>` | admin | 204. It is hidden, its live streams end, and its blobs stay for 30 days. `POST …/restore` (admin) undoes it: 200 and the design, 409 if its folder and name were taken meanwhile, 404 after the 30 days |
| `GET /api/designs/<id>/versions` | view | `{"versions":[{"version","at","by","who"}]}`, newest first, 200 at most, `?before=n` |
| `POST /api/designs/<id>/versions` `{"base":n,"fig"?,"manifest","who"?,"layers"?:["1:2"]}` | edit | 201 `{"version":n+1}`; **409 `{"error","version":m}`** when the latest is not `base`, or its `fig` has another hash than the `fig` sent, as after a backup is restored. `base` is judged first: one from the latest that equals its manifest is 200 `{"version":n}` and makes no version |
| `POST /api/missing` `{"hashes":[…]}` (10000 at most) | edit | `{"missing":[…]}` |
| `PUT /api/blobs/<sha256>` raw bytes | edit | 201, or 200 if it is there. Streamed to disk and hashed on the way; 400 if the hash differs, 413 past `FASTPENCIL_MAX_BLOB` (default 104857600) |
| `GET /api/designs/<id>/blobs/<sha256>` | view, share | the bytes, if a version of this design names it (for a share: the latest version, or one that was the latest less than a minute ago). `Cache-Control: private, max-age=31536000, immutable`, `ETag`, one `Range`. A pack goes as `application/octet-stream` with `Content-Encoding: gzip`. Media has its `type`. The `fig` is an attachment, and 404 for a share, which is to look |
| `POST /api/designs/<id>/shares` | edit | 201 `{"id","url"}`, `url` being `<FASTPENCIL_URL>/s/<token>` |
| `GET /api/designs/<id>/shares`, `DELETE …/shares/<share id>` | edit | `{"shares":[{"id","at","by"}]}`; 204. Those watching by it are cut off at once |
| `GET /api/keys`, `POST /api/keys` `{"name","role"}`, `DELETE /api/keys/<id>` | admin | `{"keys":[{"id","name","role","at"}]}`, without their secret; 201 `{"id","name","role","key"}`; 204, and what the key had open ends at once |
| `GET /api/designs/<id>/live` | view, share | server-sent events, below |
| `POST /api/designs/<id>/here` | view, share | 204, below |
| `GET /s/<token>` | none | 303 to `/d/<id>` with the share cookie, for 30 days, or 404 |
| `GET /`, `/d/<id>`, `/assets/*` | none | the page and its files, from `FASTPENCIL_WEB` |
| `GET /sw.js` | none | `assets/sw.js`: takes the place of the service worker OpenPencil left in a browser, and signs off |

## Live

`GET /live` sends `retry: 1000`, then events, each with JSON data, and a comment line every 15 s:

- `version` `{"version","by","who","layers":[ids]}`: first the latest, at once and with no `layers`, then each new one. No
  event is needed to be right: whoever connects learns the latest version, so what was missed does not matter.
- `here` `{"people":[{"id","name","role","page","x","y"}]}`: all who watch, at first and on a change, at most 20 times a
  second for a design. `x` and `y` are in the page's units, or null.

`POST /here` `{"id","name"?,"page"?,"x"?,"y"?}`: `id` is 8 to 32 characters the browser made up for its tab. One not heard of
for 30 s is gone, and `{"id","gone":true}` says so at once. The name of a key wins over the one sent; a guest's is at most 40
characters. A guest with no name is `Guest`. Guests take half the places at most, so a link that got around leaves room for those with a key. An `id` belongs to the key or share that first used it, 409 for any other. At
most 500 watch a design and 500 are on it, then 429. A slow reader loses old events and never holds others up, and one that
takes nothing for a minute is cut off. A stream ends when its key, session or share is revoked or runs out, when the design is
deleted and when the server stops. It is sent with `Connection: close` and `X-Accel-Buffering: no`.

## What it keeps

`FASTPENCIL_DATA` (default `/data`): `fastpencil.db` (SQLite, WAL, `synchronous=FULL`) and `blobs/ab/abcdef…`. A blob is written
beside its place, synced, then renamed; what an upload cut short left is removed. A blob no version names is removed a day
after it was last sent or `missing` last said it is there. Copying the folder with the server
stopped, or `fastpencil-server backup <dir>` while it runs, is a whole backup.

One server at a time has the folder. A second one waits up to 5 minutes for the first to stop: `/health` answers 200 with
`"waiting":true` and other requests are held, for 30 s at most and then 503. So a platform that starts the new version
before it stops the old one replaces it with nothing lost.
