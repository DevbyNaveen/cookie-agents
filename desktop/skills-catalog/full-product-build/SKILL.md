---
name: full-product-build
description: "Build a whole web product that holds up: plan, schema, typed API, UI, tests, review. Secure, tested, no scrap."
version: 1.0.0
author: Enkeon
license: Apache-2.0
metadata:
  cookie:
    tags: [build, web-app, architecture, sqlite, security, testing, typescript, react, better-auth]
    category: engineering
---

# Full product build

Use this for a new app, a big feature, or any change that touches data, accounts, money or files. Your build rules still apply. This adds how to build so that what ships is solid underneath. The person may never read the code, so nothing they can't see may be sloppy.

## The order of work

Do these in order. Don't start UI before the API it calls exists and has tests.

1. **Plan** (in AGENTS.md): who uses it, what each kind of user can do (a role × action table), entities and how they relate, outside services (email, payments, uploads) with the secret names each needs, and what it will not do.
2. **Schema**: `0001_init.sql` from the entity list (see references/data.md). Run it on an empty database before writing any other code.
3. **Contract**: one zod schema file per resource in `src/shared/schemas/`, covering each endpoint's input and output, with limits. Error codes in `src/shared/errors.ts`.
4. **API**: repo (SQL) → service (rules, access, transaction) → route (parse, call, reply). Write each endpoint's API tests with it, including the access matrix.
5. **UI**: each screen built from the typed client and the same schemas (forms too), with loading, empty, error and full states.
6. **Tests**: unit tests for logic, end-to-end tests for the 3–8 journeys that matter, plus an accessibility scan.
7. **Review**: run `check.sh`, then go through the "done" list below item by item. Fix each failure and run everything again.

## Project layout

```
src/shared/   schemas/<resource>.ts, errors.ts   (no node or DOM imports)
src/server/   index.ts config.ts app.ts auth.ts
              db/ (index.ts, migrate.ts, migrations/NNNN_*.sql, seed.ts)
              routes/ services/ repos/ jobs/ lib/
src/web/      main.tsx App.tsx pages/ components/ui/ lib/api.ts
tests/        unit/ api/ e2e/ factories.ts
```

Imports flow one way: routes → services → repos → db. `web` and `server` only share `shared`. One file per resource in each layer. One process on $PORT serves `/api/*` and the built front end. Same origin, so CORS stays off.

## Hard rules

1. **Validate at the edge.** Every body, query and param is parsed with its shared zod schema before any logic runs. Every string and array has a `.max()`, and every number has a range. Never spread a request body into a row: copy only the named fields.
2. **One error shape.** Every error returns `{ error: { code, message, details?, requestId } }` from one handler. Others' objects get 404, not 403. Clients never see stack traces, SQL or file paths.
3. **Access per object, in SQL.** Each service function takes the acting user first and scopes its query: `WHERE id = ? AND owner_id = ?`. Never take an owner, role or price from the client.
4. **Transactions.** Any change that writes more than one row runs inside one `BEGIN IMMEDIATE` transaction. Never `await` inside it. The `node:sqlite` driver is synchronous, so keep it that way.
5. **Migrations.** Numbered and forward-only. Never edit one that has run; write a new one. Back up before migrating. Better Auth's tables go in as numbered migrations too.
6. **Webhooks.** Verify the signature on the raw body. Record the event id under a UNIQUE key and skip repeats. Reply 2xx only after the event is safely stored. Payment state changes only from verified webhooks or a fresh fetch from the provider, never from a redirect.
7. **Rate limits.** Better Auth's limiter is on (database storage) and reads the client IP from the proxy, not from a header the client can fake. Your own limiter covers sending email, inviting, uploading, searching and anything else that costs money. It replies 429 with `Retry-After`.
8. **Headers and CSP** on every response. No CSP errors in the browser console on any page.
9. **Uploads.** Cap the size before reading the whole file. Check the type by its first bytes against an allowlist. Store under `$DATA_DIR/uploads/` with a random name. Re-encode images. Serve through a route that checks access, with `nosniff`.
10. **Secrets** are read only through `src/server/config.ts`, by name, and checked at boot. None in code, git, `VITE_*` values, logs or API replies. If a secret is missing, say plainly that the feature isn't set up yet. Never fake it.
11. **Money** is stored as integer minor units plus a currency code. Prices come from the server. Stripe stays in test mode unless the person says otherwise.
12. **No test data left.** Tests and E2E runs use their own temp `DATA_DIR`. Seed data runs only on request, never in production. Hand over a database with no test rows, and show the count query that proves it.
13. **Ask first** before sending real email to real people, charging a real card, publishing, or removing anything the person made.

## What "done" means for engineering

Each item is checked, with evidence (command output or file:line):

- `check.sh` passes from a clean clone: install, strict type-check, lint with 0 warnings, unit and API tests, build, bundle budget, E2E with an accessibility scan, dependency audit.
- Every endpoint has API tests for: no session → 401, other user's object → 404, wrong role → 403, bad input → 400 with field details, and the happy path.
- `PRAGMA foreign_keys` returns 1. Every list query uses an index (`EXPLAIN QUERY PLAN` shows no full SCAN of a growing table). Every list is paginated with a capped limit.
- Migrations run on an empty database and on a copy of the previous version's database. A backup was restored and passed `PRAGMA integrity_check`.
- Response headers checked on `/` and `/api/health`. A foreign `Origin` on a POST is refused. Wrong passwords hit 429.
- `grep` finds no SQL built with `${` and no `dangerouslySetInnerHTML` without a sanitizer. The built bundle contains no secrets.
- `/api/health` reports ok and the version. Logs are JSON lines with a requestId and no secrets.
- Settings, account deletion and data export work whenever personal data is stored.
- Tell the person what still needs them, in plain words: missing secrets, legal text, email domain setup, live payment keys.

## References (read the one you need)

- `references/architecture.md`: layering, typed API, error model, config, jobs, uploads, email, payments, webhooks, caching, pagination, search.
- `references/data.md`: SQLite settings, transactions, schema checklist, migrations (including Better Auth), seed vs test data, backups and a restore test.
- `references/security.md`: OWASP Top 10 2025 on this stack, Better Auth settings to change, CSRF, XSS, SSRF, uploads, headers, dependencies.
- `references/quality.md`: test layers, a `check.sh` template, performance budgets, logging, error pages.
