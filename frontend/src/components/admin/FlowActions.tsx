"use client";

import Link from "next/link";
import { useState } from "react";
import { Ban, Banknote, Check, CircleCheckBig, Loader2, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, ClientApiError } from "@/lib/client";
import { formatBDT } from "@/lib/pricing";
import { PayLinkBox, rememberPayLink } from "./PayLinkBox";

/** The fields the actions need; both queue items and full bookings have them. */
export type FlowBooking = {
  id: string;
  reference: string;
  status: string;
  depositAmount: number;
  balanceAmount: number;
  totalAmount: number;
  amountPaid?: number;
  guestName?: string;
  guestPhone?: string;
};

type Kind = "approve" | "reject" | "verify-payment" | "reject-payment" | "balance-received" | "confirm" | "cancel" | "complete";

const DONE: Record<Kind, string> = {
  approve: "Approved. The dates are held for 6 hours and the guest has been emailed a payment link (you can also send it by WhatsApp).",
  reject: "Request rejected. The guest has been told.",
  "verify-payment": "Payment verified. The booking is confirmed and the guest has been emailed.",
  "reject-payment": "Marked as not received. The guest has a new link and 6 more hours.",
  "balance-received": "Balance recorded. The booking is fully paid.",
  confirm: "Confirmed without online payment.",
  cancel: "Booking cancelled. The dates are free again.",
  complete: "Marked as completed.",
};

function explain(e: unknown): React.ReactNode {
  if (!(e instanceof ClientApiError)) return "Something went wrong. Please try again.";
  if (e.code === "ALREADY_HANDLED") {
    const now = (e.data as { status?: string } | null)?.status;
    return `Someone already handled this${now ? `: it is now ${now.replace(/_/g, " ").toLowerCase()}` : ""}. The page has been refreshed.`;
  }
  if (e.code === "PAYMENT_NUMBERS_MISSING")
    return (
      <>
        {e.message} <Link href="/admin/settings" className="underline">Open Settings</Link>
      </>
    );
  return e.message;
}

/**
 * Buttons for whatever can happen next to a booking. Every call is checked on the server
 * (a stale page gets "already handled"), then `onChanged` refreshes the data.
 */
export function FlowActions({ b, onChanged, full = false }: { b: FlowBooking; onChanged: () => void; full?: boolean }) {
  const [busy, setBusy] = useState<Kind | null>(null);
  const [msg, setMsg] = useState<{ ok: boolean; text: React.ReactNode } | null>(null);
  const [asking, setAsking] = useState<"reject" | "cancel" | null>(null);
  const [reason, setReason] = useState("");
  const [method, setMethod] = useState("CASH");
  const [notify, setNotify] = useState(true);

  async function run(kind: Kind, body: Record<string, unknown> = {}) {
    setBusy(kind);
    setMsg(null);
    try {
      const r = await api<{ payLink?: string }>(`/api/admin/bookings/${b.id}/${kind}`, { json: { notify, ...body } });
      if (r?.payLink) rememberPayLink(b.id, r.payLink);
      setMsg({ ok: true, text: DONE[kind] });
      setAsking(null);
      setReason("");
      onChanged();
      window.dispatchEvent(new Event("admin:changed"));
    } catch (e) {
      setMsg({ ok: false, text: explain(e) });
      if (e instanceof ClientApiError && (e.code === "ALREADY_HANDLED" || e.status === 404)) onChanged();
    } finally {
      setBusy(null);
    }
  }

  const due = b.totalAmount - (b.amountPaid ?? 0);
  const spin = (k: Kind) => (busy === k ? <Loader2 className="animate-spin" /> : null);
  const s = b.status;

  return (
    <div className="space-y-2">
      {full && ["PENDING_APPROVAL", "AWAITING_PAYMENT", "PAYMENT_SUBMITTED", "CONFIRMED"].includes(s) && (
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={notify} onChange={(e) => setNotify(e.target.checked)} className="size-4 accent-primary" /> Email the guest
        </label>
      )}

      {asking ? (
        <div className="space-y-2 rounded-lg border p-3">
          <Input
            autoFocus
            placeholder={asking === "reject" ? "Reason shown to the guest (optional)" : "Cancellation reason (optional)"}
            value={reason}
            maxLength={500}
            onChange={(e) => setReason(e.target.value)}
          />
          <div className="grid grid-cols-2 gap-2">
            <Button variant="destructive" disabled={!!busy} onClick={() => run(asking, { reason: reason || null })}>
              {spin(asking) ?? <Ban />} {asking === "reject" ? "Reject" : "Cancel booking"}
            </Button>
            <Button variant="outline" disabled={!!busy} onClick={() => setAsking(null)}>Back</Button>
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-2">
          {s === "PENDING_APPROVAL" && (
            <>
              <Button disabled={!!busy} onClick={() => run("approve")}>{busy === "approve" ? <><Loader2 className="animate-spin" /> Checking Airbnb</> : <><Check /> Approve</>}</Button>
              <Button variant="outline" disabled={!!busy} onClick={() => setAsking("reject")}><X /> Reject</Button>
            </>
          )}
          {s === "PAYMENT_SUBMITTED" && (
            <>
              <Button disabled={!!busy} onClick={() => run("verify-payment")}>{spin("verify-payment") ?? <Check />} Received</Button>
              <Button variant="outline" disabled={!!busy} onClick={() => run("reject-payment")}>{spin("reject-payment") ?? <X />} Not received</Button>
            </>
          )}
          {s === "CONFIRMED" && due > 0 && (
            <div className="col-span-2 flex gap-2">
              <select aria-label="Paid by" value={method} onChange={(e) => setMethod(e.target.value)} className="h-9 rounded-md border bg-card px-2 text-sm">
                {["CASH", "BKASH", "NAGAD", "BANK_TRANSFER", "CARD"].map((m) => <option key={m} value={m}>{m.replace("_", " ").toLowerCase()}</option>)}
              </select>
              <Button className="flex-1" disabled={!!busy} onClick={() => run("balance-received", { method })}>
                {spin("balance-received") ?? <Banknote />} {formatBDT(due)} received
              </Button>
            </div>
          )}
          {full && s === "AWAITING_PAYMENT" && (
            <Button className="col-span-2" variant="secondary" disabled={!!busy} onClick={() => confirm("Confirm without an online payment (for example, the guest paid cash)?") && run("confirm")}>
              {spin("confirm") ?? <Check />} Confirm without online payment
            </Button>
          )}
          {full && s === "CONFIRMED" && (
            <Button className="col-span-2" variant="secondary" disabled={!!busy} onClick={() => run("complete")}>{spin("complete") ?? <CircleCheckBig />} Mark completed</Button>
          )}
          {full && ["AWAITING_PAYMENT", "PAYMENT_SUBMITTED", "CONFIRMED"].includes(s) && (
            <Button className="col-span-2" variant="outline" disabled={!!busy} onClick={() => setAsking("cancel")}><Ban /> Cancel booking</Button>
          )}
        </div>
      )}

      {s === "AWAITING_PAYMENT" && <PayLinkBox id={b.id} reference={b.reference} guestName={b.guestName} guestPhone={b.guestPhone} />}

      {msg && (
        <p role={msg.ok ? "status" : "alert"} className={msg.ok ? "rounded-lg bg-emerald-50 p-2.5 text-sm text-emerald-900" : "rounded-lg bg-accent p-2.5 text-sm font-medium text-accent-foreground"}>
          {msg.text}
        </p>
      )}
    </div>
  );
}
