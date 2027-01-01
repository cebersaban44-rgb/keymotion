# keymotion-api

Keymotion's Cloudflare Worker. It takes usage events, reports, inbox
requests and survey answers from the app. Plan and decisions: 1.4.0 tracking skeleton
(stage 2), Konu 1, 2 and 8.

| Route | What |
|---|---|
| `GET /v1/health` | `{ ok, stage }` |
| `POST /v1/events` | Usage events. Only the names, features and fields in `src/validate.ts`; anything else is refused. Stored in full in D1 (`usage_batches`, deleted after 90 days) and in Analytics Engine (kept 3 months, but only a sample of what one device sends at once) with the country Cloudflare sees at the edge. The IP is never read or stored. |
| `POST /v1/reports` | A report the user chose to send. Stored in D1 (EU jurisdiction), kept 180 days, or 30 days once solved. The same text from the same device within 24 hours counts once. See [Limits on reports](#limits-on-reports). |
| `GET /v1/inbox` | The signed document everyone downloads: announcements, kill switches, minimum version. |
| `GET /v1/update/latest.json` | The updater's manifest, GitHub's latest one passed on. See [Staged updates](#staged-updates). |
| `POST /v1/inbox/mine` | A device's reports and our replies, for the holder of its inbox key (the Worker only keeps the key's SHA-256). |
| `GET /v1/messages` | The inbox's signed messages document (news, surveys, alerts…), the same for everyone; `Cache-Control: public, max-age=300`. See [The inbox's messages](#the-inboxs-messages). |
| `POST /v1/survey` | A survey answer from the inbox: one per device and message, changed in place until the survey closes. Kept 365 days after it was first given. |
| `POST /v1/forget` | "Delete my data": the device's reports, replies, e-mail address and survey answers go at once, for the holder of its inbox key; the hourly job then deletes the comments that carried them in `keymotion-inbox`. Usage events aren't linked to the key and expire after three months. |

Every route except `/v1/health` and `/v1/update/latest.json` (the updater
sends its own) answers only a `Keymotion/<version>` user agent. Workers Logs
are off (`observability.enabled = false`), so request headers and IPs are
not kept.

## Limits on reports

| Who | An hour | A day (UTC) | Answer when used up |
|---|---|---|---|
| A device (its number with its inbox key) | | 5 | 429 |
| A country (Cloudflare's guess at the edge; those it can't tell share one part) | 20 | 60 | 503, `busy` |
| Everyone | 60 | 300 | 503, `busy` |

A refused report counts against none of them. The device number is only the
sender's word, so the country's part is what keeps one sender making numbers
up from using up everyone's day; the IP address is never read for it. The
counters hold a count per name and day, and go with the hourly job. When real
reports come near a country's part, raise it in `src/index.ts`.

## The hourly job

Every hour (`7 * * * *`) the Worker:

1. Puts each new report in a comment on its issue in the private
   `keymotion-inbox` repository, and opens the issue when there is none yet.
   Problems and crashes share an issue by kind, keyboard and error key.
   Reports about a keyboard ("Send details", the test guide's results) share
   one by the keyboard's fingerprint alone, whatever name the user typed;
   without a fingerprint each opens its own. Mistakes in the app's
   translation (`translation`: what the user wrote and the page, never their
   keyboard or an e-mail address) share one issue for each language and
   quarter; languages the app doesn't have share one, `other`. At most 50 new issues a day; the
   rest wait for the next day. The e-mail address stays in D1; the comment
   only says whether there is one.
2. Takes our replies from those issues into D1, where the app reads them.
   Only comments by the repository's owner count:
   - `/cevap #<report> <text>`: a reply to that report.
   - `/cevap-hepsi <text>`: a reply to every report on the issue.
   - `/cozuldu #<report> <version> <text>`, `/cozuldu-hepsi <version> <text>`:
     solved in that version; the app offers the update.

   Without `#<report>` or `-hepsi`, a command counts only on an issue with a
   single report.
3. Deletes what the privacy policy says isn't kept: reports and their
   replies after 180 days (30 days once solved), also when they ask to be
   told when the keyboard is supported (the app remembers that itself); an
   e-mail address 90 days after the last message; survey answers 365 days
   after they were first given; and counters two days after theirs. This
   step runs even without `GITHUB_TOKEN`.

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

Staging first, then production. Both need `wrangler login` on the account.
`migrations apply` applies every migration the database doesn't have yet
(for the usage data in full: `0006_usage_batches.sql`), so run it before the deploy
whose code needs it:

```sh
pnpm exec wrangler d1 migrations apply keymotion-api-staging --remote --env staging
pnpm run deploy:staging
pnpm exec wrangler d1 migrations apply keymotion-api --remote
pnpm run deploy
```

Use `pnpm run deploy`, not `pnpm deploy`: the latter is pnpm's own command
(it copies a workspace package) and never runs the script.

Addresses: `https://keymotion-api-staging.keymotion.workers.dev`,
`https://keymotion-api.keymotion.workers.dev`.

## Newer apps, older Worker

An event name or feature id this Worker doesn't know yet, or a value that
isn't in the event's fixed list (`connection`, `update`, `notice`, `run`), is
left out (never stored) and the rest of the batch is kept, so an app release
doesn't have to wait for a deploy. The reply says how many were skipped
(`skipped`). Deploy after a merge that adds events, values or feature ids, so
they start being counted.

## Staged updates

The app's updater asks
`GET /v1/update/latest.json?bucket=0..99&version=1.4.1` (its own version)
before GitHub. It gets GitHub's `latest.json`, or 204 when there is nothing
for it yet. The share of PCs that get a new version is `rollout_percent` in
`meta` (everyone when unset):

```sh
pnpm exec wrangler d1 execute keymotion-api --remote --command "INSERT INTO meta (name, value) VALUES ('rollout_percent', '10') ON CONFLICT (name) DO UPDATE SET value = excluded.value"
```

- A version below the `minVersion` of [the signed notice list](#the-signed-notice-list)
  is offered the update whatever the share, even at 0: the app is telling its
  user to update. To stop a bad release for everyone, take it back on GitHub.
- A version that isn't newer than the app's is never offered (204).
- 1.4.0 asks without `version`; an app that doesn't say its version counts as
  1.4.0.
- 400 and 502 (GitHub can't be read, or its manifest names no version) make
  the updater ask GitHub itself.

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

These and the inbox's messages are signed with one key, so the signed text
says which document it is: `sign.mjs` writes `"kind"` from `--name`
(`inbox`, the default, `recognition` or `messages`), and refuses a document
whose `kind` says otherwise, another document's fields, or a field it
doesn't know (a misspelling). The app refuses a document of another kind,
of no kind or holding another document's fields, and keeps the last one it
took: a recognition table served as the notice list would otherwise read as
one with no pause. A field the app doesn't know is left out, so a later
version can add one.

## The inbox's messages

`GET /v1/messages` serves the inbox's messages: news, surveys, alerts and
invitations, the same document for everyone (no device number is sent). It
is signed with the same key, as `"kind": "messages"`; the app checks the
signature and the kind, never takes an older `issued`, and decides on the
PC whom each message is for (`target`). The format is in
`tools/inbox/messages.example.json`; the rules, which `sign.mjs` checks
before it signs:

- `en` and `tr` in every text (title, body, action labels, survey question
  and option labels); `ru` and `zh-CN` are optional and fall back to `en`.
  Plain text; an empty line starts a paragraph.
- Message ids are lower-case letters, digits and `-` (at most 80), unique.
  Types: `reply`, `support`, `news`, `survey`, `alert`, `invite` (another
  type is a warning: the app shows it as a plain message).
- A type the app doesn't know counts as an announcement: "Announcements
  and surveys: Off" hides it, and "Important only" shows it only with
  `"priority": "important"`.
- Titles at most 120 characters, bodies 4000; at most 50 messages and
  256 KiB, and at most 400 KiB as the Worker serves it (the signed text as a
  JSON string, its quotes and line breaks escaped again; the app takes
  512 KiB).
- `target.app` is a range the app reads: `>=1.4.0`, `>=1.4.0, <2.0.0` (or
  npm's `>=1.4.0 <2.0.0`), `~1.4`, `1.*`; no `||` or hyphen ranges. Test
  versions are ordered like any other, so `>=1.4.0` reaches the testers of
  `1.5.0-beta.1` but not of `1.4.0-beta.1`.
- Actions (`do`): `page:<page>`, `guide`, `update`, or `url:` with an
  address under `https://cebersaban44-rgb.github.io/keymotion/` or
  `https://github.com/cebersaban44-rgb/keymotion` only.
- A survey is `single`, `multi` or `scale`, with an RFC 3339 `closes`;
  option ids are 1–40 lower-case letters, digits or `-`.

Set `issued` to the time you sign. Each app keeps the list with the newest
`issued` it has taken and ignores a list issued at or before it, so an
older or equal `issued` changes nothing for anyone; `message.mjs` warns when
`issued` is an hour old or more, and, given the live list's `issued` with
`--live`, when it isn't after it (`curl -A "Keymotion/1.4.0"
https://keymotion-api.keymotion.workers.dev/v1/messages` prints the live
list; `issued` is in its `body`).

Check the draft first: the same checks, a plain-text preview per language,
and a warning for more than one `news` in 7 days or one `survey` in 30
days (by `published`). Then sign it, and publish it on staging before
production (from the repository root):

```sh
node tools/inbox/message.mjs check msgs.json --live 2026-12-14T00:00:00Z
node tools/inbox/sign.mjs sign msgs.json --name messages > msgs.sql
cd services/keymotion-api
pnpm exec wrangler d1 execute keymotion-api-staging --remote --env staging --file ../../msgs.sql
curl -A "Keymotion/1.4.0" https://keymotion-api-staging.keymotion.workers.dev/v1/messages
pnpm exec wrangler d1 execute keymotion-api --remote --file ../../msgs.sql
```

A new list replaces the old one; keep the messages that should stay in it.

"A new version is out" is drafted by a script: one message for the copies
from GitHub and one for the Store's, with an Update button, for the
versions below it (it leaves the inbox once installed). It takes its texts
from the four changelogs, puts the messages into the live list, takes the
earlier announcement out, and signs nothing:

```sh
curl -A "Keymotion/1.4.0" https://keymotion-api.keymotion.workers.dev/v1/messages > live.json
node tools/inbox/update-message.mjs 1.4.4 --list live.json --out msgs.json --channel github
```

Publish GitHub's once the release is out and `rollout_percent` is 100 (else
the button finds nothing), the Store's once the Store's page shows the
version. From 1.4.3 on, the GitHub copy looks for the version as soon as
the message comes, and tells it once.

Clients may keep the document for up to 5 minutes (`max-age=300`). The
Worker itself still answers every request (one D1 read): Cloudflare would
serve it from its cache only with Workers Caching turned on
(`"cache": { "enabled": true }` in `wrangler.jsonc`), which it isn't.

### Survey answers

`POST /v1/survey` takes
`{ device, key?, message, options, comment, lang, app }`: a message id, 1–10
different option ids, a comment of at most 500 characters or `null`. The
message must have a survey in the signed messages document the Worker
serves, and the options must be that survey's (exactly one for `single` and
`scale`; a scale without options takes `1`…`5`). These are checked before
the limits below, so made-up answers use up no one's. Answers:

- 200: stored. The same device answering the same message again replaces
  its answer (`created_at` stays, `updated_at` changes).
- 400 (413 when larger than 8 KiB): not a valid answer, or options that
  aren't the survey's; the app doesn't send it again.
- 404: the signed messages document lists no such survey.
- 409: the answer was given with another inbox key (another Windows user on
  the same PC, or a key made again): only that key changes it.
- 410: the signed messages document says the survey has closed.
- 429: more than 10 answers from the device today; 503: busy (more than 600
  answers an hour or 5,000 a day) or our error; the app tries again later.

The results, read by the maintainer (put the survey's message id in):

```sh
# Answers per survey, and how many left a comment
pnpm exec wrangler d1 execute keymotion-api --remote --command "SELECT message, COUNT(*) AS answers, SUM(comment IS NOT NULL) AS comments FROM survey_answers GROUP BY message ORDER BY message"
# Answers per option (a multi answer counts once for each option it chose)
pnpm exec wrangler d1 execute keymotion-api --remote --command "SELECT o.value AS option, COUNT(*) AS answers FROM survey_answers, json_each(survey_answers.options) AS o WHERE message = '2026-12-14-survey-next' GROUP BY o.value ORDER BY answers DESC"
# Per language
pnpm exec wrangler d1 execute keymotion-api --remote --command "SELECT lang, COUNT(*) AS answers FROM survey_answers WHERE message = '2026-12-14-survey-next' GROUP BY lang"
# The comments, to summarise
pnpm exec wrangler d1 execute keymotion-api --remote --command "SELECT updated_at, lang, options, comment FROM survey_answers WHERE message = '2026-12-14-survey-next' AND comment IS NOT NULL ORDER BY updated_at"
```

Answers are deleted with "Delete my data" (those given with the device's
key, and the device's answers given without one) and 365 days after they
were first given.

### The end-to-end fixture

The staging Worker's messages document is the fixture of the `inbox`
end-to-end scenario (`tools/e2e/scenarios.mjs`, simulated AK980 PRO). Its
source is `tools/e2e/inbox-messages.json`; the scenario expects these ids
and fails, saying so, when the document is missing (204) or lacks one:

| id | type | for |
|---|---|---|
| `e2e-alert` | alert, important | always shown; its `url:` button to the site's inbox guide is shown |
| `e2e-survey` | survey, single choice `first` / `second`, comment allowed | answered, changed and deleted with Delete my data |
| `e2e-support-ak980` | support, `target.models: ["ajazz-ak980-pro"]` | shown because an AK980 PRO was seen; `page:profiles` opens Profiles |
| `e2e-hidden-aula` | news, `target.models: ["aula-f75-max"]` | must stay hidden on an AK980 PRO |
| `e2e-news` | news | hidden by "Announcements and surveys" Off and Important only |

`e2e-survey` closes 30 days after it was signed (`closes`): before then,
the maintainer moves `issued`, `published` and `closes` forward and signs it
again (`message.mjs` warns about two `news` in 7 days; that is expected
here):

```sh
node tools/inbox/sign.mjs sign tools/e2e/inbox-messages.json --name messages > msgs.sql
cd services/keymotion-api
pnpm exec wrangler d1 execute keymotion-api-staging --remote --env staging --file ../../msgs.sql
```

Never publish it on production. The scenario sends its answer with the
PC's device number and deletes it again; when a run stops in between, the
next one (with a new inbox key) says which row to delete.

## Switches

Stop taking reports (for example during abuse) and start again:

```sh
pnpm exec wrangler d1 execute keymotion-api --remote --command "INSERT INTO switches (name, on_since) VALUES ('reports_paused', datetime('now'))"
pnpm exec wrangler d1 execute keymotion-api --remote --command "DELETE FROM switches WHERE name = 'reports_paused'"
```
