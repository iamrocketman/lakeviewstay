"use client";

import Link from "next/link";
import { useState } from "react";
import { AlertTriangle, Ban, Check, ChevronLeft, CircleCheckBig, Eye, IdCard, Mail, MessageCircle, Phone, Save } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { ErrorNote, FieldError, fmtDate, fmtDateTime, formatBDT, Loading, PageHeader, StatusBadge, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";
import { whatsappLink } from "@/lib/whatsapp";

type Detail = Schemas["BookingDetail"];
const KIND: Record<string, string> = { booking: "Confirmed booking", external: "Airbnb / external calendar", block: "Manual block" };

export function BookingDetailView({ id }: { id: string }) {
  const { data, error, reload } = useLoad<Detail>(`/api/admin/bookings/${id}`);
  const act = useAction();
  const [notify, setNotify] = useState(true);
  const [reason, setReason] = useState("");
  const [msg, setMsg] = useState<string | null>(null);

  if (error) return <ErrorNote>{error}</ErrorNote>;
  if (!data) return <Loading />;
  const b = data.booking;
  const holds = b.status === "CONFIRMED" || b.status === "COMPLETED";

  async function transition(kind: "confirm" | "cancel" | "complete") {
    if (kind === "cancel" && !confirm("Cancel this booking? The dates will become available again.")) return;
    const body = kind === "complete" ? undefined : { notify, reason: kind === "cancel" ? reason || null : null };
    const r = await act.run(kind, () => api(`/api/admin/bookings/${id}/${kind}`, { json: body ?? {} }));
    if (r) {
      setMsg(kind === "confirm" ? "Booking confirmed — the dates are now blocked on the website and in the Airbnb export." : kind === "cancel" ? "Booking cancelled." : "Marked as completed.");
      reload();
    } else reload();
  }

  async function save(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const r = await act.run("save", () =>
      api(`/api/admin/bookings/${id}`, {
        method: "PATCH",
        json: {
          guestName: f.get("guestName"),
          guestEmail: f.get("guestEmail"),
          guestPhone: f.get("guestPhone"),
          guests: Number(f.get("guests")),
          internalNotes: f.get("internalNotes"),
          paymentStatus: f.get("paymentStatus"),
        },
      }),
    );
    if (r) {
      setMsg("Saved.");
      reload();
    }
  }

  async function addPayment(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    const r = await act.run("pay", () => api(`/api/admin/bookings/${id}/payments`, { json: { amount: Number(f.get("amount")), method: f.get("method"), notes: f.get("notes") || null } }));
    if (r) {
      form.reset();
      setMsg("Payment recorded.");
      reload();
    }
  }

  const wa = whatsappLink(b.guestPhone, `Hello ${b.guestName}, this is Lakeview Stay about your booking ${b.reference}.`);
  return (
    <>
      <Link href="/admin/bookings" className="mb-3 inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"><ChevronLeft className="size-4" /> Bookings</Link>
      <PageHeader title={`${b.guestName}`} description={`${b.reference} · ${data.propertyName} · requested ${fmtDateTime(b.createdAt)} via ${b.source.toLowerCase()}`}>
        <StatusBadge s={b.status} className="h-7 px-3 text-sm" />
      </PageHeader>
      {msg && <p className="mb-4 rounded-lg bg-emerald-50 p-3 text-sm text-emerald-900" role="status">{msg}</p>}
      <div className="mb-4"><ErrorNote>{act.error}</ErrorNote></div>

      {b.status === "PENDING" && data.conflicts.length > 0 && (
        <div className="mb-6 rounded-xl border border-primary/40 bg-accent p-4 text-sm text-accent-foreground">
          <p className="flex items-center gap-2 font-semibold"><AlertTriangle className="size-4" /> These dates are no longer available — this request cannot be confirmed.</p>
          <ul className="mt-2 list-disc pl-6">
            {data.conflicts.map((c) => <li key={c.id}>{KIND[c.kind] ?? c.kind}: {fmtDate(c.start)} – {fmtDate(c.end)}{c.label ? ` (${c.label})` : ""}</li>)}
          </ul>
        </div>
      )}
      {b.status === "PENDING" && data.overlappingPending.length > 0 && (
        <p className="mb-6 rounded-xl border border-amber-300 bg-amber-50 p-4 text-sm text-amber-900">
          Other pending requests overlap these dates: {data.overlappingPending.join(", ")}. Confirming this one will make them unconfirmable.
        </p>
      )}
      {holds && data.conflicts.length > 0 && (
        <p className="mb-6 rounded-xl border border-amber-300 bg-amber-50 p-4 text-sm text-amber-900">
          Overlap detected with {data.conflicts.map((c) => `${KIND[c.kind] ?? c.kind} ${fmtDate(c.start)}–${fmtDate(c.end)}`).join("; ")}. Check Airbnb for a possible double booking.
        </p>
      )}

      <div className="grid gap-6 xl:grid-cols-[1fr_380px]">
        <div className="space-y-6">
          <Card>
            <CardHeader><CardTitle>Stay</CardTitle></CardHeader>
            <CardContent>
              <dl className="grid gap-4 text-sm sm:grid-cols-4">
                <div><dt className="text-muted-foreground">Check-in</dt><dd className="font-semibold">{fmtDate(b.checkIn, { weekday: "short", day: "numeric", month: "short", year: "numeric" })}</dd></div>
                <div><dt className="text-muted-foreground">Check-out</dt><dd className="font-semibold">{fmtDate(b.checkOut, { weekday: "short", day: "numeric", month: "short", year: "numeric" })}</dd></div>
                <div><dt className="text-muted-foreground">Nights</dt><dd className="font-semibold">{b.nights}</dd></div>
                <div><dt className="text-muted-foreground">Guests</dt><dd className="font-semibold">{b.guests}</dd></div>
              </dl>
              <dl className="mt-5 space-y-1.5 border-t pt-4 text-sm">
                <div className="flex justify-between"><dt>{formatBDT(b.nightlyRate)} × {b.nights} nights</dt><dd>{formatBDT(b.subtotal)}</dd></div>
                {b.cleaningFee > 0 && <div className="flex justify-between"><dt>Cleaning fee</dt><dd>{formatBDT(b.cleaningFee)}</dd></div>}
                <div className="flex justify-between font-bold"><dt>Total</dt><dd>{formatBDT(b.totalAmount)}</dd></div>
                <div className="flex justify-between text-muted-foreground"><dt>Paid</dt><dd>{formatBDT(data.amountPaid)}</dd></div>
              </dl>
              {b.guestMessage && <p className="mt-4 rounded-lg bg-muted p-3 text-sm"><span className="font-semibold">Guest message:</span> {b.guestMessage}</p>}
              {b.cancelReason && <p className="mt-4 text-sm text-muted-foreground">Cancellation reason: {b.cancelReason}</p>}
            </CardContent>
          </Card>

          {data.guestDetails && <GuestIdentityCard id={id} g={data.guestDetails} adults={[b.guestName, ...data.guestDetails.otherAdults]} />}

          <Card>
            <CardHeader><CardTitle>Guest & notes</CardTitle></CardHeader>
            <CardContent>
              <form onSubmit={save} className="grid gap-4 sm:grid-cols-2" key={b.updatedAt}>
                <div className="space-y-1.5"><Label htmlFor="gn">Name</Label><Input id="gn" name="guestName" defaultValue={b.guestName} /><FieldError e={act.fieldErrors} name="guestName" /></div>
                <div className="space-y-1.5"><Label htmlFor="ge">Email</Label><Input id="ge" name="guestEmail" type="email" defaultValue={b.guestEmail} /><FieldError e={act.fieldErrors} name="guestEmail" /></div>
                <div className="space-y-1.5"><Label htmlFor="gp">Phone</Label><Input id="gp" name="guestPhone" defaultValue={b.guestPhone} /><FieldError e={act.fieldErrors} name="guestPhone" /></div>
                <div className="space-y-1.5"><Label htmlFor="gg">Guests</Label><Input id="gg" name="guests" type="number" min={1} defaultValue={b.guests} /><FieldError e={act.fieldErrors} name="guests" /></div>
                <div className="space-y-1.5">
                  <Label htmlFor="ps">Payment status</Label>
                  <select id="ps" name="paymentStatus" defaultValue={b.paymentStatus} className="h-9 w-full rounded-md border bg-card px-3 text-sm">
                    {["UNPAID", "PARTIALLY_PAID", "PAID", "REFUNDED"].map((s) => <option key={s} value={s}>{s.replace("_", " ").toLowerCase()}</option>)}
                  </select>
                </div>
                <div className="space-y-1.5 sm:col-span-2"><Label htmlFor="in">Internal notes (never shown to guests)</Label><Textarea id="in" name="internalNotes" rows={3} defaultValue={b.internalNotes ?? ""} /></div>
                <div className="sm:col-span-2"><Button disabled={act.busy === "save"}><Save /> Save changes</Button></div>
              </form>
            </CardContent>
          </Card>

          <Card>
            <CardHeader><CardTitle>Payments</CardTitle></CardHeader>
            <CardContent>
              {data.payments.length === 0 ? <p className="text-sm text-muted-foreground">No payments recorded. Online payments are not enabled; record cash, bank or mobile payments here.</p> : (
                <ul className="divide-y text-sm">
                  {data.payments.map((p) => (
                    <li key={p.id} className="flex justify-between py-2">
                      <span>{fmtDateTime(p.paidAt ?? p.createdAt)} · {p.method.replace("_", " ").toLowerCase()}{p.notes ? ` · ${p.notes}` : ""}</span>
                      <span className={p.amount < 0 ? "text-primary" : "font-semibold"}>{formatBDT(p.amount)}</span>
                    </li>
                  ))}
                </ul>
              )}
              <form onSubmit={addPayment} className="mt-4 flex flex-wrap items-end gap-2">
                <div className="space-y-1.5"><Label htmlFor="pa">Amount (BDT, negative = refund)</Label><Input id="pa" name="amount" type="number" required className="w-44" /></div>
                <div className="space-y-1.5">
                  <Label htmlFor="pm">Method</Label>
                  <select id="pm" name="method" className="h-9 rounded-md border bg-card px-3 text-sm">
                    {["CASH", "BANK_TRANSFER", "BKASH", "NAGAD", "CARD", "OTHER"].map((m) => <option key={m} value={m}>{m.replace("_", " ").toLowerCase()}</option>)}
                  </select>
                </div>
                <div className="min-w-40 flex-1 space-y-1.5"><Label htmlFor="pn">Note</Label><Input id="pn" name="notes" /></div>
                <Button variant="secondary" disabled={act.busy === "pay"}>Record payment</Button>
              </form>
              <FieldError e={act.fieldErrors} name="amount" />
            </CardContent>
          </Card>
        </div>

        <div className="space-y-6">
          <Card>
            <CardHeader><CardTitle>Actions</CardTitle></CardHeader>
            <CardContent className="space-y-3">
              {(b.status === "PENDING" || b.status === "CONFIRMED") && (
                <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={notify} onChange={(e) => setNotify(e.target.checked)} className="size-4 accent-primary" /> Email the guest</label>
              )}
              {b.status === "PENDING" && (
                <Button className="w-full" onClick={() => transition("confirm")} disabled={!!act.busy}>
                  <Check /> {act.busy === "confirm" ? "Checking calendars…" : "Confirm booking"}
                </Button>
              )}
              {b.status === "CONFIRMED" && (
                <Button className="w-full" variant="secondary" onClick={() => transition("complete")} disabled={!!act.busy}><CircleCheckBig /> Mark completed</Button>
              )}
              {(b.status === "PENDING" || b.status === "CONFIRMED") && (
                <>
                  <Input placeholder="Cancellation reason (optional)" value={reason} onChange={(e) => setReason(e.target.value)} />
                  <Button className="w-full" variant="outline" onClick={() => transition("cancel")} disabled={!!act.busy}><Ban /> {b.status === "PENDING" ? "Decline request" : "Cancel booking"}</Button>
                </>
              )}
              {(b.status === "CANCELLED" || b.status === "COMPLETED") && <p className="text-sm text-muted-foreground">No further actions.</p>}
              <p className="text-xs text-muted-foreground">Confirming re-checks all calendars (including a fresh Airbnb import) inside a locked transaction, so a double booking cannot be created.</p>
            </CardContent>
          </Card>
          <Card>
            <CardHeader><CardTitle>Contact guest</CardTitle></CardHeader>
            <CardContent className="space-y-2 text-sm">
              <a className="flex items-center gap-2 hover:text-primary" href={`tel:${b.guestPhone.replace(/\s/g, "")}`}><Phone className="size-4" /> {b.guestPhone}</a>
              <a className="flex items-center gap-2 hover:text-primary" href={`mailto:${b.guestEmail}`}><Mail className="size-4" /> {b.guestEmail}</a>
              {wa && <a className="flex items-center gap-2 hover:text-primary" href={wa} target="_blank" rel="noopener noreferrer"><MessageCircle className="size-4" /> WhatsApp</a>}
            </CardContent>
          </Card>
          <Card>
            <CardHeader><CardTitle>Timeline</CardTitle></CardHeader>
            <CardContent className="space-y-1 text-sm text-muted-foreground">
              <p>Created: {fmtDateTime(b.createdAt)}</p>
              {b.confirmedAt && <p>Confirmed: {fmtDateTime(b.confirmedAt)}</p>}
              {b.cancelledAt && <p>Cancelled: {fmtDateTime(b.cancelledAt)}</p>}
              <p>Updated: {fmtDateTime(b.updatedAt)}</p>
              <Link className="mt-2 block text-primary underline" href={`/admin/calendar?propertyId=${b.propertyId}&month=${b.checkIn.slice(0, 7)}`}>View on calendar</Link>
            </CardContent>
          </Card>
        </div>
      </div>
    </>
  );
}

/** Identity details the guest gave with the request. The ID photo loads only when asked for (each view is audited). */
function GuestIdentityCard({ id, g, adults }: { id: string; g: Schemas["GuestDetailsDto"]; adults: string[] }) {
  const [showId, setShowId] = useState(false);
  const photoUrl = `/api/admin/bookings/${id}/id-photo`;
  return (
    <Card>
      <CardHeader><CardTitle className="flex items-center gap-2"><IdCard className="size-5" /> Guest identity</CardTitle></CardHeader>
      <CardContent className="space-y-4 text-sm">
        <dl className="grid gap-3 sm:grid-cols-2">
          <div><dt className="text-muted-foreground">Home address</dt><dd className="whitespace-pre-line font-medium">{g.homeAddress}</dd></div>
          <div>
            <dt className="text-muted-foreground">Emergency contact</dt>
            <dd className="font-medium">{g.emergencyName} · <a className="hover:text-primary" href={`tel:${g.emergencyPhone.replace(/\s/g, "")}`}>{g.emergencyPhone}</a></dd>
          </div>
          <div className="sm:col-span-2">
            <dt className="text-muted-foreground">Adults staying ({adults.length})</dt>
            <dd className="font-medium">{adults.join(", ")}</dd>
          </div>
        </dl>
        <div>
          <p className="text-muted-foreground">ID photo</p>
          {g.hasIdPhoto ? (
            showId ? (
              <a href={photoUrl} target="_blank" rel="noopener noreferrer" className="mt-2 block" title="Open full size">
                {/* eslint-disable-next-line @next/next/no-img-element -- private, uncached admin-only image */}
                <img src={photoUrl} alt={`ID provided by ${adults[0]}`} className="max-h-80 rounded-lg border object-contain" />
              </a>
            ) : (
              <Button type="button" variant="outline" size="sm" className="mt-2" onClick={() => setShowId(true)}><Eye className="size-4" /> Show ID photo</Button>
            )
          ) : (
            <p className="mt-1 font-medium">{g.idPhotoPurgedAt ? `Deleted ${fmtDate(g.idPhotoPurgedAt.slice(0, 10))} (keep period ended)` : "Not provided"}</p>
          )}
        </div>
        <p className="rounded-lg bg-muted p-3 text-xs leading-relaxed">
          <span className="font-semibold">Agreed {fmtDateTime(g.termsAcceptedAt)}:</span> “{g.termsText}”
        </p>
      </CardContent>
    </Card>
  );
}
