"use client";

import { useState } from "react";
import { Pencil, Plus, TicketPercent, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ErrorNote, FieldError, fmtDateTime, formatBDT, Loading, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";
import { cn } from "@/lib/utils";

type Coupon = Schemas["CouponDto"];

function describe(c: Coupon) {
  return c.kind === "PERCENT" ? `${c.value}% off` : `${formatBDT(c.value)} off`;
}

function state(c: Coupon) {
  if (!c.active) return "Paused";
  if (c.expiresAt && Date.parse(c.expiresAt) <= Date.now()) return "Expired";
  if (c.maxUses && c.uses >= c.maxUses) return "Used up";
  return "Active";
}

/** Local datetime-local value <-> ISO */
const toLocal = (iso?: string | null) => (iso ? new Date(new Date(iso).getTime() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 16) : "");

function CouponForm({ c, onDone }: { c: Coupon | null; onDone: () => void }) {
  const act = useAction();
  const [kind, setKind] = useState(c?.kind ?? "PERCENT");
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const exp = String(f.get("expiresAt") ?? "");
    const max = String(f.get("maxUses") ?? "");
    const body = {
      code: String(f.get("code") ?? ""),
      kind,
      value: Number(f.get("value") ?? 0),
      maxUses: max ? Number(max) : null,
      expiresAt: exp ? new Date(exp).toISOString() : null,
      active: f.get("active") === "on",
      note: String(f.get("note") ?? ""),
    };
    const ok = await act.run("save", () => api(c ? `/api/admin/coupons/${c.id}` : "/api/admin/coupons", { method: c ? "PUT" : "POST", json: body }));
    if (ok) onDone();
  }
  return (
    <Card>
      <CardContent>
        <form onSubmit={submit} className="space-y-4">
          <h2 className="font-bold">{c ? `Edit ${c.code}` : "New coupon"}</h2>
          <div className="space-y-1.5">
            <Label htmlFor="code">Code</Label>
            <Input id="code" name="code" defaultValue={c?.code} required maxLength={30} autoCapitalize="characters" className="font-mono uppercase" placeholder="EID10" />
            <p className="text-xs text-muted-foreground">Letters, numbers, - or _. Guests can type it in any case.</p>
            <FieldError e={act.fieldErrors} name="code" />
          </div>
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label htmlFor="kind">Discount</Label>
              <select id="kind" value={kind} onChange={(e) => setKind(e.target.value)} className="h-9 w-full rounded-md border bg-card px-2 text-sm">
                <option value="PERCENT">Percent of total</option>
                <option value="AMOUNT">Fixed taka</option>
              </select>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="value">{kind === "PERCENT" ? "Percent (1-100)" : "Taka off"}</Label>
              <Input id="value" name="value" type="number" inputMode="numeric" min={1} max={kind === "PERCENT" ? 100 : undefined} defaultValue={c?.value} required />
              <FieldError e={act.fieldErrors} name="value" />
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3">
            <div className="space-y-1.5">
              <Label htmlFor="maxUses">Max uses</Label>
              <Input id="maxUses" name="maxUses" type="number" inputMode="numeric" min={1} defaultValue={c?.maxUses ?? ""} placeholder="No limit" />
              <FieldError e={act.fieldErrors} name="maxUses" />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="expiresAt">Expires</Label>
              <Input id="expiresAt" name="expiresAt" type="datetime-local" defaultValue={toLocal(c?.expiresAt)} />
            </div>
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="note">Note (only you see this)</Label>
            <Input id="note" name="note" defaultValue={c?.note} maxLength={200} placeholder="e.g. Facebook Eid campaign" />
          </div>
          <label className="flex items-center gap-2 text-sm">
            <input type="checkbox" name="active" defaultChecked={c?.active ?? true} className="size-4 accent-primary" /> Active (guests can use it)
          </label>
          <ErrorNote>{act.error}</ErrorNote>
          <div className="flex gap-2">
            <Button disabled={act.busy === "save"}>{c ? "Save" : "Create coupon"}</Button>
            <Button type="button" variant="outline" onClick={onDone}>Cancel</Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

export function CouponsView() {
  const list = useLoad<Coupon[]>("/api/admin/coupons");
  const act = useAction();
  const [editing, setEditing] = useState<Coupon | "new" | null>(null);
  async function remove(c: Coupon) {
    if (!confirm(`Delete ${c.code}? Bookings that used it keep their discount.`)) return;
    if (await act.run(c.id, () => api(`/api/admin/coupons/${c.id}`, { method: "DELETE" }))) list.reload();
  }
  const items = list.data ?? [];
  return (
    <div className="max-w-3xl space-y-4">
      <PageHeader title="Coupons" description="Codes guests can enter on the payment page before they pay. The discount comes off the total; you still confirm each payment.">
        {!editing && <Button onClick={() => setEditing("new")}><Plus className="size-4" /> New coupon</Button>}
      </PageHeader>
      {editing && <CouponForm key={editing === "new" ? "new" : editing.id} c={editing === "new" ? null : editing} onDone={() => { setEditing(null); list.reload(); }} />}
      <ErrorNote>{act.error ?? list.error}</ErrorNote>
      {list.loading && !list.data ? (
        <Loading />
      ) : items.length === 0 ? (
        !editing && <Card><CardContent className="flex items-center gap-3 text-sm text-muted-foreground"><TicketPercent className="size-5" /> No coupons yet.</CardContent></Card>
      ) : (
        <ul className="space-y-3">
          {items.map((c) => {
            const st = state(c);
            return (
              <li key={c.id}>
                <Card>
                  <CardContent className="flex flex-wrap items-center gap-3">
                    <div className="min-w-0 flex-1">
                      <p className="flex flex-wrap items-center gap-2">
                        <span className="font-mono text-lg font-bold">{c.code}</span>
                        <span className={cn("rounded-full px-2 py-0.5 text-xs font-semibold", st === "Active" ? "bg-emerald-100 text-emerald-800" : "bg-muted text-muted-foreground")}>{st}</span>
                      </p>
                      <p className="text-sm">{describe(c)} · used {c.uses}{c.maxUses ? ` of ${c.maxUses}` : ""}{c.expiresAt ? ` · until ${fmtDateTime(c.expiresAt)}` : ""}</p>
                      {c.note && <p className="text-xs text-muted-foreground">{c.note}</p>}
                    </div>
                    <div className="flex gap-1">
                      <Button size="icon" variant="ghost" aria-label={`Edit ${c.code}`} onClick={() => setEditing(c)}><Pencil className="size-4" /></Button>
                      <Button size="icon" variant="ghost" aria-label={`Delete ${c.code}`} disabled={act.busy === c.id} onClick={() => remove(c)}><Trash2 className="size-4" /></Button>
                    </div>
                  </CardContent>
                </Card>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
