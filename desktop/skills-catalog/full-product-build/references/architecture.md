# Architecture

How a product in this stack is put together. Each part has the rule first, then a short code shape where it helps. Code shapes show structure, not finished code. Check the library's own docs for exact names before you rely on them.

## 1. Structure and layers

```
<name>/
  AGENTS.md README.md check.sh check.secrets .env.example .gitignore .npmrc
  package.json package-lock.json tsconfig.json vite.config.ts eslint.config.js
  playwright.config.ts index.html
  public/            favicon.ico icon.svg apple-touch-icon.png icon-192.png icon-512.png
                     site.webmanifest robots.txt og.png
  src/shared/        schemas/<resource>.ts  errors.ts  (no node or DOM imports)
  src/server/
    index.ts         boot: config → db → migrate → app → listen $PORT → shutdown hooks
    config.ts        reads and checks settings once, exports a frozen object
    app.ts           middleware order and route mounting
    auth.ts          the Better Auth instance
    db/              index.ts (open + pragmas + tx), migrate.ts, migrations/, seed.ts
    routes/          HTTP only: parse → call service → reply
    services/        rules, access checks, transactions; no request or response objects
    repos/           SQL only, prepared statements, typed rows out
    jobs/            the worker loop and one handler file per job type
    lib/             email.ts storage.ts payments.ts rateLimit.ts log.ts errors.ts ssrf.ts
  src/web/           main.tsx App.tsx pages/ components/ (ui/ = shadcn) hooks/ lib/api.ts
  tests/             unit/ api/ e2e/ factories.ts
```

- Imports flow one way: `routes → services → repos → db`. A repo never calls a service. `shared/` imports nothing from `server/` or `web/`.
- A route has no SQL in it. A repo has no rules about who may do what. A service never touches `Request` or `Response`.
- Each resource has one file in each layer, under the same name, e.g. `routes/projects.ts`, `services/projects.ts`, `repos/projects.ts`, `shared/schemas/projects.ts`.
- One Node process serves `/api/*` and the built front end from `dist/web`, with `index.html` as the fallback for client routes. Because everything is on one origin, there is no CORS. In development, Vite's `server.proxy` sends `/api` to the Node server, so cookies still work.
- Lock the Node version in `package.json`: `"engines": { "node": ">=22.16" }`. That's the first Node 22 with the busy-timeout option and `backup()` in `node:sqlite`.

### Middleware order (`app.ts`)

1. Request id: take `X-Request-Id` if it's a sane length, otherwise make one. Start a timer.
2. Security headers (see security.md).
3. Body size limit: 1 MB for JSON. Uploads have their own limit.
4. Static files from `dist/web`.
5. Stripe webhook route, which needs the raw body, so it gets no JSON parsing.
6. `/api/auth/*` goes to Better Auth.
7. Origin check on unsafe methods (security.md §CSRF).
8. Rate limiter.
9. Session loader: puts the user, or null, on the context.
10. API routes.
11. `/api/*` not found: JSON 404. Every other path gets `index.html`.
12. Error handler. One access log line per request.

## 2. Typed API

Default to Hono with `@hono/node-server`, `@hono/zod-validator` and the Hono RPC client. The routes then type the client, with no code generation step.

```ts
// src/shared/schemas/projects.ts
import { z } from "zod";
export const ProjectId = z.string().regex(/^[0-9a-z]{20,32}$/);
export const CreateProject = z.object({
  name: z.string().trim().min(1).max(80),
  notes: z.string().max(5000).default(""),
});
export const Project = z.object({
  id: ProjectId, name: z.string(), notes: z.string(),
  createdAt: z.number().int(), updatedAt: z.number().int(),
});
export const ListQuery = z.object({
  cursor: z.string().max(200).optional(),
  limit: z.coerce.number().int().min(1).max(100).default(20),
});
export type Project = z.infer<typeof Project>;
```

```ts
// src/server/routes/projects.ts
export const projects = new Hono<Ctx>()
  .get("/", zValidator("query", ListQuery), (c) =>
    c.json(svc.list(requireUser(c), c.req.valid("query"))))
  .post("/", zValidator("json", CreateProject), (c) =>
    c.json(svc.create(requireUser(c), c.req.valid("json")), 201))
  .get("/:id", zValidator("param", z.object({ id: ProjectId })), (c) =>
    c.json(svc.get(requireUser(c), c.req.valid("param").id)));
// app.ts: const api = new Hono().route("/api/projects", projects); export type Api = typeof api;
```

```ts
// src/web/lib/api.ts
import { hc } from "hono/client";
import type { Api } from "../../server/app";   // type-only import: no server code enters the bundle
export const api = hc<Api>("/", { init: { credentials: "include" } });
```

Rules:
- The validator's failure hook turns zod issues into the one error shape (§3). Never send zod's raw output.
- `z.object` drops unknown keys. Use `.strict()` where an extra key means the client has a bug.
- Forms use the same schema: react-hook-form with `zodResolver(CreateProject)` inside shadcn's `Form`.
- API tests parse every reply with the output schema. Production doesn't re-check replies.
- Pass the status to `c.json(data, 404)` so the client can tell results apart by status.
- On the client, TanStack Query holds server data. Invalidate the related queries after each change. Optimistic updates roll back on failure and show a toast.

## 3. Error model

```ts
// src/shared/errors.ts
export const ErrorCode = z.enum([
  "validation_error", "unauthenticated", "forbidden", "not_found", "conflict",
  "rate_limited", "payload_too_large", "unsupported_media_type", "internal", "unavailable",
]);
export type ApiErrorBody = { error: { code: z.infer<typeof ErrorCode>; message: string;
  details?: { field: string; message: string }[]; requestId: string } };
```

```ts
// src/server/lib/errors.ts
export class AppError extends Error {
  constructor(public status: number, public code: ErrorCode, message: string,
              public details?: { field: string; message: string }[]) { super(message); }
}
export const notFound = () => new AppError(404, "not_found", "Not found");
// app.onError: AppError → its status and body; anything else → log the stack with requestId,
// reply 500 { code: "internal", message: "Something went wrong", requestId }
```

| Code | Status | When |
|---|---|---|
| validation_error | 400 | schema failed; `details` lists the fields |
| unauthenticated | 401 | no session or an expired one |
| forbidden | 403 | signed in, but the role isn't allowed, on an object they can see |
| not_found | 404 | missing, **or it belongs to someone else** |
| conflict | 409 | a UNIQUE rule failed, or a stale version |
| rate_limited | 429 | with a `Retry-After` header |
| payload_too_large | 413 | body or file over the limit |
| unsupported_media_type | 415 | file type not on the allowlist |
| internal | 500 | anything unexpected |
| unavailable | 503 | shutting down, or an outside service is down |

- Map a SQLite UNIQUE failure to 409 in the service, with a message a person can understand ("That name is taken").
- The client has one `ApiError` type. Field errors show under their inputs. Other errors show as a banner with a retry. A 401 sends the user to sign-in with `?next=`.
- Every promise is awaited, or written as `void p.catch(log)`. `process.on("unhandledRejection")` logs the error and exits non-zero, so the app runner restarts the app.

## 4. Configuration

```ts
// src/server/config.ts
const Schema = z.object({
  NODE_ENV: z.enum(["development", "test", "production"]).default("development"),
  PORT: z.coerce.number().int(),
  DATA_DIR: z.string().min(1),
  APP_URL: z.string().url(),
  BETTER_AUTH_SECRET: z.string().min(32),
  STRIPE_SECRET_KEY: z.string().optional(),
  STRIPE_WEBHOOK_SECRET: z.string().optional(),
  EMAIL_API_KEY: z.string().optional(),
  LOG_LEVEL: z.enum(["debug", "info", "warn", "error"]).default("info"),
});
```

- The only file that reads `process` settings is `config.ts`. On failure it lists the missing names, never their values, and exits.
- `.env.example` lists every name with a blank value and is committed. The real file never is.
- Optional secrets switch features on. Without them the feature says so honestly: "Payments aren't set up yet", "Email isn't set up: messages are written to the server log". No fake checkout, no fake "email sent".
- Anything starting with `VITE_` ends up in the public bundle. Only put public values there.
- If tests need a secret, its name goes in `check.secrets`. The value never appears anywhere.

## 5. Background jobs (no Redis)

A table and a loop in the same process.

```sql
CREATE TABLE jobs (
  id TEXT PRIMARY KEY, type TEXT NOT NULL, payload TEXT NOT NULL CHECK (json_valid(payload)),
  status TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued','running','done','failed')),
  run_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, max_attempts INTEGER NOT NULL DEFAULT 5,
  locked_until INTEGER, last_error TEXT, created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX jobs_due ON jobs(status, run_at);
```

- To claim a job, use one statement: `UPDATE jobs SET status='running', attempts=attempts+1, locked_until=? WHERE id=(SELECT id FROM jobs WHERE status='queued' AND run_at<=? ORDER BY run_at LIMIT 1) RETURNING *`.
- The loop runs every ~1 s. On error, set `status='queued'` and `run_at = now + 30s·2^attempts` (capped at 1 h). After `max_attempts`, mark it `failed` and keep `last_error`.
- On boot, and every minute, put `running` jobs whose `locked_until` has passed back in the queue. That covers a crash mid-job.
- Handlers may run twice, so write them that way: check before acting, and use UNIQUE keys.
- **Outbox:** queue a job in the same transaction as the write that caused it. "Order saved but email never queued" then can't happen.
- Timed work (daily backup, cleanup): a `schedules(name PRIMARY KEY, last_run)` row, checked by the loop, so a restart doesn't run it twice.
- Shutdown on SIGTERM: stop claiming new jobs, let the current one finish (up to 10 s), close the server, then close the database.

## 6. Uploads and storage

- Path: `$DATA_DIR/uploads/<yyyy>/<mm>/<random id>`. Never inside the code folder, and never named after the user's filename.
- Row: `files(id, owner_id, original_name, mime, size, sha256, width?, height?, created_at)`. `original_name` is for display only.
- Limits from config: per file (e.g. 10 MB), per user total, and file count. Stop reading when the limit is passed, and reply 413.
- Check the type with `file-type` (it reads the first bytes) against an allowlist, e.g. png, jpeg, webp, pdf. The client's `Content-Type` and the file extension prove nothing. SVG and HTML are refused, or stored as download-only.
- Images go through `sharp`: rotate per EXIF, strip all metadata (that removes GPS), resize to a max of 2048 px, save as webp or jpeg. Keep only the re-encoded file.
- Serve through `GET /api/files/:id`, which checks access, with:
  - `Content-Type` from the row
  - `X-Content-Type-Options: nosniff`
  - `Content-Security-Policy: default-src 'none'`
  - `Content-Disposition: attachment` for anything that isn't an image
- When a row is removed (or an account is deleted), queue a job that removes its files. Backups include `uploads/`.

## 7. Email

```ts
// src/server/lib/email.ts
type Mail = { to: string; subject: string; text: string; html?: string };
export interface Mailer { send(m: Mail): Promise<void> }
// Pick the adapter at boot: a provider adapter when its key is set;
// otherwise the log adapter (writes to the log, keeps an outbox array tests can read).
export const enqueueEmail = (m: Mail) => jobs.enqueue("email", m);
```

- Every email goes through the job queue: it gets retries, and the request doesn't wait.
- Each email has a plain-text part, the product name, why the person got it, and a link back. Send only service email (verification, reset, receipts, invites, important changes) unless the person turns on more.
- Templates escape every value. No user HTML is put into an email.
- In Better Auth's `sendVerificationEmail` and `sendResetPassword`, write `void enqueueEmail(...)`. Don't await it. Waiting would show, through timing, whether an account exists.
- Real delivery needs the owner's domain records (SPF, DKIM, DMARC). Tell them. Never claim mail will arrive when it isn't set up.
- Before sending to a real address during testing, ask the person.

## 8. Payments (Stripe)

- Use Stripe Checkout (hosted) and the Customer Portal. Never build a card form.
- Test mode keys only, unless the person says to use live keys.
- On `user`: `stripe_customer_id`. A table `subscriptions(user_id, stripe_subscription_id UNIQUE, status, price_id, current_period_end, updated_at)` or `orders(...)` holds the state.
- Create the Checkout Session on the server with:
  - `client_reference_id = user.id` and `metadata.userId`
  - the Price ID from server config
  - `success_url` ending in `?session_id={CHECKOUT_SESSION_ID}`
  - an idempotency key (a fresh UUID per user action)
- `fulfill(sessionId)` is safe to run twice at once:
  1. It fetches the session with `expand: ["line_items"]`.
  2. It returns if `payment_status === "unpaid"`.
  3. It inserts into `fulfillments(session_id PRIMARY KEY)` with `ON CONFLICT DO NOTHING`.
  4. It grants access only when that insert changed a row.
- Call `fulfill` from the webhook and from the success page. Either may come first.
- Subscriptions: on `invoice.paid`, `customer.subscription.updated` and `customer.subscription.deleted`, fetch the subscription again and store its current `status`. Access is allowed only while it is `active` or `trialing`.
- The portal session is created only for the signed-in user's own customer id.
- Local testing: the Stripe CLI's `listen --forward-to` gives you a test webhook signing secret. Ask the person to save it as a secret, and use `stripe trigger <event>`. In server tests use payment method `pm_card_visa`. In the browser, use Stripe's documented test cards (e.g. 4242 4242 4242 4242 succeeds).

## 9. Webhooks (incoming)

```ts
app.post("/api/webhooks/stripe", async (c) => {
  const raw = await c.req.text();                        // raw body, not parsed JSON
  let ev;
  try { ev = stripe.webhooks.constructEvent(raw, c.req.header("stripe-signature") ?? "", cfg.STRIPE_WEBHOOK_SECRET!); }
  catch { log.warn({ requestId }, "webhook signature failed"); return c.json(errBody("validation_error"), 400); }
  const fresh = tx(() => {
    const r = db.prepare("INSERT INTO webhook_events(id, type, received_at) VALUES (?,?,?) ON CONFLICT DO NOTHING")
                .run(ev.id, ev.type, Date.now());
    if (r.changes === 0) return false;                   // seen before
    jobs.enqueue("stripe_event", { id: ev.id, type: ev.type }); // same transaction
    return true;
  });
  return c.json({ received: true, fresh });
});
```

- Keep the default timestamp tolerance (5 minutes). A tolerance of 0 turns off replay protection.
- Reply in well under 10 s. The slow work goes in the job.
- Events can arrive twice and out of order. The job fetches the current object from Stripe again instead of trusting the event's copy.
- Other providers' signed webhooks: compute HMAC-SHA256 over `timestamp + "." + raw`, compare with `crypto.timingSafeEqual`, and refuse timestamps older than 5 minutes.
- Outgoing webhooks to user URLs go through the SSRF guard (security.md), with a 5 s timeout and retries through the jobs table.

## 10. Rate limits

- `/api/auth/*`: Better Auth's own limiter (settings in security.md).
- App routes: a fixed window per key, in memory (one process). Key on `user.id` when signed in, otherwise the client IP as set by the trusted proxy.
- Starting numbers: 300/min per IP in general. 10/min per user for sending email, inviting, uploading, exporting and outside API calls. 30/min for search.
- Reply 429 `rate_limited` with `Retry-After` in seconds.
- Per-account caps (projects, files, invites, storage) live in config and are checked in services. They stop abuse and runaway cost.

## 11. Caching

- Hashed assets from Vite get `Cache-Control: public, max-age=31536000, immutable`. `index.html` gets `no-cache`.
- API replies with user data get `Cache-Control: no-store`. Public read endpoints may send an `ETag` and a short `max-age`.
- A server memory cache (a Map with a TTL and a size cap) only for expensive data that isn't tied to one user. Clear it on write. Most apps on SQLite need none. Measure before adding one.

## 12. Pagination

Use cursors (keyset) by default:

```ts
// repo
const rows = db.prepare(`SELECT * FROM projects WHERE owner_id = ?
  AND (created_at, id) < (?, ?) ORDER BY created_at DESC, id DESC LIMIT ?`)
  .all(userId, cur.createdAt, cur.id, limit + 1);
const hasMore = rows.length > limit;
const items = rows.slice(0, limit);
const last = items.at(-1);
const nextCursor = hasMore && last ? encode({ createdAt: last.created_at, id: last.id }) : null;
```

- The cursor is base64url JSON. Decode it with a zod schema. A bad cursor is a 400, not a 500.
- For the first page, use `Number.MAX_SAFE_INTEGER` and `''` as the cursor (or a query without that condition).
- Index: `(owner_id, created_at DESC, id DESC)`.
- Reply shape: `{ items, nextCursor }`. Limit default 20, max 100.
- Use offset with page numbers only for small admin tables.
- UI: "Load more", or infinite scroll with a clear end. Keep `?q=` in the URL so a list can be shared.

## 13. Search

- Small per-user data (a few thousand rows): `name LIKE ? ESCAPE '\'`, with the user's `%`, `_` and `\` escaped, and scoped by owner.
- Real text search: an FTS5 table with `content='notes'`, kept in sync by insert, update and delete triggers.
  - Rank with `bm25()`. Show matches with `snippet()`.
  - Build the MATCH string from the user's words: wrap each word in double quotes and double any quote inside it, e.g. `"foo" "bar"`. Then the user can't break the query with operators like `*` or `NEAR`.
  - Join back to the owned table and filter by `owner_id` in the same query.
- UI: wait ~250 ms after typing stops before searching. "No results for ‘x’" as the empty state. Keep the query in the URL.
