# Security

How to apply the OWASP Top 10 (2025) to this stack, the Better Auth settings to change, and the specific defences. Requirement IDs refer to OWASP ASVS 5.0.0. Look up the exact wording in the standard; it isn't copied here.

## 1. OWASP Top 10:2025 on this stack

| # | Category | What it means here |
|---|---|---|
| A01 | Broken Access Control (now includes SSRF) | Every service function scopes by the acting user in SQL. Someone else's object gets 404. The access matrix is tested on every endpoint. Outbound fetches of user URLs go through the SSRF guard. ASVS V8.2, V8.3. |
| A02 | Security Misconfiguration | Headers and CSP (§6), `NODE_ENV=production` when served, no debug routes, no directory listing, no default passwords, CORS off. |
| A03 | Software Supply Chain Failures | Lockfile, `npm ci`, few dependencies, exact versions, audit in `check.sh`, install scripts off by default (§10). |
| A04 | Cryptographic Failures | HTTPS comes from the publish layer, plus HSTS. Passwords use Better Auth's scrypt. Tokens come from `crypto.randomBytes` or `crypto.randomUUID`, never `Math.random`. |
| A05 | Injection | `?` placeholders only. No `eval` or `new Function`. Shell commands with input use `execFile(cmd, [args])`, never `exec(string)`. React escapes text by default (§4). ASVS V1.2. |
| A06 | Insecure Design | For each feature, ask: who can call this? What if they call it twice, out of order, with someone else's id, or 10,000 times? What does it cost us each time? Write the answers in AGENTS.md. |
| A07 | Authentication Failures | Better Auth with the changes in §2. Rate-limited sign-in. Messages that don't reveal whether an account exists. Re-check the password for sensitive changes. ASVS V6, V7. |
| A08 | Software or Data Integrity Failures | Webhook signatures checked on the raw body. Never turn untrusted input into objects with prototypes (`JSON.parse` + zod only). No third-party scripts from CDNs. |
| A09 | Security Logging and Alerting Failures | Log security events (quality.md §5). Never log secrets or tokens. ASVS V16. |
| A10 | Mishandling of Exceptional Conditions | Fail closed: if an access check throws, the answer is "no". One error handler. No unhandled rejections. A timeout on every outbound call. ASVS 16.5.3. |

## 2. Better Auth: settings to change from the defaults

```ts
// src/server/auth.ts (shape; check option names against the Better Auth docs for your version)
export const auth = betterAuth({
  database: db,                                    // the same DatabaseSync instance
  secret: cfg.BETTER_AUTH_SECRET,                  // ≥ 32 random characters, from the secret store
  baseURL: cfg.APP_URL,
  trustedOrigins: [cfg.APP_URL],                   // own origin only
  emailAndPassword: {
    enabled: true,
    minPasswordLength: 8, maxPasswordLength: 128,
    requireEmailVerification: true,                // when accounts matter (money, shared data)
    revokeSessionsOnPasswordReset: true,           // default is false: change it
    sendResetPassword: async ({ user, url }) => { void enqueueEmail(resetMail(user, url)); }, // don't await
  },
  emailVerification: {
    sendVerificationEmail: async ({ user, url }) => { void enqueueEmail(verifyMail(user, url)); },
  },
  session: { expiresIn: 60 * 60 * 24 * 7, updateAge: 60 * 60 * 24, freshAge: 60 * 10 },
  rateLimit: {
    enabled: true,                                 // default is on only in production; tests turn it on too
    storage: "database",                           // survives restarts
    window: 10, max: 100,
    customRules: { "/sign-in/email": { window: 10, max: 3 }, "/forget-password": { window: 60, max: 3 } },
  },
  advanced: {
    ipAddress: { ipAddressHeaders: ["x-real-ip"] }, // the header our proxy sets: confirm which one it is
    useSecureCookies: cfg.NODE_ENV === "production",
  },
  user: {
    deleteUser: {
      enabled: true,                               // default is off
      beforeDelete: async (user) => { /* cancel their Stripe subscriptions; check they aren't the last owner */ },
      afterDelete: async (user) => { /* queue removal of their uploads */ },
    },
  },
});
```

Why each change:
- **Client IP:** by default Better Auth reads `X-Forwarded-For`, which a client can fake to get around the limiter. Read only the header the publish proxy sets. Check what the proxy sends by logging the headers once in development.
- **revokeSessionsOnPasswordReset:** after a reset, someone who stole the old password must be signed out. ASVS 7.4.x.
- **freshAge 10 min:** changing the email or password, deleting the account and billing changes all need a recent sign-in, or the password again.
- **Account deletion:** ends every session (ASVS 7.4.2), queues removal of uploads, cancels subscriptions. Explain what is kept by law, e.g. invoices.
- **Emails not awaited:** waiting shows, through response time, whether an address has an account.
- **Generic messages:** "Email or password is incorrect". On reset: "If an account exists for that email, we sent a link." The sign-up message never says "already registered" in a way that differs from success. Send that person an email instead.
- **Passwords** (ASVS 6.2.x): minimum 8 characters, at least 64 allowed. No rules like "must contain a symbol". Pasting and password managers allowed. Never cut a password short. Refuse the most common passwords: keep a list of the top 3,000 in `src/server/lib/common-passwords.txt` and check it in a before-hook on sign-up and password change. No security questions.
- **Cookies:** Better Auth sets HttpOnly and SameSite=Lax, and Secure when the URL is https.
  - ASVS 3.3.1 prefers the `__Host-` cookie prefix. Use it only if your Better Auth version supports it, and test sign-in after the change.
- Sessions are checked on the server on every protected call: `auth.api.getSession({ headers })`. Route guards in the client are only for convenience.

For a product with exactly one owner and no other users, the build rules' setup-link approach still applies. Use Better Auth as soon as there is more than one account.

## 3. Access control per object

```ts
// services/projects.ts
export function get(actor: User, id: string): Project {
  const row = repo.byIdForOwner(id, actor.id);  // SELECT … WHERE id = ? AND owner_id = ?
  if (!row) throw notFound();                    // missing OR not theirs: same answer
  return toProject(row);
}
```

- Scope in the query itself, not fetch-then-check. List endpoints then can't forget the check.
- Shared objects: a membership table `member(org_id, user_id, role CHECK (role IN ('owner','admin','member')))`. Each service function states the lowest role it needs: `requireRole(actor, orgId, "admin")`.
- Never accept `ownerId`, `role`, `orgId` you didn't verify, `price` or `status` from a request body.
- Test matrix for every endpoint (tests/api):
  - no session → 401
  - another user → 404
  - member with too low a role → 403
  - owner → 2xx

## 4. XSS

- React escapes text. The risky places:
  - `dangerouslySetInnerHTML`: only with `DOMPurify.sanitize(html)`, and only when you truly need HTML.
  - User links: allow only `https:`, `http:` and `mailto:`, checked with `new URL()`. `javascript:` gets through `href` otherwise.
  - Markdown: render with a library that leaves raw HTML out, or sanitize what it produces.
  - `target="_blank"` always comes with `rel="noopener noreferrer"`.
  - Uploaded SVG or HTML is never shown inline (§8).
- CSP (§6) is the backstop, not the defence.

## 5. CSRF

Cookie sessions mean any site can try to send requests as your user. Use layers (ASVS 3.5.1–3.5.3):
1. Only POST, PUT, PATCH and DELETE change anything. GET never does.
2. Cookies are `SameSite=Lax`.
3. Your own middleware checks every unsafe method on `/api/*` (Better Auth checks `/api/auth/*` itself):

```ts
app.use("/api/*", async (c, next) => {
  if (["GET", "HEAD", "OPTIONS"].includes(c.req.method)) return next();
  if (c.req.path.startsWith("/api/webhooks/")) return next();       // signed instead
  const origin = c.req.header("origin");
  const site = c.req.header("sec-fetch-site");
  if (origin !== new URL(cfg.APP_URL).origin || site === "cross-site")
    throw new AppError(403, "forbidden", "Cross-site request refused");
  const ct = c.req.header("content-type") ?? "";
  if (!ct.startsWith("application/json") && !c.req.path.startsWith("/api/files"))
    throw new AppError(415, "unsupported_media_type", "JSON only");
  return next();
});
```

4. `Origin: null` and a missing Origin on an unsafe method are refused.
5. No CORS. If it's ever needed: an explicit list of origins, never `*` with credentials.
6. API test: a POST with `Origin` set to another site → 403.

## 6. Security headers

Set them in one middleware on every response. Starting values:

```
Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline';
  img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; object-src 'none';
  base-uri 'self'; form-action 'self'; frame-ancestors 'none'; upgrade-insecure-requests
Strict-Transport-Security: max-age=63072000; includeSubDomains      (production only; ASVS 3.4.1)
X-Content-Type-Options: nosniff
Referrer-Policy: strict-origin-when-cross-origin
Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=()
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-site
X-Frame-Options: DENY
Cache-Control: no-store                                             (/api replies with user data)
```

- Remove `X-Powered-By`. Hono's `secureHeaders()` covers several of these, but **sets no CSP unless you give it one**. Pass the policy above, and change its frame option to DENY.
- A Vite production build has no inline scripts, so `script-src 'self'` works. Keep `index.html` free of inline `<script>`. Radix and shadcn usually need `'unsafe-inline'` for styles. Test in the browser.
- Stripe Checkout as a redirect needs no CSP change. Embedded Stripe.js would need `js.stripe.com` in script-src and frame-src. Add only what you use.
- New or risky policy changes: ship as `Content-Security-Policy-Report-Only` first, look at the console, then enforce.
- Add `preload` to HSTS only if the owner says their whole domain will always be HTTPS.
- Check: send a HEAD request to `/` and `/api/health` and read the headers, then open each page and confirm the console shows no CSP errors.

## 7. SSRF

Use this guard for any feature that fetches a URL a user gave: link previews, imports, outgoing webhooks, "fetch image from URL".

`lib/ssrf.ts` does this, in order:
1. Parse with `new URL()`. Allow only the `https:` scheme (and `http:` if the feature needs it). No usernames or passwords in the URL. Ports only 80 and 443.
2. Resolve DNS yourself and refuse if **any** address is in one of these ranges:
   - IPv4: 0.0.0.0/8, 10/8, 100.64/10, 127/8, 169.254/16 (includes the cloud metadata address 169.254.169.254), 172.16/12, 192.168/16, 224/4 and above
   - IPv6: ::1, fc00::/7, fe80::/10, ::ffff:0:0/96 (IPv4-mapped; check the IPv4 inside), 64:ff9b::/96
3. Connect to the IP you checked, not the name, so DNS can't change in between. One way: an undici `Agent` whose `connect.lookup` returns the checked address.
4. No automatic redirects. Follow at most 3 by hand, running steps 1–3 again each time.
5. A 5 s timeout, a 5 MB response cap, an allowlist of content types. Never send cookies or auth headers along.

This matters more than usual here: the app runs on a machine where internal services and metadata addresses can be reached. Test: `http://169.254.169.254/`, `http://localhost:$PORT/`, `http://[::1]/` and a DNS name that points to 127.0.0.1 are all refused.

## 8. Uploads

ASVS V5. Full design in architecture.md §6. Checklist:
- [ ] Size capped while streaming (413). Per-user total and count caps.
- [ ] Type from the file's first bytes, against an allowlist (415). Extension and `Content-Type` ignored.
- [ ] Random file name under `$DATA_DIR/uploads/`. The user's name never touches the path (no `../`).
- [ ] Images re-encoded with metadata stripped. That also breaks polyglot files.
- [ ] Served only through a route that checks access, with `nosniff`, `default-src 'none'` CSP, and `attachment` for anything that isn't an image.
- [ ] SVG and HTML refused, or download-only.
- [ ] Archives (zip) aren't unpacked unless the feature needs it. If it does, cap the file count, the total unpacked size, and check every path.
- [ ] Tests: a 20 MB file → 413; a renamed `.exe` called `.png` → 415; another user's file id → 404.

## 9. Secrets

The build rules already cover where secrets come from. On top of that:
- The logger redacts these keys wherever they appear: `authorization`, `cookie`, `set-cookie`, `password`, `token`, `secret`, `apiKey`, `stripe-signature`.
- Never log the whole settings object. Never return a secret, or its length, in an API reply.
- No secret in any `VITE_*` value. After `npm run build`, `check.sh` searches `dist/` for the patterns below.
- A cheap scan in `check.sh`:
  `git grep -nE '(sk|rk)_(live|test)_[0-9A-Za-z]{16,}|whsec_[0-9A-Za-z]{16,}|PRIVATE KEY' -- ':!*.md' && exit 1 || true`
- If a secret ever lands in git, tell the person right away. It must be rotated where it was issued. Rewriting history alone isn't enough.

## 10. Dependency hygiene

- `package-lock.json` is committed. `check.sh` installs with `npm ci`.
- `.npmrc`:
  ```
  save-exact=true
  ignore-scripts=true
  ```
  Then run `npm rebuild <pkg>` for the few packages that truly need their install step. Check that `sharp` and `esbuild` still work: they ship prebuilt binaries as optional dependencies. Reason: in 2025, worms in npm packages spread through install-time scripts.
- Before adding a package:
  - Does the platform already do it? `node:sqlite`, `node:crypto`, `fetch`, `Intl`, `structuredClone`.
  - Is it the real package? Check the exact name, the publisher, recent downloads and the repository. Names an AI suggests can be fakes ("slopsquatting").
  - Is the version at least a few days old? Brand-new releases are where hijacked versions show up.
  - Is the licence compatible (MIT, Apache-2.0, BSD, ISC)? Note anything else to the person.
- `check.sh` runs `npm audit --omit=dev --audit-level=high` and fails on high or critical problems in runtime dependencies. Fix by upgrading. Never hide it by lowering the level.
- No third-party scripts in the page by default: no analytics, chat widgets or font CDNs. Fonts are self-hosted.

## 11. Fail closed and timeouts

- Every outbound call has a timeout: `fetch(url, { signal: AbortSignal.timeout(5000) })`. Stripe and email SDKs get explicit timeouts and a bounded number of retries.
- An access helper that throws means "deny". Never catch it and continue.
- If a required setting is missing at boot, the app stops with a clear message. If an optional one is missing, that feature says so honestly.
- Shutdown on SIGTERM: stop accepting requests, finish the work in flight (up to 10 s), close the database.

## 12. Security review before "done"

- [ ] Access matrix tests pass for every endpoint.
- [ ] `grep -rn 'prepare(' src/server | grep -F '${'` finds nothing (no SQL built from template strings).
- [ ] `grep -rn 'dangerouslySetInnerHTML\|eval(\|new Function\|child_process' src` finds nothing, or only sanitized or argument-array uses.
- [ ] Headers present on `/` and `/api/health`; no `X-Powered-By`.
- [ ] A POST from another Origin → 403. A form-encoded body sent to a JSON endpoint → 415.
- [ ] The 4th wrong password in 10 s → 429.
- [ ] Reset and sign-up replies don't reveal whether an account exists. Reset links work once and expire.
- [ ] Changing email or password and deleting the account need a recent sign-in.
- [ ] Webhook with a bad signature → 400. The same event id twice → one effect.
- [ ] Upload tests (§8) pass. SSRF tests (§7) pass, if the app fetches URLs.
- [ ] No secrets in git, `dist/` or the logs.
- [ ] Audit clean. Lockfile committed. Every dependency is real and needed.
- [ ] A forced error returns no stack trace, SQL or file path.
