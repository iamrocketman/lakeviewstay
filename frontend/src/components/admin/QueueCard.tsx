"use client";

import Link from "next/link";
import { AlertTriangle, CalendarDays, Clock, Phone, ShieldCheck, Users } from "lucide-react";
import { fmtDate, fmtDateTime, formatBDT, StatusBadge } from "@/components/admin/kit";
import { FlowActions } from "@/components/admin/FlowActions";
import type { Schemas } from "@/lib/client";

type Item = Schemas["QueueItem"];

function ago(iso: string) {
  const m = Math.round((Date.now() - Date.parse(iso)) / 60_000);
  if (m < 1) return "just now";
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  return h < 48 ? `${h} h ago` : `${Math.round(h / 24)} days ago`;
}

function left(iso: string | null | undefined) {
  if (!iso) return null;
  const m = Math.round((Date.parse(iso) - Date.now()) / 60_000);
  if (m <= 0) return "expired";
  return m < 60 ? `${m} min left` : `${Math.floor(m / 60)} h ${m % 60} min left`;
}

/** One booking in a work queue: the facts needed to decide, and the buttons to do it. Mobile first. */
export function QueueCard({ it, onChanged }: { it: Item; onChanged: () => void }) {
  const paid = it.amountPaid;
  return (
    <article className="min-w-0 rounded-xl border bg-card p-4 shadow-sm">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <Link href={`/admin/bookings/${it.id}`} className="block truncate text-base font-bold hover:text-primary">{it.guestName}</Link>
          <p className="truncate text-xs text-muted-foreground">{it.reference} · {it.propertyName}</p>
        </div>
        <StatusBadge s={it.status} className="shrink-0" />
      </div>

      <dl className="mt-3 grid grid-cols-2 gap-x-3 gap-y-1.5 text-sm">
        <div className="col-span-2 flex items-center gap-1.5"><CalendarDays className="size-4 text-muted-foreground" />{fmtDate(it.checkIn, { day: "numeric", month: "short" })} – {fmtDate(it.checkOut)} · {it.nights} night{it.nights > 1 ? "s" : ""}</div>
        <div className="flex items-center gap-1.5"><Users className="size-4 text-muted-foreground" />{it.guests} guest{it.guests > 1 ? "s" : ""}</div>
        <a href={`tel:${it.guestPhone.replace(/\s/g, "")}`} className="flex items-center gap-1.5 truncate hover:text-primary"><Phone className="size-4 text-muted-foreground" />{it.guestPhone}</a>
        {it.couponCode && (
          <><div className="text-emerald-700">Coupon {it.couponCode}</div><div className="text-right font-semibold text-emerald-700">− {formatBDT(it.discountAmount)}</div></>
        )}
        <div className="text-muted-foreground">Total</div><div className="text-right font-semibold">{formatBDT(it.totalAmount)}</div>
        {it.status !== "CONFIRMED" ? (
          <><div className="text-muted-foreground">{it.balanceAmount > 0 ? "Deposit (20%)" : "Pay in full"}</div><div className="text-right font-semibold">{formatBDT(it.depositAmount)}</div></>
        ) : (
          <><div className="text-muted-foreground">Paid / due</div><div className="text-right font-semibold">{formatBDT(paid)} / <span className="text-primary">{formatBDT(it.totalAmount - paid)}</span></div></>
        )}
      </dl>

      {it.payment && (
        <div className="mt-3 rounded-lg bg-sky-50 p-3 text-sm text-sky-950">
          <p className="font-semibold">{it.payment.method === "NAGAD" ? "Nagad" : "bKash"} · {formatBDT(it.payment.amount)}</p>
          <p>TrxID <span className="select-all font-mono font-bold">{it.payment.trxId}</span></p>
          <p>From {it.payment.senderNumber} · {ago(it.payment.createdAt)}</p>
        </div>
      )}

      {it.status === "PENDING_APPROVAL" && (
        <p className={`mt-3 flex items-start gap-1.5 rounded-lg p-2.5 text-sm ${it.availability === "clash" ? "bg-accent font-medium text-accent-foreground" : "bg-emerald-50 text-emerald-900"}`}>
          {it.availability === "clash" ? <AlertTriangle className="mt-0.5 size-4 shrink-0" /> : <ShieldCheck className="mt-0.5 size-4 shrink-0" />}
          <span>
            {it.availability === "clash" ? `Dates clash with ${it.clashes.join("; ")}` : "Dates are free"}
            <span className="block text-xs opacity-80">
              {it.calendarProblem
                ? "Airbnb calendar has a sync problem: Approve checks it again first."
                : it.calendarCheckedAt
                  ? `Airbnb checked ${ago(it.calendarCheckedAt)}; checked again when you approve.`
                  : "No Airbnb calendar linked."}
            </span>
          </span>
        </p>
      )}

      <p className="mt-3 flex items-center gap-1.5 text-xs text-muted-foreground">
        <Clock className="size-3.5" />
        {it.status === "AWAITING_PAYMENT" ? `Payment due: ${left(it.paymentExpiresAt)} (${fmtDateTime(it.paymentExpiresAt)})` : `Requested ${ago(it.createdAt)}`}
      </p>

      <div className="mt-3">
        <FlowActions b={it} onChanged={onChanged} />
      </div>
    </article>
  );
}

export function QueueList({ items, empty, onChanged }: { items: Item[]; empty: string; onChanged: () => void }) {
  if (items.length === 0) return <p className="rounded-xl border border-dashed p-8 text-center text-sm text-muted-foreground">{empty}</p>;
  return (
    <div className="grid grid-cols-1 gap-4 md:grid-cols-2 2xl:grid-cols-3">
      {items.map((it) => <QueueCard key={it.id} it={it} onChanged={onChanged} />)}
    </div>
  );
}
