/**
 * Date-only helpers.
 *
 * Stay dates are calendar dates in the property's timezone (Asia/Dhaka), carried around
 * as ISO "YYYY-MM-DD" strings. In the database they are PostgreSQL DATE columns, which
 * Prisma exposes as JS Date objects at 00:00 UTC. We ONLY convert between the two with
 * the helpers below, never with local-time formatting, so there are no off-by-one bugs
 * regardless of the server's or browser's timezone.
 *
 * Ranges are half-open: [checkIn, checkOut). The checkout day is not occupied.
 */

export type ISODate = string; // "YYYY-MM-DD"

const ISO_RE = /^(\d{4})-(\d{2})-(\d{2})$/;
const DAY_MS = 86_400_000;

export const PROPERTY_TZ = "Asia/Dhaka";

export function isValidISODate(s: unknown): s is ISODate {
  if (typeof s !== "string") return false;
  const m = ISO_RE.exec(s);
  if (!m) return false;
  const d = new Date(Date.UTC(+m[1], +m[2] - 1, +m[3]));
  return d.getUTCFullYear() === +m[1] && d.getUTCMonth() === +m[2] - 1 && d.getUTCDate() === +m[3];
}

/** "YYYY-MM-DD" -> Date at 00:00 UTC (the representation Prisma uses for @db.Date). */
export function toDbDate(s: ISODate): Date {
  if (!isValidISODate(s)) throw new Error(`Invalid date: ${s}`);
  return new Date(`${s}T00:00:00.000Z`);
}

/** Date from a @db.Date column -> "YYYY-MM-DD". */
export function fromDbDate(d: Date): ISODate {
  return d.toISOString().slice(0, 10);
}

export function addDays(s: ISODate, n: number): ISODate {
  return fromDbDate(new Date(toDbDate(s).getTime() + n * DAY_MS));
}

/** Number of nights between check-in and check-out (checkOut - checkIn in days). */
export function nightsBetween(checkIn: ISODate, checkOut: ISODate): number {
  return Math.round((toDbDate(checkOut).getTime() - toDbDate(checkIn).getTime()) / DAY_MS);
}

/** Today's calendar date in the given timezone (default Asia/Dhaka). */
export function todayIn(tz: string = PROPERTY_TZ, now: Date = new Date()): ISODate {
  // en-CA formats as YYYY-MM-DD
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: tz,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(now);
}

/** Half-open range overlap: [aStart, aEnd) ∩ [bStart, bEnd) ≠ ∅ */
export function rangesOverlap(aStart: ISODate, aEnd: ISODate, bStart: ISODate, bEnd: ISODate): boolean {
  return aStart < bEnd && bStart < aEnd;
}

/** Every night (date) inside [start, end). */
export function eachNight(start: ISODate, end: ISODate): ISODate[] {
  const out: ISODate[] = [];
  for (let d = start; d < end; d = addDays(d, 1)) out.push(d);
  return out;
}

export function compareISO(a: ISODate, b: ISODate): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

export function startOfMonth(s: ISODate): ISODate {
  return `${s.slice(0, 7)}-01`;
}

export function addMonths(s: ISODate, n: number): ISODate {
  const d = toDbDate(startOfMonth(s));
  d.setUTCMonth(d.getUTCMonth() + n);
  return fromDbDate(d);
}

export function daysInMonth(s: ISODate): number {
  return nightsBetween(startOfMonth(s), addMonths(s, 1));
}

const fmtCache = new Map<string, Intl.DateTimeFormat>();
/** Human formatting of a date-only value; formatted in UTC so the day never shifts. */
export function formatDate(s: ISODate | Date, opts: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", year: "numeric" }): string {
  const iso = typeof s === "string" ? s : fromDbDate(s);
  const key = JSON.stringify(opts);
  let f = fmtCache.get(key);
  if (!f) {
    f = new Intl.DateTimeFormat("en-GB", { ...opts, timeZone: "UTC" });
    fmtCache.set(key, f);
  }
  return f.format(toDbDate(iso));
}

export function formatDateTime(d: Date, tz: string = PROPERTY_TZ): string {
  return new Intl.DateTimeFormat("en-GB", {
    timeZone: tz,
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  }).format(d);
}

/** "13:00" → "1:00 PM" (shown to guests; stored as 24-hour). */
export function formatTime(hhmm: string): string {
  const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm ?? "");
  if (!m) return hhmm;
  const h = Number(m[1]);
  return `${h % 12 || 12}:${m[2]} ${h < 12 ? "AM" : "PM"}`;
}
