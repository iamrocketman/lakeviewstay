import Link from "next/link";
import { CalendarDays, ChevronRight, Settings, Users } from "lucide-react";
import { PropertyPhoto } from "@/components/site/PropertyPhoto";
import { guestGet, type Guest } from "@/lib/account";
import type { Schemas } from "@/lib/api";
import { ACTIVE_STATUSES, BOOKING_STATUS, DEFAULT_STATUS } from "@/lib/booking-status";
import { formatDate, todayIn } from "@/lib/dates";
import { formatBDT } from "@/lib/pricing";

export const dynamic = "force-dynamic";
export const metadata = { title: "My account" };

type Summary = Schemas["GuestBookingSummary"];

function BookingRow({ b }: { b: Summary }) {
  const s = BOOKING_STATUS[b.status] ?? DEFAULT_STATUS;
  return (
    <li>
      <Link href={`/account/bookings/${b.reference}`} className="card group flex items-stretch gap-4 overflow-hidden p-0 transition-shadow hover:shadow-float">
        <div className="relative w-28 shrink-0 sm:w-40">
          <PropertyPhoto src={b.coverImageUrl ?? undefined} alt={b.propertyName} sizes="160px" />
        </div>
        <div className="flex min-w-0 flex-1 flex-col justify-center gap-1.5 py-4 pr-2">
          <div className="flex flex-wrap items-center gap-2">
            <span className={`badge ${s.cls}`}>{s.label}</span>
            <span className="text-xs text-slate">{b.reference}</span>
          </div>
          <p className="truncate font-display text-lg font-bold">{b.propertyName}</p>
          <p className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-charcoal/75">
            <span className="flex items-center gap-1.5"><CalendarDays className="size-4 text-brand" aria-hidden />{formatDate(b.checkIn)} – {formatDate(b.checkOut)}</span>
            <span className="flex items-center gap-1.5"><Users className="size-4 text-brand" aria-hidden />{b.nights} night{b.nights > 1 ? "s" : ""} · {b.guests} guest{b.guests > 1 ? "s" : ""}</span>
          </p>
          <p className="text-sm font-semibold">{b.totalAmount > 0 ? formatBDT(b.totalAmount) : "Price on request"}</p>
        </div>
        <ChevronRight className="mr-4 size-5 self-center text-slate transition-transform group-hover:translate-x-0.5" aria-hidden />
      </Link>
    </li>
  );
}

export default async function AccountPage() {
  const [me, bookings] = await Promise.all([guestGet<Guest>("/api/account/me"), guestGet<Summary[]>("/api/account/bookings")]);
  const today = todayIn();
  const upcoming = bookings.filter((b) => b.checkOut >= today && ACTIVE_STATUSES.includes(b.status));
  const past = bookings.filter((b) => !upcoming.includes(b)).reverse();

  return (
    <div className="container-page max-w-4xl py-12 md:py-16">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <p className="eyebrow">My account</p>
          <h1 className="mt-2 text-3xl font-extrabold md:text-4xl">Hello, {me.name.split(" ")[0]}</h1>
          <p className="mt-2 text-charcoal/70">{me.email}</p>
        </div>
        <Link href="/account/settings" className="btn btn-ghost btn-sm"><Settings className="size-4" /> Account settings</Link>
      </div>

      <section className="mt-10" aria-labelledby="up-h">
        <h2 id="up-h" className="text-2xl font-bold">Upcoming stays</h2>
        {upcoming.length ? (
          <ul className="mt-4 space-y-4">{upcoming.map((b) => <BookingRow key={b.reference} b={b} />)}</ul>
        ) : (
          <div className="card mt-4 p-6 text-charcoal/75">
            <p>You have no upcoming stays.</p>
            <Link href="/properties" className="btn btn-primary btn-sm mt-4">Browse apartments</Link>
          </div>
        )}
      </section>

      {past.length > 0 && (
        <section className="mt-12" aria-labelledby="past-h">
          <h2 id="past-h" className="text-2xl font-bold">Past and cancelled</h2>
          <ul className="mt-4 space-y-4">{past.map((b) => <BookingRow key={b.reference} b={b} />)}</ul>
        </section>
      )}

      <p className="mt-12 text-sm text-slate">
        Bookings you make while signed in, and any made earlier with {me.email}, show up here.
      </p>
    </div>
  );
}
