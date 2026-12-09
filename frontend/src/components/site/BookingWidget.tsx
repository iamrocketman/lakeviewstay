"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useMemo, useRef, useState } from "react";
import { CalendarDays, CheckCircle2, Loader2, MessageCircle, UserRound } from "lucide-react";
import { api, ClientApiError, type Schemas } from "@/lib/client";
import { formatDate, isValidISODate, nightsBetween, type ISODate } from "@/lib/dates";
import { formatBDT } from "@/lib/pricing";
import { DateRangeCalendar, type Range } from "./DateRangeCalendar";
import { GuestDetailsFields } from "./GuestDetailsFields";
import { formatTime } from "@/lib/dates";

export type WidgetProperty = {
  id: string;
  slug: string;
  name: string;
  nightlyPrice: number;
  cleaningFee: number;
  minNights: number;
  maxNights: number;
  maxGuests: number;
  checkInTime: string;
  checkOutTime: string;
};

type BookingActionState =
  | { status: "idle" }
  | { status: "error"; message: string; errors?: Record<string, string>; unavailable?: Range[] }
  | { status: "success"; reference: string; checkIn: string; checkOut: string; nights: number; guests: number; total: number; deposit: number; balance: number; email: string };

function rangeIsFree(unavailable: Range[], a: ISODate, b: ISODate) {
  return !unavailable.some((r) => r.start < b && a < r.end);
}

export function BookingWidget({
  property: p,
  unavailable: initialUnavailable,
  today,
  initial,
  whatsappHref,
}: {
  property: WidgetProperty;
  unavailable: Range[];
  today: ISODate;
  initial?: { checkIn?: string; checkOut?: string; guests?: number };
  whatsappHref?: string | null;
}) {
  const [unavailable, setUnavailable] = useState(initialUnavailable);
  const validInitial =
    isValidISODate(initial?.checkIn) && isValidISODate(initial?.checkOut) && initial!.checkIn! >= today && initial!.checkOut! > initial!.checkIn! &&
    rangeIsFree(initialUnavailable, initial!.checkIn!, initial!.checkOut!);
  const [checkIn, setCheckIn] = useState<ISODate | null>(validInitial ? initial!.checkIn! : null);
  const [checkOut, setCheckOut] = useState<ISODate | null>(validInitial ? initial!.checkOut! : null);
  const [guests, setGuests] = useState(Math.min(Math.max(initial?.guests ?? 1, 1), p.maxGuests));
  const [showCal, setShowCal] = useState(!validInitial);
  const [state, setState] = useState<BookingActionState>({ status: "idle" });
  const [pending, setPending] = useState(false);
  // Signed-in guests: details filled in from their account, booking linked to it.
  const [account, setAccount] = useState<Schemas["GuestUser"] | null>(null);
  const pathname = usePathname();
  // Deposit split comes from the server's quote (the rule lives there).
  const [split, setSplit] = useState<{ key: string; deposit: number; balance: number } | null>(null);
  useEffect(() => {
    if (!checkIn || !checkOut) return;
    const key = `${checkIn}_${checkOut}`;
    let live = true;
    const t = setTimeout(() => {
      api<Schemas["QuoteDto"]>(`/api/properties/${encodeURIComponent(p.slug)}/quote?checkIn=${checkIn}&checkOut=${checkOut}`)
        .then((q) => live && setSplit({ key, deposit: q.depositAmount, balance: q.balanceAmount }))
        .catch(() => {});
    }, 250);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [checkIn, checkOut, p.slug]);
  const currentSplit = split && split.key === `${checkIn}_${checkOut}` ? split : null;
  useEffect(() => {
    let live = true;
    api<Schemas["GuestUser"]>("/api/account/me")
      .then((g) => live && setAccount(g))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);

  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (pending) return;
    const f = new FormData(e.currentTarget);
    const str = (k: string) => String(f.get(k) ?? "");
    setPending(true);
    try {
      const r = await api<Schemas["BookingCreated"]>("/api/bookings", {
        json: {
          propertyId: p.id,
          checkIn: str("checkIn"),
          checkOut: str("checkOut"),
          guests: Number(str("guests")) || 1,
          guestName: str("guestName"),
          guestEmail: str("guestEmail"),
          guestPhone: str("guestPhone"),
          guestMessage: str("guestMessage") || null,
          homeAddress: str("homeAddress"),
          emergencyName: str("emergencyName"),
          emergencyPhone: str("emergencyPhone"),
          otherAdults: f.getAll("otherAdults").map(String).filter((n) => n.trim()),
          idPhoto: str("idPhoto"),
          acceptTerms: f.get("acceptTerms") === "on",
          website: str("website") || null,
        },
      });
      setState({ status: "success", reference: r.reference, checkIn: r.checkIn, checkOut: r.checkOut, nights: r.nights, guests: r.guests, total: r.totalAmount, deposit: r.depositAmount, balance: r.balanceAmount, email: str("guestEmail") });
    } catch (err) {
      if (err instanceof ClientApiError) {
        const fresh = (err.data as { unavailable?: Range[] } | undefined)?.unavailable;
        if (err.code === "DATES_UNAVAILABLE" && fresh) {
          // Someone else got these dates: refresh the calendar and ask for new dates.
          setUnavailable(fresh);
          setCheckIn(null);
          setCheckOut(null);
          setShowCal(true);
        }
        setState({ status: "error", message: err.message, errors: err.errors, unavailable: err.code === "DATES_UNAVAILABLE" ? fresh : undefined });
      } else {
        setState({ status: "error", message: "Something went wrong. Please try again." });
      }
    } finally {
      setPending(false);
    }
  }
  const errRef = useRef<HTMLParagraphElement>(null);

  useEffect(() => {
    if (state.status === "error") errRef.current?.focus();
  }, [state]);

  const nights = checkIn && checkOut ? nightsBetween(checkIn, checkOut) : 0;
  const ruleError = useMemo(() => {
    if (!checkIn || !checkOut) return null;
    if (nights < p.minNights) return `Minimum stay is ${p.minNights} night${p.minNights > 1 ? "s" : ""}`;
    if (nights > p.maxNights) return `Maximum stay is ${p.maxNights} nights`;
    if (!rangeIsFree(unavailable, checkIn, checkOut)) return "Some of these dates are unavailable";
    return null;
  }, [checkIn, checkOut, nights, p, unavailable]);
  const bookable = p.nightlyPrice > 0;
  const subtotal = nights * p.nightlyPrice;
  const total = subtotal + (nights ? p.cleaningFee : 0);
  const fe = state.status === "error" ? state.errors ?? {} : {};

  if (state.status === "success") {
    return (
      <div className="card p-6" role="status">
        <CheckCircle2 className="size-10 text-emerald-600" aria-hidden />
        <h2 className="mt-4 text-2xl font-extrabold">Request sent</h2>
        <p className="mt-2 text-charcoal/75">
          Your booking reference is
        </p>
        <p className="mt-1 select-all rounded-xl bg-ivory px-4 py-3 text-center font-mono text-2xl font-bold tracking-wider">{state.reference}</p>
        <dl className="mt-5 space-y-2 text-sm">
          <div className="flex justify-between"><dt className="text-slate">Dates</dt><dd className="font-semibold">{formatDate(state.checkIn)} – {formatDate(state.checkOut)}</dd></div>
          <div className="flex justify-between"><dt className="text-slate">Nights · guests</dt><dd className="font-semibold">{state.nights} · {state.guests}</dd></div>
          <div className="flex justify-between"><dt className="text-slate">Estimated total</dt><dd className="font-semibold">{formatBDT(state.total)}</dd></div>
        </dl>
        <p className="mt-5 rounded-xl bg-amber-50 p-4 text-sm text-amber-900">
          <strong>Next step:</strong> we check your request. If the dates are free, we email{state.email ? ` ${state.email}` : " you"} a link to pay{" "}
          {state.balance > 0 ? `the ${formatBDT(state.deposit)} deposit (the rest at check-in)` : formatBDT(state.deposit)} by bKash or Nagad. Your dates are reserved once you pay.
        </p>
        <div className="mt-5 flex flex-col gap-2">
          {account ? (
            <Link href={`/account/bookings/${state.reference}`} className="btn btn-dark">View in my account</Link>
          ) : (
            <Link href="/booking/status" className="btn btn-dark">Check booking status</Link>
          )}
          {whatsappHref && (
            <a href={`${whatsappHref}${encodeURIComponent(` My booking reference is ${state.reference}.`)}`} target="_blank" rel="noopener noreferrer" className="btn btn-ghost">
              <MessageCircle className="size-4" /> Message us on WhatsApp
            </a>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="card p-6">
      <p className="text-2xl font-extrabold">
        {bookable ? (
          <>
            {formatBDT(p.nightlyPrice)} <span className="text-base font-normal text-slate">/ night</span>
          </>
        ) : (
          <span className="text-xl">Price on request</span>
        )}
      </p>
      {!bookable ? (
        <div className="mt-4 space-y-3 text-sm text-charcoal/75">
          <p>Online booking requests for this apartment open soon. Contact us for availability and prices.</p>
          {whatsappHref && (
            <a href={whatsappHref} target="_blank" rel="noopener noreferrer" className="btn btn-primary w-full">
              <MessageCircle className="size-4" /> Ask on WhatsApp
            </a>
          )}
        </div>
      ) : (
        <form onSubmit={submit} className="mt-5 space-y-4" noValidate>
          <input type="hidden" name="propertyId" value={p.id} />
          <input type="hidden" name="checkIn" value={checkIn ?? ""} />
          <input type="hidden" name="checkOut" value={checkOut ?? ""} />
          {/* honeypot */}
          <div className="hidden" aria-hidden>
            <label>Website<input name="website" tabIndex={-1} autoComplete="off" /></label>
          </div>

          <button
            type="button"
            onClick={() => setShowCal((v) => !v)}
            className="grid w-full grid-cols-2 overflow-hidden rounded-2xl border border-line text-left"
            aria-expanded={showCal}
          >
            <span className="border-r border-line px-4 py-3">
              <span className="label mb-0.5">Check-in</span>
              <span className="flex items-center gap-1.5 text-sm font-semibold">
                <CalendarDays className="size-4 text-brand" aria-hidden />
                {checkIn ? formatDate(checkIn, { day: "numeric", month: "short" }) : "Add date"}
              </span>
            </span>
            <span className="px-4 py-3">
              <span className="label mb-0.5">Check-out</span>
              <span className="flex items-center gap-1.5 text-sm font-semibold">
                <CalendarDays className="size-4 text-brand" aria-hidden />
                {checkOut ? formatDate(checkOut, { day: "numeric", month: "short" }) : "Add date"}
              </span>
            </span>
          </button>

          {showCal && (
            <div className="rounded-2xl border border-line p-4">
              <DateRangeCalendar
                today={today}
                unavailable={unavailable}
                checkIn={checkIn}
                checkOut={checkOut}
                minNights={p.minNights}
                maxNights={p.maxNights}
                months={1}
                onChange={(a, b) => {
                  setCheckIn(a);
                  setCheckOut(b);
                  if (a && b) setShowCal(false);
                }}
              />
            </div>
          )}
          {(fe.checkIn || fe.checkOut || ruleError) && <p className="text-sm text-brand">{fe.checkIn || fe.checkOut || ruleError}</p>}

          <div>
            <label className="label" htmlFor="bw-guests">Guests</label>
            <select id="bw-guests" name="guests" value={guests} onChange={(e) => setGuests(Number(e.target.value))} className="field" aria-invalid={!!fe.guests}>
              {Array.from({ length: p.maxGuests }, (_, i) => i + 1).map((n) => (
                <option key={n} value={n}>{n} guest{n > 1 ? "s" : ""}</option>
              ))}
            </select>
            {fe.guests && <p className="mt-1 text-sm text-brand">{fe.guests}</p>}
          </div>

          {nights > 0 && !ruleError && (
            <dl className="space-y-2 rounded-2xl bg-ivory p-4 text-sm">
              <div className="flex justify-between"><dt>{formatBDT(p.nightlyPrice)} × {nights} night{nights > 1 ? "s" : ""}</dt><dd>{formatBDT(subtotal)}</dd></div>
              {p.cleaningFee > 0 && <div className="flex justify-between"><dt>Cleaning fee</dt><dd>{formatBDT(p.cleaningFee)}</dd></div>}
              <div className="flex justify-between border-t border-line pt-2 text-base font-bold"><dt>Total</dt><dd>{formatBDT(total)}</dd></div>
              {currentSplit && (
                <p className="border-t border-line pt-2 text-xs text-charcoal/75">
                  {currentSplit.balance > 0
                    ? `After we approve: ${formatBDT(currentSplit.deposit)} deposit by bKash or Nagad, ${formatBDT(currentSplit.balance)} at check-in.`
                    : `After we approve, you pay ${formatBDT(currentSplit.deposit)} by bKash or Nagad to confirm.`}{" "}
                  Nothing to pay now.
                </p>
              )}
            </dl>
          )}

          {checkIn && checkOut && !ruleError && (
            <fieldset className="space-y-3 border-t border-line pt-4">
              <legend className="mb-2 font-display font-bold">Your details</legend>
              {account ? (
                <p className="flex items-start gap-2 rounded-xl bg-ivory p-3 text-sm">
                  <UserRound className="mt-0.5 size-4 shrink-0 text-brand" aria-hidden />
                  <span>Booking as <strong>{account.email}</strong>. This request will appear in your account.</span>
                </p>
              ) : (
                <p className="text-xs text-slate">
                  <Link href={`/account/login?next=${encodeURIComponent(pathname)}`} className="font-semibold text-brand hover:underline">Sign in</Link> to fill this in automatically and track the request in your account.
                </p>
              )}
              <div>
                <label className="label" htmlFor="bw-name">Full name</label>
                <input key={`n-${account?.id ?? ""}`} id="bw-name" name="guestName" required autoComplete="name" defaultValue={account?.name ?? ""} className="field" aria-invalid={!!fe.guestName} />
                {fe.guestName && <p className="mt-1 text-sm text-brand">{fe.guestName}</p>}
              </div>
              {account ? (
                <input type="hidden" name="guestEmail" value={account.email} />
              ) : (
                <div>
                  <label className="label" htmlFor="bw-email">Email</label>
                  <input id="bw-email" name="guestEmail" type="email" required autoComplete="email" className="field" aria-invalid={!!fe.guestEmail} />
                  {fe.guestEmail && <p className="mt-1 text-sm text-brand">{fe.guestEmail}</p>}
                </div>
              )}
              <div>
                <label className="label" htmlFor="bw-phone">Phone / WhatsApp</label>
                <input key={`p-${account?.id ?? ""}`} id="bw-phone" name="guestPhone" type="tel" required autoComplete="tel" placeholder="+8801XXXXXXXXX" defaultValue={account?.phone ?? ""} className="field" aria-invalid={!!fe.guestPhone} />
                {fe.guestPhone && <p className="mt-1 text-sm text-brand">{fe.guestPhone}</p>}
              </div>
              <div>
                <label className="label" htmlFor="bw-msg">Message (optional)</label>
                <textarea id="bw-msg" name="guestMessage" rows={3} maxLength={2000} className="field" placeholder="Arrival time, special requests…" />
              </div>
            </fieldset>
          )}
          {checkIn && checkOut && !ruleError && <GuestDetailsFields guests={guests} errors={fe} />}

          {state.status === "error" && (
            <p ref={errRef} tabIndex={-1} role="alert" className="rounded-xl bg-brand-soft p-3 text-sm font-medium text-brand-dark">
              {state.message}
            </p>
          )}

          <button type="submit" className="btn btn-primary w-full py-3.5 text-base" disabled={pending || !checkIn || !checkOut || !!ruleError}>
            {pending ? <><Loader2 className="size-4 animate-spin" /> Checking availability…</> : checkIn && checkOut ? "Request to book" : "Select dates"}
          </button>
          <p className="text-center text-xs text-slate">
            You won&apos;t be charged now. Check-in from {formatTime(p.checkInTime)} · check-out by {formatTime(p.checkOutTime)}.
          </p>
        </form>
      )}
    </div>
  );
}

