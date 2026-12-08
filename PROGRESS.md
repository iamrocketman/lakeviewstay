# Lakeview Stay build progress (working notes)

## ARCHITECTURE PIVOT (user request, mid-build)
Backend = Rust (Axum 0.8, Tokio, SQLx 0.9, Argon2, tower-http, tracing, utoipa 6) in `backend/`.
Frontend = Next.js 16 (App Router, TS, Tailwind 4, shadcn/ui, lucide) in `frontend/`, REST only.
Discarded from first pass: Prisma schema/migrations, NextAuth, server actions, Vitest DB tests
(logic was ported to Rust; reference copy only in the session scratchpad).

Toolchains (user-local): Node at ~/.local/node/bin, Rust at ~/.cargo (source ~/.cargo/env).
Dev DB: `cd dev && npm run db` → postgres://islamstay:islamstay@127.0.0.1:54329/islamstay_app
Tests: `cd backend && cargo test` (needs DATABASE_URL; #[sqlx::test] makes a DB per test).

## Decisions
- Stay dates DATE, half-open [check_in, check_out); "today" in Asia/Dhaka (chrono-tz).
- PENDING doesn't hold dates; CONFIRMED/COMPLETED do.
- Availability = confirmed bookings ∪ active external events ∪ manual blocks.
- Writers: tx + pg_advisory_xact_lock(hashtext(property)) + recheck; EXCLUDE bookings_no_overlap backstop (23P01→409).
- SQL strings are static (concat! + booking_cols! macro) — no AssertSqlSafe.
- Runtime queries (query_as), no compile-time macros → builds without a DB.
- Sessions: opaque token, SHA-256 hash stored; Argon2id passwords; Origin check on mutations.
- Browser → Next `/api/*` rewrite → Rust (first-party cookies). Server components call API_INTERNAL_URL.
- Images stored in Postgres (image_blobs) served by API with immutable caching (no extra storage service).
- iCal scheduler in-process (tokio interval) guarded by pg_try_advisory_lock.

## Phases
- [x] Booking core in Rust + tests (incl. 20-way race, constraint backstop)
- [x] iCal parse/export/fetch(SSRF-safe DNS)/sync + tests
- [x] Auth (argon2, sessions, AdminUser, CSRF origin), rate limit, audit
- [x] REST routes public/admin + OpenAPI (operation ids unique; TS types via `npm run gen:api`)
- [x] main: serve/migrate/create-admin/seed/sync/openapi; scheduler
- [x] Frontend rewired to REST (+ shadcn/ui mapped to brand), full admin UI
- [x] Dockerfile, fly.toml, railway.json, .env.example files, README
- [x] Local E2E smoke test through Next `/api` rewrite (data cleaned afterwards)

- [x] Guest accounts (2026-12-09): migration 0003 (guests, guest_sessions, guest_tokens, bookings.guest_id), /api/account/*, /account pages, booking-form auto-fill; tests/account.rs (6 tests, 48 total)

## Open / next
- Deployments (Neon/Fly/Vercel) not yet performed against real accounts.
- Guest sign-up needs Resend (RESEND_API_KEY, EMAIL_FROM) in production; locally the links are in the API log.
- Real property content, photos, prices, contact settings: owner to enter in admin.
- Optional: payment gateway, object storage for photos, restricting API ingress to the frontend.
- Old root `.env` (Prisma/NextAuth era) is unused and git-ignored; safe to delete.
