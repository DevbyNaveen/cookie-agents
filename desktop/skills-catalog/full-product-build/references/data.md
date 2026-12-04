# Data: SQLite done right

One SQLite file under `$DATA_DIR` holds all of the product's data, including Better Auth's tables. Get these settings right on day one. Changing them later is costly.

## 1. Opening the database

```ts
// src/server/db/index.ts
import { DatabaseSync } from "node:sqlite";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

export function openDb(dataDir: string) {
  mkdirSync(dataDir, { recursive: true });
  const db = new DatabaseSync(join(dataDir, "app.db"), { timeout: 5000 }); // busy timeout, Node ≥ 22.16
  db.exec(`
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    PRAGMA foreign_keys = ON;
    PRAGMA busy_timeout = 5000;
    PRAGMA temp_store = MEMORY;
    PRAGMA cache_size = -20000;
    PRAGMA journal_size_limit = 67108864;
    PRAGMA optimize = 0x10002;
  `);
  return db;
}
```

What each setting is for:
- **WAL**: people reading don't block a write, and the write doesn't block them. Once set, it stays set in the file. It only works on a local disk, never a network share.
- **synchronous = NORMAL**: with WAL, a crash of the app loses nothing. A power cut may lose the last few commits. For a money ledger where every commit must survive a power cut, use `FULL`.
- **foreign_keys = ON**: plain SQLite has this off. `node:sqlite` turns it on by default, but set it anyway so it's visible. A test asserts `PRAGMA foreign_keys` returns 1.
- **busy timeout 5000 ms**: wait instead of failing at once when the database is locked.
- **cache_size -20000**: about 20 MB of page cache. `journal_size_limit` keeps the WAL file from staying huge.
- **optimize 0x10002** when the connection opens. Then run `PRAGMA optimize` once a day (a scheduled job) and after every migration.

One connection for the whole process is right at this size. `node:sqlite` is synchronous, so one slow query stalls every request. Keep queries short and indexed.

`node:sqlite` is still marked experimental on Node 22. Use `DatabaseSync` and `StatementSync` (newer Node versions rename them, but the old names keep working).

## 2. Transactions

```ts
export function tx<T>(db: DatabaseSync, fn: () => T): T {
  db.exec("BEGIN IMMEDIATE");
  try { const out = fn(); db.exec("COMMIT"); return out; }
  catch (e) { db.exec("ROLLBACK"); throw e; }
}
```

- `BEGIN IMMEDIATE` takes the write lock at the start. A transaction that reads first and writes later can hit `SQLITE_BUSY`, and the busy timeout doesn't save it.
- `fn` is synchronous. No `await` inside it: another request could run its own statements in the middle of your transaction on the same connection. Do any outside call (Stripe, email, fetch) before or after, never inside.
- Every change that writes more than one row is one transaction: the order and its items and its job; an invite and its email job.
- Use `RETURNING *` to get back the row you inserted or updated.
- Prepare statements once per module, not per request, for the hot paths.
- Never build SQL by adding user values into a string. Use `?` placeholders. A column name for sorting comes from a fixed allowlist: `const col = { name: "name", created: "created_at" }[sort]`.

## 3. Schema checklist

Go through this list for every table:

- [ ] `STRICT` table (needs SQLite ≥ 3.37). Types: INTEGER, REAL, TEXT, BLOB, ANY.
- [ ] `id TEXT PRIMARY KEY` holding a random id (UUIDv7 or 20+ random characters) for anything that appears in a URL. Never sequential ids in URLs. You still check access every time; random ids are a second guard.
- [ ] `created_at INTEGER NOT NULL`, `updated_at INTEGER NOT NULL`: Unix milliseconds in UTC, the same for the whole app. Show times in the viewer's time zone with `Intl.DateTimeFormat`.
- [ ] Every owned row has `owner_id TEXT NOT NULL REFERENCES user(id) ON DELETE CASCADE`. Choose CASCADE, SET NULL or RESTRICT deliberately, and write the choice in AGENTS.md.
- [ ] `NOT NULL` unless empty means something.
- [ ] `CHECK` for enums (`status TEXT NOT NULL CHECK (status IN ('draft','sent','paid'))`) and ranges (`CHECK (qty > 0)`).
- [ ] `UNIQUE` for natural keys (slug per owner: `UNIQUE (owner_id, slug)`). The database enforces it, and the service turns the error into a 409.
- [ ] Money: `amount_minor INTEGER NOT NULL`, `currency TEXT NOT NULL CHECK (length(currency) = 3)`. Never REAL.
- [ ] Booleans: `INTEGER NOT NULL DEFAULT 0 CHECK (x IN (0,1))`.
- [ ] JSON only for truly free-form data: `TEXT CHECK (json_valid(x))`.
- [ ] An index on every foreign key column, and one matching every list query's `WHERE` + `ORDER BY`, e.g. `CREATE INDEX projects_owner_recent ON projects(owner_id, created_at DESC, id DESC);`.
- [ ] Check each list query with `EXPLAIN QUERY PLAN`: it should say `SEARCH … USING INDEX`, not `SCAN` on a table that grows.
- [ ] Soft delete (`deleted_at`) only when the product has a trash or undo. Otherwise remove the row; that keeps erasure requests simple.
- [ ] Columns that hold personal data are listed in AGENTS.md. Export and account deletion use that list.

Example:

```sql
CREATE TABLE project (
  id TEXT PRIMARY KEY,
  owner_id TEXT NOT NULL REFERENCES user(id) ON DELETE CASCADE,
  name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
  notes TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','archived')),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE (owner_id, name)
) STRICT;
CREATE INDEX project_owner_recent ON project(owner_id, created_at DESC, id DESC);
```

## 4. Migrations

- Files: `src/server/db/migrations/0001_init.sql`, `0002_add_invites.sql`, … Four digits, applied in order.
- Ledger table: `schema_migrations(version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at INTEGER NOT NULL)`.
- `migrate.ts` at boot:
  1. Read the ledger and list the files.
  2. If the database already holds data and something is pending, back it up first: `VACUUM INTO '$DATA_DIR/backups/pre-0005-<time>.db'`.
  3. Apply each pending file inside its own `BEGIN IMMEDIATE` … `COMMIT`, together with its ledger row.
  4. Run `PRAGMA optimize`.
  5. Stop the boot with a clear error if any migration fails. Never serve on a half-migrated schema.
- Forward only. A migration that has run anywhere is never edited; fix it with the next number.
- Adding a `NOT NULL` column needs a `DEFAULT`. Fill old rows in their own migration, separate from schema changes.
- SQLite's `ALTER TABLE` can add, rename and drop columns. For anything else (a new constraint, a changed type, a new foreign key), rebuild the table:
  1. `PRAGMA foreign_keys = OFF` (outside the transaction)
  2. `BEGIN`
  3. `CREATE TABLE new_x (…)`
  4. `INSERT INTO new_x SELECT … FROM x`
  5. `DROP TABLE x`
  6. `ALTER TABLE new_x RENAME TO x`
  7. Re-create the indexes and triggers
  8. `PRAGMA foreign_key_check` must return no rows
  9. `COMMIT`
  10. `PRAGMA foreign_keys = ON`
- **Better Auth tables:** run Better Auth's CLI `generate` command (see its `--help`). It writes the SQL for `user`, `session`, `account`, `verification`, plus `rateLimit` when the limiter uses database storage. Save that SQL as your next numbered migration. Don't let the CLI apply tables directly: all schema lives in one ordered history. After adding a Better Auth plugin, generate again and save only the difference as a new migration.
- App tables reference `user(id)`. Don't add your own columns to Better Auth's tables by hand. Use its `additionalFields` setting, so its code knows about them, then generate.
- `check.sh` tests two paths: all migrations on an empty database, and the pending ones on `tests/fixtures/previous.db` (a copy of the last released schema with a few rows). Update that fixture when you release a version.

## 5. Seed data vs test data

| | Seed | Test |
|---|---|---|
| Purpose | Something to look at while building | Proving behaviour |
| Runs | `npm run seed`, by hand only | Every `check.sh` run |
| Where | The dev `$DATA_DIR` | A temp directory per test file, or `:memory:` |
| Guard | Refuses when `NODE_ENV=production`, or when any real user exists | Never opens the real `$DATA_DIR` |

- Factories in `tests/factories.ts`: `makeUser(db, over?)`, `makeProject(db, { owner, ...over })`. They return typed rows and use random ids and emails (`u_<random>@example.test`).
- E2E runs start the built app with its own temp `DATA_DIR` and a random port (Playwright `webServer`). Nothing touches the live database.
- Before handing over, run a count on the live database and show it to the person, e.g. `SELECT count(*) FROM user` and the main tables. It should hold only what real people made. Never fake numbers to fill it.

## 6. Backups and a restore test

- Daily, a scheduled job runs `VACUUM INTO '<DATA_DIR>/backups/app-<YYYYMMDD>.db'`. That makes a consistent copy while the app is live. The target file must not already exist. `sqlite.backup(db, path)` from `node:sqlite` works too: it returns a Promise and the database stays usable while it runs.
- Copy `uploads/` next to it (hard links or rsync into `backups/uploads-<YYYYMMDD>/`).
- Keep 7 daily and 4 weekly copies. The job keeps only these; it never removes the live database or uploads.
- A backup on the same machine protects against bad changes, not against losing the machine. Offer the person an off-machine copy (Litestream to object storage, or a copy to their own storage). That needs their storage credentials. Never pretend it's set up.
- **A backup nobody has restored isn't a backup.** `scripts/restore-test.sh`:
  1. Copy the newest backup to a temp dir.
  2. Open it and run `PRAGMA integrity_check`; it must print `ok`.
  3. Run `PRAGMA foreign_key_check`; it must print nothing.
  4. Compare row counts of the main tables against the live database. They should be close, given the backup's age.
  5. Run the app's migrations against it. Nothing should be pending, or the pending ones should apply cleanly.
- Run the restore test once before handing over, and say you did. Write the restore steps in README.md: stop the app, move the current `app.db`, `app.db-wal` and `app.db-shm` aside into a dated folder, copy the backup in as `app.db`, start the app.
