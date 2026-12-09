import Link from "next/link";
import { notFound } from "next/navigation";
import { CalendarDays, ChevronLeft, Clock, CreditCard, Info, MapPin, MessageCircle, Phone, Users } from "lucide-react";
import { CancelRequestButton } from "@/components/account/AccountActions";
import { PropertyPhoto } from "@/components/site/PropertyPhoto";
import { guestGet } from "@/lib/account";
import { ApiError, type Schemas } from "@/lib/api";
import { ACTIVE_STATUSES, BOOKING_STATUS, DEFAULT_STATUS, PAYMENT_STATUS } from "@/lib/booking-status";
import { formatDate, formatDateTime, formatTime, todayIn } from "@/lib/dates";
import { formatBDT } from "@/lib/pricing";
import { getSettings, whatsappLink } from "@/lib/settings";

export const dynamic = "force-dynamic";
export const metadata = { title: "Booking details" };

type Detail = Schemas["GuestBookingDetail"];

export default async function AccountBookingPage({ params }: PageProps<"/account/bookings/[reference]">) {
  const { reference } = await params;
  let b: Detail;
  try {
    b = await guestGet<Detail>(`/api/account/bookings/${encodeURIComponent(reference)}`, `/account/bookings/${reference}`);
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) notFound();
    throw e;
  }
  const settings = await getSettings();
  const s = BOOKING_STATUS[b.status] ?? DEFAULT_STATUS;
  const active = ACTIVE_STATUSES.includes(b.status);
  const canPay = b.status === "AWAITING_PAYMENT" && !!b.paymentExpiresAt;
  const today = todayIn();
  const daysToGo = Math.round((Date.parse(b.checkIn) - Date.parse(today)) / 86_400_000);
  const wa = whatsappLink(settings.whatsapp, `Hello Lakeview Stay, this is about my booking ${b.reference}.`);
  const hasPin = b.latitude != null && b.longitude != null;
  const mapsUrl = hasPin ? `https://www.google.com/maps/search/?api=1&query=${b.latitude},${b.longitude}` : null;

  return (
    <div className="container-page max-w-5xl py-12 md:py-16">
      <Link href="/account" className="inline-flex items-center gap-1 text-sm text-slate hover:text-charcoal">
        <ChevronLeft className="size-4" aria-hidden /> My account
      </Link>

      <div className="mt-3 flex flex-wrap items-center gap-3">
        <h1 className="text-3xl font-extrabold md:text-4xl">{b.propertyName}</h1>
        <span className={`badge ${s.cls}`}>{s.label}</span>
      </div>
      <p className="mt-2 text-sm text-slate">Reference <span className="font-semibold text-charcoal">{b.reference}</span> · requested {formatDate(b.createdAt.slice(0, 10))}</p>

      <div className="mt-8 grid gap-8 lg:grid-cols-[1.6fr_1fr]">
        <div className="space-y-8">
          <div className="relative aspect-[16/9] overflow-hidden rounded-[1.5rem] border border-line">
            <PropertyPhoto src={b.coverImageUrl ?? undefined} alt={b.propertyName} sizes="(min-width:1024px) 640px, 100vw" priority />
          </div>

          <p className={`rounded-2xl p-4 text-sm ${s.cls}`}>
            {s.text}
            {(b.status === "CANCELLED" || b.status === "REJECTED") && b.cancelReason ? ` Reason: ${b.cancelReason}.` : ""}
            {active && daysToGo > 0 ? ` Check-in is in ${daysToGo} day${daysToGo > 1 ? "s" : ""}.` : ""}
            {active && daysToGo === 0 ? " Check-in is today." : ""}
          </p>
          {canPay && (
            <div className="card flex flex-col gap-3 border-brand/30 p-5 sm:flex-row sm:items-center sm:justify-between">
              <div>
                <p className="font-bold">Pay {formatBDT(b.depositAmount)} to confirm</p>
                <p className="text-sm text-charcoal/70">Dates held until {formatDateTime(new Date(b.paymentExpiresAt!))}.</p>
              </div>
              <Link href={`/pay/${b.reference}`} className="btn btn-primary"><CreditCard className="size-4" /> Pay now</Link>
            </div>
          )}

          <section aria-labelledby="stay-h">
            <h2 id="stay-h" className="text-2xl font-bold">Your stay</h2>
            <div className="mt-4 grid gap-4 sm:grid-cols-2">
              <div className="card p-5">
                <p className="label flex items-center gap-1.5"><CalendarDays className="size-4 text-brand" aria-hidden /> Check-in</p>
                <p className="font-display text-xl font-bold">{formatDate(b.checkIn, { weekday: "short", day: "numeric", month: "short", year: "numeric" })}</p>
                <p className="text-sm text-charcoal/70">from {formatTime(b.checkInTime)}</p>
              </div>
              <div className="card p-5">
                <p className="label flex items-center gap-1.5"><CalendarDays className="size-4 text-brand" aria-hidden /> Check-out</p>
                <p className="font-display text-xl font-bold">{formatDate(b.checkOut, { weekday: "short", day: "numeric", month: "short", year: "numeric" })}</p>
                <p className="text-sm text-charcoal/70">by {formatTime(b.checkOutTime)}</p>
              </div>
            </div>
            <p className="mt-4 flex items-center gap-2 text-sm text-charcoal/80">
              <Users className="size-4 text-brand" aria-hidden /> {b.nights} night{b.nights > 1 ? "s" : ""} · {b.guests} guest{b.guests > 1 ? "s" : ""} · booked for {b.guestName}
            </p>
            {b.guestMessage && <p className="mt-2 text-sm text-charcoal/70">Your message: “{b.guestMessage}”</p>}
          </section>

          <section aria-labelledby="where-h">
            <h2 id="where-h" className="text-2xl font-bold">Where you&apos;re staying</h2>
            <p className="mt-3 flex items-start gap-2 text-charcoal/85">
              <MapPin className="mt-0.5 size-5 shrink-0 text-brand" aria-hidden />
              <span>
                {b.address ? <span className="font-semibold">{b.address}</span> : null}
                {b.address && b.location !== b.address ? <br /> : null}
                {b.location !== b.address ? b.location : null}
                {b.addressAfterConfirmation && <span className="block text-sm text-slate">The exact address is shown here once your booking is confirmed.</span>}
              </span>
            </p>
            {mapsUrl && <a href={mapsUrl} target="_blank" rel="noopener noreferrer" className="btn btn-ghost btn-sm mt-3">Open in Google Maps</a>}
            {hasPin && (
              <div className="mt-4 overflow-hidden rounded-[1.5rem] border border-line">
                <iframe title={`Map showing ${b.propertyName}`} src={`https://www.google.com/maps?q=${b.latitude},${b.longitude}&z=16&output=embed`} className="h-[300px] w-full" loading="lazy" referrerPolicy="no-referrer-when-downgrade" />
              </div>
            )}
          </section>

          {b.houseRules.length > 0 && (
            <section aria-labelledby="rules-h">
              <h2 id="rules-h" className="flex items-center gap-2 text-2xl font-bold"><Info className="size-5 text-brand" aria-hidden /> House rules</h2>
              <ul className="mt-3 list-disc space-y-1 pl-5 text-charcoal/80">{b.houseRules.map((r, i) => <li key={i}>{r}</li>)}</ul>
            </section>
          )}
        </div>

        <aside className="space-y-4 lg:sticky lg:top-24 lg:self-start">
          <div className="card p-6">
            <h2 className="text-lg font-bold">Price</h2>
            {b.totalAmount > 0 ? (
              <dl className="mt-4 space-y-2 text-sm">
                <div className="flex justify-between"><dt>{formatBDT(b.nightlyRate)} × {b.nights} night{b.nights > 1 ? "s" : ""}</dt><dd>{formatBDT(b.subtotal)}</dd></div>
                {b.cleaningFee > 0 && <div className="flex justify-between"><dt>Cleaning fee</dt><dd>{formatBDT(b.cleaningFee)}</dd></div>}
                <div className="flex justify-between border-t border-line pt-2 text-base font-bold"><dt>Total</dt><dd>{formatBDT(b.totalAmount)}</dd></div>
                {b.balanceAmount > 0 && (
                  <>
                    <div className="flex justify-between text-charcoal/80"><dt>Deposit (20%, after approval)</dt><dd>{formatBDT(b.depositAmount)}</dd></div>
                    <div className="flex justify-between text-charcoal/80"><dt>Balance at check-in</dt><dd>{formatBDT(b.balanceAmount)}</dd></div>
                  </>
                )}
                {b.amountPaid > 0 && <div className="flex justify-between font-semibold text-emerald-800"><dt>Paid so far</dt><dd>{formatBDT(b.amountPaid)}</dd></div>}
              </dl>
            ) : (
              <p className="mt-2 text-sm text-charcoal/70">We&apos;ll confirm the price with you.</p>
            )}
            <p className="mt-4 flex justify-between text-sm"><span className="text-slate">Payment</span><span className="font-semibold">{PAYMENT_STATUS[b.paymentStatus] ?? b.paymentStatus}</span></p>
          </div>

          <div className="card space-y-3 p-6">
            <h2 className="flex items-center gap-2 text-lg font-bold"><Clock className="size-5 text-brand" aria-hidden /> Need anything?</h2>
            <p className="text-sm text-charcoal/70">Questions, late arrival or changes to your dates: get in touch and mention {b.reference}.</p>
            {wa && <a href={wa} target="_blank" rel="noopener noreferrer" className="btn btn-primary w-full"><MessageCircle className="size-4" /> WhatsApp us</a>}
            {settings.phone && <a href={`tel:${settings.phone.replace(/\s/g, "")}`} className="btn btn-ghost w-full"><Phone className="size-4" /> {settings.phone}</a>}
            {(b.status === "PENDING_APPROVAL" || b.status === "AWAITING_PAYMENT") && <CancelRequestButton reference={b.reference} />}
          </div>

          <Link href={`/properties/${b.propertySlug}`} className="block text-center text-sm font-semibold text-brand hover:underline">View the apartment</Link>
        </aside>
      </div>
    </div>
  );
}
