import Link from "next/link";
import { CalendarDays, ShieldCheck } from "lucide-react";
import { ApiError, apiGet, type Schemas } from "@/lib/api";
import { BOOKING_STATUS, DEFAULT_STATUS } from "@/lib/booking-status";
import { formatDate } from "@/lib/dates";
import { formatBDT } from "@/lib/pricing";
import { PayForm } from "./PayForm";

export const dynamic = "force-dynamic";
// The link carries a secret: never send it to other sites as a referrer, never index it.
export const metadata = { title: "Pay for your booking", referrer: "no-referrer", robots: { index: false, follow: false } };

type PayInfo = Schemas["PayInfo"];

export default async function PayPage({ params, searchParams }: PageProps<"/pay/[reference]">) {
  const { reference } = await params;
  const sp = await searchParams;
  const t = typeof sp.t === "string" ? sp.t.slice(0, 200) : "";
  let info: PayInfo | null = null;
  try {
    // The secret goes to the API in a header (never in the API URL), with the guest cookie as the other way in.
    info = await apiGet<PayInfo>(`/api/pay/${encodeURIComponent(reference)}`, { guest: true, headers: t ? { "x-pay-token": t } : {} });
  } catch (e) {
    if (!(e instanceof ApiError && (e.status === 404 || e.status === 429))) throw e;
  }

  if (!info) {
    return (
      <div className="container-page max-w-xl py-14">
        <h1 className="text-3xl font-extrabold">Payment link not valid</h1>
        <p className="mt-3 text-charcoal/75">
          This link has expired or was replaced by a newer one. Please use the latest payment email we sent, or sign in to your account and open the booking.
        </p>
        <div className="mt-6 flex flex-wrap gap-3">
          <Link href="/account" className="btn btn-primary">My account</Link>
          <Link href="/booking/status" className="btn btn-ghost">Check booking status</Link>
        </div>
      </div>
    );
  }

  const s = BOOKING_STATUS[info.status] ?? DEFAULT_STATUS;
  return (
    <div className="container-page max-w-xl py-10 md:py-14">
      <p className="text-sm font-semibold text-brand">Booking {info.reference}</p>
      <h1 className="mt-1 text-3xl font-extrabold">
        {info.status === "AWAITING_PAYMENT" ? "Pay to confirm your stay" : s.label}
      </h1>

      <div className="card mt-6 p-5">
        <p className="font-bold">{info.propertyName}</p>
        <p className="mt-1 flex items-center gap-2 text-sm text-charcoal/75">
          <CalendarDays className="size-4 text-brand" aria-hidden />
          {formatDate(info.checkIn)} – {formatDate(info.checkOut)} · {info.nights} night{info.nights > 1 ? "s" : ""} · {info.guests} guest{info.guests > 1 ? "s" : ""}
        </p>
        <dl className="mt-4 space-y-1.5 border-t border-line pt-3 text-sm">
          {info.discountAmount > 0 && (
            <>
              <div className="flex justify-between"><dt className="text-slate">Price</dt><dd className="text-slate line-through">{formatBDT(info.originalAmount)}</dd></div>
              <div className="flex justify-between text-emerald-700"><dt>Coupon {info.couponCode}</dt><dd className="font-semibold">− {formatBDT(info.discountAmount)}</dd></div>
            </>
          )}
          <div className="flex justify-between"><dt className="text-slate">Total</dt><dd className="font-semibold">{formatBDT(info.totalAmount)}</dd></div>
          {info.balanceAmount > 0 ? (
            <>
              <div className="flex justify-between"><dt className="text-slate">{info.status === "AWAITING_PAYMENT" ? "Deposit now (20%)" : "Deposit (20%)"}</dt><dd className="font-semibold">{formatBDT(info.depositAmount)}</dd></div>
              <div className="flex justify-between"><dt className="text-slate">Balance at check-in</dt><dd className="font-semibold">{formatBDT(info.balanceAmount)}</dd></div>
            </>
          ) : (
            <div className="flex justify-between"><dt className="text-slate">Pay now</dt><dd className="font-semibold">{formatBDT(info.depositAmount)}</dd></div>
          )}
        </dl>
      </div>

      {info.status === "AWAITING_PAYMENT" ? (
        <PayForm info={info} token={t} />
      ) : info.status === "PAYMENT_SUBMITTED" ? (
        <p className={`mt-6 rounded-2xl p-4 text-sm ${s.cls}`}>
          {s.text} {info.submittedTrxId ? `Transaction ID: ${info.submittedTrxId}.` : ""}
        </p>
      ) : (
        <p className={`mt-6 rounded-2xl p-4 text-sm ${s.cls}`}>{s.text}</p>
      )}

      <p className="mt-8 flex items-start gap-2 text-xs text-slate">
        <ShieldCheck className="mt-0.5 size-4 shrink-0" aria-hidden />
        We never ask for your bKash or Nagad PIN. Only send money to the numbers shown on this page.
      </p>
    </div>
  );
}
