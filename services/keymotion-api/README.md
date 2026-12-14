# keymotion-api

Keymotion's Cloudflare Worker. It takes usage events, reports and inbox
requests from the app. Plan and decisions: 1.4.0 tracking skeleton
(stage 2), Konu 1, 2 and 8.

| Route | What |
|---|---|
| `GET /v1/health` | `{ ok, stage }` |
| `POST /v1/events` | Usage events. Only the names, features and fields in `src/validate.ts`; anything else is refused. Stored in Analytics Engine (kept 3 months) with the country Cloudflare sees at the edge. The IP is never read or stored. |
| `POST /v1/reports` | A report the user chose to send. Stored in D1 (EU jurisdiction). The same text from the same device within 24 hours counts once. At most 5 reports per device per day. |
| `GET /v1/inbox` | The signed document everyone downloads: announcements, kill switches, minimum version. |
| `POST /v1/inbox/mine` | A device's reports and our replies, for the holder of its inbox key (the Worker only keeps the key's SHA-256). |
| `POST /v1/forget` | "Delete my data": the device's reports, replies and e-mail address go at once, for the holder of its inbox key; the hourly job then clears the issue text and comments that carried them in `keymotion-inbox`. Usage events aren't linked to the key and expire after three months. |

Every route except `/v1/health` answers only a `Keymotion/<version>` user
agent. Workers Logs are off (`observability.enabled = false`), so request
headers and IPs are not kept.

## The hourly job

Every hour (`7 * * * *`) the Worker:

1. Opens an issue in the private `keymotion-inbox` repository for each new
   report. A report of a problem that already has an open issue (same kind,
   keyboard and error key or fingerprint) becomes a comment on that issue.
   At most 50 new issues a day; the rest wait for the next day. The e-mail
   address stays in D1; the issue only says whether there is one.
2. Takes our replies from those issues into D1, where the app reads them.
   Only comments by the repository's owner count:
   - `/cevap <text>`: a reply.
   - `/cozuldu <version> <text>`: solved in that version; the app offers the update.

When GitHub turns the Worker away (expired token, rate limit) or is down,
nothing is given up: the job tries again the next hour, and on 401, 403 or
429 it stops that step until then. A report GitHub refuses for itself (for
example 422) is left out after three tries. A deletion stays queued until
GitHub says the comment or issue is gone. Workers Logs are off, so each
step's last failure (time, GitHub's status, where) is kept in `meta`:

```sh
pnpm exec wrangler d1 execute keymotion-api --remote --command "SELECT name, value FROM meta WHERE name LIKE 'failure:%'"
```

It needs the `GITHUB_TOKEN` secret: a fine-grained token with Issues read
and write on `keymotion-inbox` only (expires 2027-12-13; renew before).
Set it in the dashboard (Worker › Settings › Variables and secrets) or with
`pnpm exec wrangler secret put GITHUB_TOKEN [--env staging]`.

## Develop

```sh
pnpm install
pnpm test        # Vitest; D1 runs on Node's SQLite with the real migrations
pnpm typecheck
pnpm dev         # local Worker (wrangler dev)
```

## Deploy

Staging first, then production. Both need `wrangler login` on the account:

```sh
pnpm exec wrangler d1 migrations apply keymotion-api-staging --remote --env staging
pnpm deploy:staging
pnpm exec wrangler d1 migrations apply keymotion-api --remote
pnpm deploy
```

Addresses: `https://keymotion-api-staging.keymotion.workers.dev`,
`https://keymotion-api.keymotion.workers.dev`.

## Newer apps, older Worker

An event name or feature id this Worker doesn't know yet is left out (never
stored) and the rest of the batch is kept, so an app release doesn't have to
wait for a deploy. The reply says how many were skipped (`skipped`). Deploy
after a merge that adds events or feature ids, so they start being counted.

## Staged updates

The app's updater asks `GET /v1/update/latest.json?bucket=0..99` before
GitHub. The share of PCs that get a new version is `rollout_percent` in
`meta` (everyone when unset):

```sh
pnpm exec wrangler d1 execute keymotion-api --remote --command "INSERT INTO meta (name, value) VALUES ('rollout_percent', '10') ON CONFLICT (name) DO UPDATE SET value = excluded.value"
```

## The signed notice list

`GET /v1/inbox` serves one document, signed offline with the ECDSA P-256 key
in `%USERPROFILE%\.keymotion\inbox-signing-key.pem` (keep a copy in a
password manager). The app checks it with the public key in
`app/src-tauri/src/remote.rs`, never takes an older one, and only lets it
pause writes or ask for an update. To publish (see `tools/inbox/example.json`):

```sh
node tools/inbox/sign.mjs sign doc.json > doc.sql
pnpm exec wrangler d1 execute keymotion-api --remote --file doc.sql
```

The document:

```json
{
  "v": 1,
  "kind": "inbox",
  "issued": "2026-12-13T02:00:00Z",
  "minVersion": null,
  "pause": [{ "feature": "screen.picture", "models": ["ajazz-ak980-pro"], "firmware": ["1.06"], "until": "2026-12-20T00:00:00Z" }]
}
```

`GET /v1/recognition` serves a newer copy of the app's "What AJAZZ says"
table (`crates/kb-devices/recognition.toml` as JSON: `usb`, `codes`,
`makers`), signed with the same key: `sign table.json --name recognition`.

Both are signed with one key, so the signed text says which document it is:
`sign.mjs` writes `"kind"` from `--name` (`inbox`, the default, or
`recognition`), and refuses a document whose `kind` says otherwise, the
other document's fields, or a field it doesn't know (a misspelling). The app
refuses a document of the other kind, of no kind or holding the other
document's fields, and keeps the last one it took: a recognition table
served as the notice list would otherwise read as one with no pause. A field
the app doesn't know is left out, so a later version can add one.

## Switches

Stop taking reports (for example during abuse) and start again:

```sh
pnpm exec wrangler d1 execute keymotion-api --remote --command "INSERT INTO switches (name, on_since) VALUES ('reports_paused', datetime('now'))"
pnpm exec wrangler d1 execute keymotion-api --remote --command "DELETE FROM switches WHERE name = 'reports_paused'"
```
