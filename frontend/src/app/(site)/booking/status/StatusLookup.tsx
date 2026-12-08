"use client";

import Link from "next/link";
import { useState } from "react";
import { Loader2, Search } from "lucide-react";
import { api, ClientApiError, type Schemas } from "@/lib/client";
import { formatDate } from "@/lib/dates";
import { formatBDT } from "@/lib/pricing";

type Status = Schemas["BookingStatusDto"];

const STATUS: Record<string, { label: string; cls: string; text: string }> = {
  PENDING: { label: "Pending", cls: "bg-amber-100 text-amber-900", text: "We have your request and will contact you to confirm. Your dates are not reserved until confirmed." },
  CONFIRMED: { label: "Confirmed", cls: "bg-emerald-100 text-emerald-900", text: "Your stay is confirmed. We'll share arrival details before check-in." },
  CANCELLED: { label: "Cancelled", cls: "bg-brand-soft text-brand-dark", text: "This booking was cancelled. Contact us if you have questions." },
  COMPLETED: { label: "Completed", cls: "bg-ivory-deep text-charcoal", text: "Thank you for staying with us!" },
};
const PAYMENT: Record<string, string> = { UNPAID: "Not paid yet", PARTIALLY_PAID: "Partially paid", PAID: "Paid", REFUNDED: "Refunded" };

export function StatusLookup() {
  const [result, setResult] = useState<Status | null>(null);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);

  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    setPending(true);
    setError("");
    setResult(null);
    try {
      setResult(await api<Status>("/api/bookings/lookup", { json: { reference: String(f.get("reference") ?? "").trim(), email: String(f.get("email") ?? "").trim() } }));
    } catch (err) {
      setError(err instanceof ClientApiError && err.status === 404 ? "We couldn't find a booking with that reference and email." : err instanceof Error ? err.message : "Something went wrong.");
    } finally {
      setPending(false);
    }
  }

  const s = result ? STATUS[result.status] ?? STATUS.PENDING : null;
  return (
    <>
      <form onSubmit={submit} className="card mt-8 space-y-4 p-6">
        <div>
          <label className="label" htmlFor="ref">Booking reference</label>
          <input id="ref" name="reference" required maxLength={20} autoComplete="off" placeholder="IS-XXXXXXXX" className="field font-mono uppercase" />
        </div>
        <div>
          <label className="label" htmlFor="em">Email</label>
          <input id="em" name="email" type="email" required autoComplete="email" className="field" />
        </div>
        {error && <p role="alert" className="rounded-xl bg-brand-soft p-3 text-sm text-brand-dark">{error}</p>}
        <button className="btn btn-primary w-full" disabled={pending}>
          {pending ? <Loader2 className="size-4 animate-spin" /> : <Search className="size-4" />} Look up booking
        </button>
      </form>

      {result && s && (
        <section className="card mt-6 p-6" aria-live="polite">
          <div className="flex items-center justify-between gap-3">
            <p className="font-mono text-lg font-bold">{result.reference}</p>
            <span className={`badge ${s.cls}`}>{s.label}</span>
          </div>
          <p className="mt-3 text-sm text-charcoal/75">{s.text}</p>
          <dl className="mt-5 space-y-2 border-t border-line pt-4 text-sm">
            <div className="flex justify-between"><dt className="text-slate">Apartment</dt><dd><Link className="font-semibold hover:text-brand" href={`/properties/${result.propertySlug}`}>{result.propertyName}</Link></dd></div>
            <div className="flex justify-between"><dt className="text-slate">Dates</dt><dd className="font-semibold">{formatDate(result.checkIn)} – {formatDate(result.checkOut)}</dd></div>
            <div className="flex justify-between"><dt className="text-slate">Nights · guests</dt><dd className="font-semibold">{result.nights} · {result.guests}</dd></div>
            <div className="flex justify-between"><dt className="text-slate">Total</dt><dd className="font-semibold">{formatBDT(result.totalAmount)}</dd></div>
            <div className="flex justify-between"><dt className="text-slate">Payment</dt><dd className="font-semibold">{PAYMENT[result.paymentStatus] ?? result.paymentStatus}</dd></div>
          </dl>
        </section>
      )}
    </>
  );
}
