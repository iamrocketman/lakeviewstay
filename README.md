# Lakeview Stay

*Stay Comfortably. Feel at Home.* A direct-booking website for furnished apartments in Uttara, Dhaka. It includes an owner dashboard and Airbnb calendar synchronisation (iCal).

## Screenshots

**Home page**

![Lakeview Stay home page](docs/screenshots/home.png)

| Apartments | Apartment details |
|---|---|
| ![Apartment list with filters](docs/screenshots/properties.png) | ![Apartment details page](docs/screenshots/property.png) |

**Guest accounts**: customers sign up with their email, then see every booking, its dates and the stay details

| My account | Booking details |
|---|---|
| ![Guest account with upcoming and past stays](docs/screenshots/account.png) | ![Booking details with dates, address, map and price](docs/screenshots/account-booking.png) |

![Create an account](docs/screenshots/account-signup.png)

**Owner sign-in** (the admin dashboard is behind this login)

![Owner sign-in page](docs/screenshots/admin-login.png)

*Screenshots are from local development. Floretta Apartments (Sector 10) has real photos and its address; the other listing is still a placeholder. The account screenshots use sample bookings.*

```
backend/    Rust API: Axum, Tokio, SQLx (PostgreSQL), Argon2, tower-http, tracing, utoipa
frontend/   Next.js 16 App Router site and admin UI: TypeScript, Tailwind 4, shadcn/ui, Lucide
dev/        Local PostgreSQL for development and tests (embedded-postgres, no Docker needed)
```

## Architecture

```
Browser ──► Next.js (Vercel) ──/api/* rewrite──► Rust API (Fly.io / Railway) ──► PostgreSQL (Neon)
              │ server components                ▲   │
              └── fetch API_INTERNAL_URL ────────┘   └── every 30 min: fetch Airbnb .ics, import
                                                        Airbnb fetches /api/ical/{token}.ics
```

- **Modular monolith in Rust.** All business logic, validation, authorisation and database access is in `backend/`. Its modules are `booking` (rules, availability, transactional service), `calendar` (iCal parse, export, SSRF-safe fetch, sync, scheduler), `auth`, `security` (rate limits, CSRF, audit), `notify` (email) and `http` (REST handlers and OpenAPI).
- **The frontend contains no backend logic.** Server components call the API with `fetch`, and browser code calls same-origin `/api/*`, which Next rewrites to the API. Because of that rewrite, the admin session cookie is first-party, the browser never learns the API's address, and the backend's Origin check sees the site's own origin. No database credentials exist in the frontend.
- **OpenAPI.** The spec is served at `GET /api/openapi.json` (signed-in admins only, since it lists the admin routes), or run `lakeviewstay-api openapi`. The frontend's TypeScript types are generated from it with `npm run gen:api`.

### Booking correctness (the core guarantee)

- Stays are `DATE` values in half-open ranges `[check_in, check_out)`. One guest's check-out day can be the next guest's check-in day. "Today" is computed in Asia/Dhaka.
- A date is **unavailable** if it is covered by a booking that is AWAITING_PAYMENT (until its payment deadline), PAYMENT_SUBMITTED, CONFIRMED or COMPLETED, by an event from an active imported calendar (e.g. Airbnb), or by a manual block. Requests waiting for approval do **not** hold dates. Many guests can request the same dates, and only one can be approved.
- Every write that could create an overlap opens a transaction and takes `pg_advisory_xact_lock` for that property. It then re-checks all three sources and only then writes.
- **Database backstop:** a PostgreSQL `EXCLUDE USING gist (property_id WITH =, daterange(check_in, check_out, '[)') WITH &&) WHERE status IN ('CONFIRMED','COMPLETED')` constraint. Even a bug or a manual SQL insert cannot create two overlapping confirmed bookings. That violation returns HTTP 409 `DATES_UNAVAILABLE`.
- Before an admin confirms a request, the property's Airbnb calendars are re-imported if they are older than 5 minutes. A guest request triggers the same refresh after 30 minutes.
- Nights, totals, minimum and maximum stay, guest limits, the advance window and "not in the past" are all enforced server-side. Prices are whole BDT (`BIGINT`).

Tests prove this against a real PostgreSQL. In `backend/tests/booking.rs`, 20 concurrent confirmed bookings for overlapping dates race over 20 connections, and exactly one wins. Another test shows the constraint rejects raw SQL overlaps.

### Approval and payment flow

```
PENDING_APPROVAL --approve--> AWAITING_PAYMENT --guest submits TrxID--> PAYMENT_SUBMITTED --host verifies--> CONFIRMED --> COMPLETED
       |                         |      ^                                      |
     reject                 6 h pass   '------ payment not received ----------'
       v                         v          (new link, new 6 h)
    REJECTED                 CANCELLED (dates released, guest emailed)
```

- **Approve** (`/admin` inbox) re-imports the Airbnb calendar first, then checks every calendar inside the property lock. If the dates are still free, they are held for **6 hours** and the guest is emailed a payment link (`/pay/{reference}?t=...`). Approval is refused until a bKash or Nagad number is set in Admin -> Settings.
- **Deposit:** stays of 7+ nights pay 20% now and the rest at check-in; shorter stays pay in full. Amounts are always worked out by the server; anything the browser sends is ignored.
- The guest pays by bKash/Nagad Send Money and enters the sender number and **TrxID**. A TrxID can be used only once (unique in the database). Guest-reported payments count as paid only after the host presses **Received** on `/admin/payments`.
- **Payment page:** the bKash/Nagad number with a Copy button and Send Money steps (the mobile path: a guest can't scan a QR on the phone they pay with), plus the host's **bKash QR** (uploaded in Admin -> Settings, max 2 MB) with a "Save QR image" button for paying from another phone or a bank app.
- **Coupons** (`/admin/coupons`, ADMIN creates; both roles see): percent or fixed taka, optional expiry and max uses. The guest applies a code on the payment page **before** sending money; the server works out the discount from the price before any coupon, re-splits deposit and balance, and never takes the total below ৳1. The code is locked once a payment is reported. Uses count bookings holding the code that were not rejected or cancelled, so a released hold gives its use back. Codes are rate-limited per IP and per booking against guessing.
- **Payment link for WhatsApp:** approve and "not received" return the guest's link once (only its hash is stored); the admin shows it with Copy and WhatsApp buttons for that browser tab. "Make a new one" issues a fresh link and the old one stops working.
- **Check-ins** (`/admin/checkins`) lists confirmed stays in the next 7 days with money still due; "received" records the exact balance.
- Every action is a conditional update: a second click, a second device or a stale page gets `409 ALREADY_HANDLED` and the page refreshes. Every action is written to the audit log and shown in the booking's History.
- Unpaid holds expire on their own (checked on every booking, approval and once a minute); the guest gets a "booking released" email.
- The payment link secret is stored only as a hash, sent to the API in the `X-Pay-Token` header (never in an API URL), and replaced when a payment is rejected. Signed-in guests can also pay from their account.
- Both admin roles can handle bookings; only ADMIN can change settings, users and payment numbers.

### Notifications and alerts

- **Outbox:** every email and push is first written to `notification_outbox` with an event-specific dedupe key (so a retried request or a second click never sends twice), then sent at once. A worker runs every 30 seconds: it claims due rows with `FOR UPDATE SKIP LOCKED` and a 2-minute lease (safe with several replicas), retries failures after 1 min, 5 min, 30 min and then every 2 h, and after **5 failures** marks the row DEAD and raises a `NOTIFICATION_FAILED` alert. Message content is erased once a row is finished, and finished rows are deleted after 30 days.
- **Web Push** (no third-party push service): the API signs with VAPID (ES256) and encrypts each message itself (RFC 8291 `aes128gcm`, checked against the RFC test vector). Hosts turn it on per device in **Admin -> Account**; subscriptions are only accepted for the real push services (Google, Mozilla, Apple, Microsoft), are removed when the push service says they are gone, and are deleted when a user is deactivated. Lock-screen text carries the reference and first name only. Endpoints and keys are never logged.
- **Installable admin:** `/admin` is a small PWA (`public/admin/manifest.webmanifest` and `sw.js`, scope `/admin`). **iPhone needs it added to the Home Screen** before it can receive notifications; the admin shows how in Safari.
- **Hosts are told** about new requests and payments to verify (push and email), get a reminder push after a request has waited **2 h** and **12 h**, and the guest gets one email reminder when less than 2 h of the payment window is left.
- **Requests expire after 24 h** without an answer: the booking becomes REJECTED, the guest is told "we could not reply in time", and a `REQUEST_EXPIRED` alert is raised. (This window is a business choice: `approval_expires_at`, set when the request is made.)
- **Alerts** (`/admin/alerts`, with a count in the menu): `AIRBNB_CLASH` (an Airbnb reservation overlaps dates held for a website guest), `CALENDAR_SYNC_FAILING` (no successful Airbnb read for 3 h), `NOTIFICATION_FAILED` and `REQUEST_EXPIRED`. Each is raised once and pushed and emailed to hosts; resolving is recorded with who did it.
- **Open admin pages** check for new work every 10 seconds, play a short chime (mute in the menu) and show a banner when a new request, payment or alert arrives. Nothing plays on the first load.

### Airbnb calendar sync (iCal)

- **Import:** per property, paste Airbnb's *Export calendar* URL in Admin → Properties → Calendar sync.
  - A scheduler syncs every `SYNC_INTERVAL_MINUTES` (default 30). A `pg_try_advisory_lock` ensures one sync at a time, even with several instances.
  - There are **Sync now** buttons and a per-calendar log showing last attempt, last success, last error and counts.
  - Events are upserted by `(calendar_id, UID)`: added, updated, or removed when they disappear from the feed. The same feed never produces duplicates.
- **Fails closed:** if a feed can't be fetched or parsed, the previously imported dates are **kept** and the error is shown in the dashboard.
- **Fetch hardening:** HTTPS on port 443 only, no credentials in the URL, a DNS resolver that refuses private, loopback and link-local addresses, manual redirects (at most 3, each re-validated), a 15 s timeout and a 2 MB cap.
- **Export:** each property has a secret `…/api/ical/{token}.ics` URL to paste into Airbnb → *Import calendar*. It lists confirmed and completed direct bookings and manual blocks only, with no guest details. The token can be rotated.
- **Overlap warnings:** if an imported Airbnb reservation overlaps a confirmed direct booking, it is flagged in the sync result, on the booking page and in the logs.
- **Not real-time.** iCal is polling on both sides: we import every 30 minutes, and Airbnb refreshes its imports on its own schedule, typically every few hours. A short double-booking window between platforms is therefore possible. Confirm requests promptly. Airbnb offers no real-time API to individual hosts.

### Guest details and ID (for damage claims)

- With every website request, guests give their **permanent address**, an **emergency contact** (name and phone), the **names of the other adults** staying, and a **photo of their NID, passport or driving licence**. They must also tick: "*I confirm these details are true. I agree to the house rules, and I will pay for any damage to, or loss of, the apartment, its furniture or its contents during my stay.*" The exact wording and the time they agreed are saved with the booking.
- The browser shrinks the ID photo to a JPEG of at most 1800 px (typically 100–300 KB) before upload, which also removes location data. The server accepts only real JPEG/PNG/WebP images, up to 5 MB.
- These details live in their own table (`booking_guest_details`) and are shown **only in the admin**, on the booking page ("Guest identity"). The ID photo appears only when you click "Show ID photo"; it is never cached, and every view is written to the audit log. Guests' own account pages, the status lookup and emails never include them.
- **ID photos are deleted automatically** 90 days after check-out, or 30 days after a request is declined or cancelled; the rest of the record stays. Change `KEEP_ID_DAYS_*` in `backend/src/booking/details.rs` if you need a different period.
- Bookings you add yourself in the admin don't need these details.

### Guest accounts

- Customers create an account with name, email, optional phone and a password (at least 10 characters). Before they can sign in they open the link in a **verification email** and enter their password. Requiring both the inbox and the password means someone who signs up with another person's email can't take the account over when the real owner clicks the link; the owner reclaims the address with "forgot password". Password reset works by emailed link (valid 1 hour, single use) and signs the account out everywhere.
- **My account** (`/account`) lists upcoming stays and past or cancelled ones. Each booking page shows the dates with check-in and check-out times, nights and guests, the price breakdown, payment status, house rules, the location and contact options. A private street address and map pin appear only once the booking is confirmed.
- Bookings show up if they were made while signed in **or** with the same email before the account existed. Because sign-in needs an email verified with both the link and the password, registering someone else's address never reveals their bookings.
- Guests can **withdraw a pending request** themselves. Confirmed bookings still go through the owner. The guest and the owner's notification address are emailed, and the action is in the audit log.
- **Faster booking:** when signed in, the booking form fills in name and phone, books under the account email, and links the request to the account.
- Guest accounts are completely separate from owner and staff accounts: their own tables (`guests`, `guest_sessions`, `guest_tokens`), their own `lakeviewstay_guest` cookie, and routes under `/api/account/*`. A guest session is rejected by every admin route.
- **Email is required in production** for sign-up and password reset (set `RESEND_API_KEY` and `EMAIL_FROM`). In local development (`COOKIE_SECURE=false`) with email unset, each email's text, including the link, is written to the API log instead.

### Security

| Concern | Implementation |
|---|---|
| Passwords | Argon2id (`argon2` crate), at least 12 characters; hashing runs on a blocking thread; constant-time-ish login using a dummy hash for unknown emails |
| Sessions | Random 256-bit token in an `HttpOnly; Secure; SameSite=Lax` cookie; only its SHA-256 hash is stored; expiry and revocation on logout, password change and deactivation |
| Authorisation | Every `/api/admin/*` handler requires the `AdminUser` extractor, which returns 401 without a valid session. Roles: ADMIN (everything) and STAFF (bookings, payments, manual blocks, photos, reviews and Sync now; property details, calendar connections, settings, users and the audit log are ADMIN-only). The Next `proxy.ts` redirect is only a UX convenience |
| CSRF | SameSite=Lax cookie plus an Origin allow-list on every non-GET request (cross-site writes get 403) |
| Rate limits | Stored in PostgreSQL (works across instances): login 10 per 15 min per email and per IP; booking requests 6 per 10 min per IP and 5 per hour per email; sync 30 per 10 min; plus a honeypot field |
| Input | All input validated and normalised in Rust with per-field 422 errors; control characters stripped; React escapes output; JSON-LD is `<`-escaped |
| Uploads | JPEG, PNG or WebP only, detected by **magic bytes** (not the extension or the client's content type); 8 MB per file; stored in PostgreSQL and served with `nosniff` |
| Errors | Database and internal errors are logged server-side; clients get a generic message with a code |
| Privacy | The exact address is never returned by public endpoints; calendar URLs are masked in API responses; the export feed has no personally identifiable information (PII) |
| Headers | `nosniff`, `X-Frame-Options`, `Referrer-Policy`, HSTS (Vercel), `no-store` on admin APIs, noindex on admin pages |

## Database schema

Migrations are in `backend/migrations/` and are applied automatically on server start, or with `lakeviewstay-api migrate`.

| Table | Purpose |
|---|---|
| `users` | Admin and staff accounts (email, Argon2 hash, role, active) |
| `sessions` | Hashed session tokens, expiry, last seen, IP and user agent |
| `properties` | Listing, capacity, `nightly_price` (0 = not bookable), cleaning fee, min/max nights, check-in/out times, house rules, `is_placeholder`, `ical_export_token` |
| `property_images` and `image_blobs` | Photo metadata and order, plus the bytes (sniffed content type, ≤ 8 MB) |
| `amenities` and `property_amenities` | Amenity catalogue (with Lucide icon names) and assignments |
| `bookings` | Reference, dates, guests, pricing snapshot, status (PENDING_APPROVAL / AWAITING_PAYMENT / PAYMENT_SUBMITTED / CONFIRMED / REJECTED / CANCELLED / COMPLETED), deposit and balance, payment deadline, hashed payment-link secret, payment status, source, guest details, notes. Holds the **EXCLUDE** constraint |
| `payments` | Per booking: kind (DEPOSIT / BALANCE / OTHER), method, amount, unique TrxID, sender number, review (SUBMITTED / VERIFIED / REJECTED) and who verified it. Only VERIFIED rows count as paid |
| `external_calendars`, `external_calendar_events`, `calendar_sync_logs` | iCal feeds, imported events (unique per calendar and UID) and sync history |
| `blocked_dates` | Manual blocks (exported to Airbnb) |
| `reviews` | Genuine guest reviews added by the owner; only published ones are shown |
| `audit_logs` | Logins and every admin change |
| `site_settings` | Contact details (phone, WhatsApp, email, address, social links, notification email), bKash/Nagad numbers and the bKash QR image |
| `rate_limits` | Fixed-window counters |
| `notification_outbox` | Emails and pushes to send: dedupe key, status (PENDING / SENDING / FAILED / SENT / DEAD / SKIPPED), attempts, next attempt, lease; content cleared when finished |
| `push_subscriptions` | Admin devices for Web Push (endpoint, keys, device name, last used) |
| `coupons` | Coupon codes: kind (PERCENT / AMOUNT), value, max uses, expiry, active. Bookings keep `coupon_code` and `discount_amount` |
| `admin_alerts` | Problems for a host to resolve (kind, message, booking, dedupe key, resolved by) |

## Configuration

### Backend (`backend/.env`, see `backend/.env.example`)

| Variable | Required | Description |
|---|---|---|
| `DATABASE_URL` | ✓ | PostgreSQL URL. On Neon use the **direct** (non-pooled) connection string with `sslmode=require` |
| `SITE_URL` | ✓ prod | Public site URL; always allowed as an Origin; used in email links |
| `ALLOWED_ORIGINS` | | Extra allowed origins, comma separated (e.g. Vercel preview URLs) |
| `PUBLIC_API_URL` | | Base URL for iCal export links (default `SITE_URL`, which goes through the rewrite) |
| `COOKIE_SECURE` | | `true` (default). Set `false` only for local http |
| `SESSION_TTL_HOURS` | | Default 8 |
| `CLIENT_IP_HEADER` | ✓ prod | `x-forwarded-for` behind the Vercel rewrite (see Limitations) |
| `SYNC_INTERVAL_MINUTES` | | iCal import interval, default 30, minimum 5 |
| `DISABLE_SCHEDULER` | | `1` disables the in-process scheduler |
| `RESEND_API_KEY`, `EMAIL_FROM` | | Enables email through [Resend](https://resend.com); without them emails are skipped and logged |
| `ADMIN_NOTIFY_EMAILS` | | Comma-separated host addresses for new requests and payments to verify (added to the address in Admin → Settings) |
| `ADMIN_NOTIFICATION_EMAIL` | | Older single-address form of the above; still read |
| `VAPID_PUBLIC_KEY`, `VAPID_PRIVATE_KEY`, `VAPID_SUBJECT` | prod | Web Push keys for admin notifications. Create once with `lakeviewstay-api vapid-keys`; the subject is a `mailto:` or `https:` contact. Changing the pair means every device has to turn notifications on again. Without them push is off and email still works |
| `DB_MAX_CONNECTIONS`, `PORT`, `RUST_LOG`, `LOG_FORMAT` | | Default 10, 8080, info, text (use `json` in production) |
| `ADMIN_EMAIL`, `ADMIN_PASSWORD` | | Only read by `lakeviewstay-api create-admin` |

### Frontend (`frontend/.env.local`, see `frontend/.env.example`)

| Variable | Description |
|---|---|
| `API_INTERNAL_URL` | **Server-only** URL of the Rust API (e.g. `https://lakeviewstay-api.fly.dev`). Used by server components and the `/api/*` rewrite |
| `NEXT_PUBLIC_SITE_URL` | Public site URL for canonical links, the sitemap and Open Graph |

Never commit `.env` files. `.gitignore` excludes every `.env*` file except the `.env.example` files.

## Local development

Prerequisites: Rust (stable) and Node 20+.

```bash
# 1. PostgreSQL (separate terminal; data in ./.devdb)
cd dev && npm install && npm run db

# 2. API
cd backend
cp .env.example .env    # DATABASE_URL=postgres://islamstay:islamstay@127.0.0.1:54329/islamstay_app, COOKIE_SECURE=false
cargo run -- seed       # amenities and two clearly marked PLACEHOLDER apartments (price 0 = not bookable)
ADMIN_EMAIL=you@example.com ADMIN_PASSWORD='a-long-password' cargo run -- create-admin
cargo run               # http://127.0.0.1:8080  (runs migrations, starts the scheduler)

# 3. Website
cd frontend
cp .env.example .env.local
npm install
npm run dev             # http://localhost:3000 ; admin at /admin
```

Tests:

```bash
cd backend && cargo test        # 42 tests: unit, booking concurrency, calendar sync, HTTP end-to-end (every admin route, roles, dashboard maths)
cd frontend && npm run typecheck && npm run lint && npm run build
```

`#[sqlx::test]` creates a fresh, migrated database per test from `DATABASE_URL`, so the dev Postgres must be running.

After changing API types, run `cargo run -- openapi > ../frontend/openapi.json` and then `npm run gen:api` in `frontend/`.

## Deployment

### 1. Neon (PostgreSQL)

1. Create a project and database in a region near your API (e.g. Singapore, `ap-southeast-1`).
2. Copy the **direct** connection string (not the `-pooler` host). The API keeps its own pool and uses session-level advisory locks.

### 2. API on Fly.io (recommended) or Railway

**Fly.io, from the dashboard ("Launch from GitHub"):** the repository root has a `Dockerfile` and `fly.toml` (app `lakeviewstay`, region `sin`) that build the API from `backend/`, so the launcher finds them. Keep region **Singapore (sin)**, add the secrets below in the launch form, and deploy. The website itself goes to Vercel (step 3).

**Website on Fly.io (instead of Vercel):** `frontend/Dockerfile` and `frontend/fly.toml` (app `lakeviewstay-web`, region `sin`) build a standalone Next.js server. In the Fly dashboard, launch from GitHub with **working directory `frontend`**, or run `cd frontend && fly launch --copy-config --no-deploy && fly deploy`. The API address and site URL are build arguments in `frontend/fly.toml`; change them there if your app names or domain differ. Until your domain points at the website, add `ALLOWED_ORIGINS=https://lakeviewstay-web.fly.dev` to the API's secrets so logins from that address are accepted.

**Fly.io, from the command line** (`backend/fly.toml`; region `sin`; one machine always on so the scheduler runs):

```bash
cd backend
fly launch --no-deploy --copy-config      # pick an app name; update `app` in fly.toml
fly secrets set DATABASE_URL='postgres://…neon.tech/…?sslmode=require' \
  SITE_URL='https://your-domain.com' COOKIE_SECURE=true \
  RESEND_API_KEY='…' EMAIL_FROM='Lakeview Stay <bookings@your-domain.com>' \
  VAPID_PUBLIC_KEY='…' VAPID_PRIVATE_KEY='…' VAPID_SUBJECT='mailto:you@your-domain.com'
# VAPID keys: run `cargo run -- vapid-keys` locally once and keep them
fly deploy
fly ssh console -C "lakeviewstay-api seed"                 # once
fly ssh console -C "sh -c 'ADMIN_EMAIL=you@… ADMIN_PASSWORD=… lakeviewstay-api create-admin'"
```

**Railway:** create a service from `backend/` (it uses `backend/Dockerfile` and `railway.json`), add the same variables, and keep **one replica**. If you scale out, set `DISABLE_SCHEDULER=1` on all but one replica, although the advisory lock already prevents overlapping syncs. Run the `seed` and `create-admin` commands once from the Railway shell.

Health check: `GET /healthz` returns `{"status":"ok","database":true}`.

### 3. Website on Vercel

1. Import the repository and set the **Root Directory** to `frontend`.
2. Set the environment variables `API_INTERNAL_URL=https://<your-api>.fly.dev` and `NEXT_PUBLIC_SITE_URL=https://your-domain.com`.
3. Deploy, then add your domain. Make sure `SITE_URL` on the API matches it exactly, with no trailing slash.
4. In Admin → Properties → *Calendar sync*:
   - Copy the export link into Airbnb → *Import calendar*.
   - Paste Airbnb's export link into *Import from Airbnb*.

## Completed features

- **Public site:**
  - Homepage with hero and search, featured stays, why-choose section, amenities, location map, real published reviews only, FAQ (with FAQPage JSON-LD), CTA and footer.
  - Listings with date, guest and bedroom filters, "only available", and sorting.
  - Property pages: gallery with lightbox, details, amenities, rules, map, reviews, a live availability calendar, a booking widget with a price breakdown, WhatsApp contact, `Apartment` JSON-LD, Open Graph and canonical URLs.
  - Booking-status lookup; sitemap, robots and 404 pages.
- **Guest accounts:** sign-up with email verification, sign-in, forgot and reset password, profile and password settings, a list of their bookings with full stay details, withdrawing pending requests, and auto-filled booking for signed-in guests.
- **Booking:**
  - Request flow with server-side validation and a 409 with refreshed availability on conflicts.
  - Email to guest and admin (optional).
  - Admin confirm, decline, cancel and complete, with guest emails.
  - Manual confirmed bookings, guest and notes editing, manual payments and refunds with automatic payment status.
- **Admin:**
  - Dashboard: pending, upcoming, revenue, occupancy, check-ins and check-outs, calendar health and a sync-all button.
  - Bookings search, filter and pagination.
  - Colour-coded two-month calendar (direct, pending, Airbnb, blocks) with click-to-block and block removal.
  - Property CRUD with amenities; photo upload, reorder, alt text and delete.
  - Calendar connections with sync now, pause, logs, export link and token rotation.
  - Reviews, contact settings, users and roles, audit log, change password.
  - Notifications: Web Push to phones and computers (installable admin app), host reminders, alerts page, and a 10-second live refresh with chime and banner. Emails and pushes go through a retrying outbox.
- **Platform:** OpenAPI spec, typed frontend client, Docker image, Fly and Railway configs, structured JSON logs and request IDs, graceful shutdown.

## Limitations and notes

- **iCal is not real-time.** See above. Airbnb's own import refresh interval is outside our control.
- **No payment gateway.** Guests pay by bKash/Nagad Send Money and report the TrxID; the host checks it by hand. The `payments` table has `provider` and `provider_ref` columns ready for a gateway such as SSLCommerz or the bKash API.
- **Coming in stage 2:** push notifications (PWA), an email outbox with retries, alerts, reminders and request-approval expiry. Stage 3: two-factor sign-in and the HOST / CO_HOST role names.
- **Email is optional** and needs a Resend account with a verified sending domain. Without it, nothing is sent and the API logs a warning. WhatsApp links use `wa.me`; there is no WhatsApp API integration.
- **Placeholder content.** The two seeded apartments are labelled *(placeholder)*, have price 0 (so they cannot be booked online), have no photos and are excluded from the sitemap and search indexing. Replace their name, description, location, price, rules and photos, untick *Placeholder*, and fill in Admin → Settings before launch. No property facts were invented.
- **Client IP for rate limiting** is taken from `CLIENT_IP_HEADER` (first entry). Behind the Vercel rewrite that is `x-forwarded-for`, which Vercel sets. If the header is not configured, per-IP limits are skipped (with a startup warning) rather than lumping all visitors together; per-email limits still apply. On Railway, set `CLIENT_IP_HEADER=x-forwarded-for` as a service variable. Someone calling the API host directly could spoof it, but per-email limits, the honeypot and the database constraint still apply. To close this completely, restrict the API to traffic from your frontend (e.g. a private network or a shared-secret header).
- **Photos are stored in PostgreSQL.** This is simple and transactional and suits a few dozen photos. For large galleries, move them to object storage (S3 or R2); only `property_images.url` and the upload handler would change.
- **Deployment configs are provided but were not deployed from here.** The Fly, Railway, Neon and Vercel setups have not been verified against live accounts. Everything else was built and tested locally against a real PostgreSQL (the API, the 42 backend tests, and a production `next build` smoke-tested end to end through the `/api` rewrite).
- The scheduler runs inside the API process, so the API must stay running. On Fly this is `min_machines_running = 1` with auto-stop off.
