"use client";

import Link from "next/link";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { useMemo, useState } from "react";
import { ChevronLeft, ChevronRight, Lock, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ErrorNote, fmtDate, Loading, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";
import { addDays, addMonths, daysInMonth, startOfMonth, todayIn } from "@/lib/dates";
import { cn } from "@/lib/utils";

type Entry = Schemas["CalendarEntry"];

const KINDS: Record<string, { label: string; cls: string; dot: string }> = {
  direct: { label: "Direct booking (confirmed)", cls: "bg-primary text-primary-foreground", dot: "bg-primary" },
  pending: { label: "Pending request", cls: "bg-amber-300 text-amber-950", dot: "bg-amber-400" },
  external: { label: "Airbnb / external", cls: "bg-charcoal text-white", dot: "bg-charcoal" },
  block: { label: "Manual block", cls: "bg-zinc-400 text-white", dot: "bg-zinc-400" },
};
const ORDER = ["direct", "external", "block", "pending"];
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

export function CalendarView() {
  const sp = useSearchParams();
  const router = useRouter();
  const path = usePathname();
  const today = todayIn();
  const { data: props } = useLoad<Schemas["AdminPropertyListItem"][]>("/api/admin/properties");
  const propertyId = sp.get("propertyId") || props?.[0]?.id || "";
  const monthParam = sp.get("month");
  const month = monthParam && /^\d{4}-\d{2}$/.test(monthParam) ? `${monthParam}-01` : startOfMonth(today);
  const from = month;
  const to = addMonths(month, 2); // two months visible
  const { data: entries, error, reload } = useLoad<Entry[]>(propertyId ? `/api/admin/calendar?propertyId=${propertyId}&from=${from}&to=${to}` : null);
  const viewKey = `${propertyId}|${month}`;
  const [selState, setSelState] = useState<{ key: string; a: string; b: string | null } | null>(null);
  const sel = selState?.key === viewKey ? selState : null;
  const setSel = (v: { a: string; b: string | null } | null) => setSelState(v && { ...v, key: viewKey });
  const [reason, setReason] = useState("");
  const act = useAction();

  function nav(k: string, v: string) {
    const n = new URLSearchParams(sp.toString());
    n.set(k, v);
    if (k === "propertyId" && !n.get("month")) n.set("month", month.slice(0, 7));
    router.replace(`${path}?${n}`);
  }

  const byNight = useMemo(() => {
    const m = new Map<string, Entry[]>();
    for (const e of entries ?? []) {
      for (let d = e.start; d < e.end; d = addDays(d, 1)) {
        if (d < from || d >= to) continue;
        const list = m.get(d) ?? [];
        list.push(e);
        m.set(d, list);
      }
    }
    for (const l of m.values()) l.sort((x, y) => ORDER.indexOf(x.kind) - ORDER.indexOf(y.kind));
    return m;
  }, [entries, from, to]);

  function clickDay(d: string) {
    if (!sel || sel.b) setSel({ a: d, b: null });
    else if (d < sel.a) setSel({ a: d, b: null });
    else setSel({ a: sel.a, b: addDays(d, 1) }); // block includes the clicked night
  }

  async function createBlock() {
    if (!sel?.b) return;
    const r = await act.run("block", () => api("/api/admin/blocks", { json: { propertyId, startDate: sel.a, endDate: sel.b, reason: reason || null } }));
    if (r) {
      setSel(null);
      setReason("");
      reload();
    }
  }
  async function deleteBlock(id: string) {
    if (!confirm("Remove this block? The dates become bookable again (unless otherwise booked).")) return;
    if (await act.run("del", () => api(`/api/admin/blocks/${id}`, { method: "DELETE" }))) reload();
  }

  const selEnd = sel?.b ?? (sel ? addDays(sel.a, 1) : null);
  const inSel = (d: string) => !!sel && d >= sel.a && !!selEnd && d < selEnd;
  const months = [month, addMonths(month, 1)];
  const visible = (entries ?? []).filter((e) => e.end > from && e.start < to);

  return (
    <>
      <PageHeader title="Calendar" description="Nights are shown as occupied from check-in up to (not including) check-out.">
        <select className="h-9 rounded-md border bg-card px-3 text-sm" value={propertyId} onChange={(e) => nav("propertyId", e.target.value)} aria-label="Property">
          {props?.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <Button variant="outline" size="icon" aria-label="Previous month" onClick={() => nav("month", addMonths(month, -1).slice(0, 7))}><ChevronLeft /></Button>
        <Button variant="outline" onClick={() => nav("month", startOfMonth(today).slice(0, 7))}>Today</Button>
        <Button variant="outline" size="icon" aria-label="Next month" onClick={() => nav("month", addMonths(month, 1).slice(0, 7))}><ChevronRight /></Button>
      </PageHeader>

      <ul className="mb-4 flex flex-wrap gap-4 text-xs">
        {Object.entries(KINDS).map(([k, v]) => <li key={k} className="flex items-center gap-1.5"><span className={cn("size-3 rounded-sm", v.dot)} /> {v.label}</li>)}
      </ul>
      <ErrorNote>{error || act.error}</ErrorNote>
      {!props ? <Loading /> : props.length === 0 ? <p className="text-sm text-muted-foreground">Add a property first.</p> : (
        <div className="grid gap-6 2xl:grid-cols-2">
          {months.map((m) => {
            const first = new Date(`${m}T00:00:00Z`).getUTCDay(); // 0 = Sunday
            const lead = (first + 6) % 7;
            const n = daysInMonth(m);
            return (
              <section key={m} className="rounded-xl border bg-card p-4">
                <h2 className="mb-3 font-display text-lg font-bold">{fmtDate(m, { month: "long", year: "numeric" })}</h2>
                <div className="grid grid-cols-7 gap-1 text-center text-[11px] font-semibold uppercase text-muted-foreground">
                  {WEEKDAYS.map((w) => <div key={w}>{w}</div>)}
                </div>
                <div className="mt-1 grid grid-cols-7 gap-1">
                  {Array.from({ length: lead }, (_, i) => <div key={`l${i}`} />)}
                  {Array.from({ length: n }, (_, i) => {
                    const d = addDays(m, i);
                    const ev = byNight.get(d) ?? [];
                    const top = ev[0];
                    return (
                      <button key={d} type="button" onClick={() => clickDay(d)}
                        title={ev.map((e) => `${KINDS[e.kind]?.label}: ${e.label}`).join("\n") || "Available"}
                        className={cn("relative flex h-16 flex-col overflow-hidden rounded-md border p-1 text-left text-xs transition hover:ring-2 hover:ring-ring/30",
                          top ? KINDS[top.kind]?.cls : "bg-background", d < today && "opacity-60", inSel(d) && "ring-2 ring-ring", d === today && "border-ring border-2")}>
                        <span className="font-semibold">{Number(d.slice(8))}</span>
                        {top && <span className="mt-auto truncate text-[10px] leading-tight">{top.label}</span>}
                        {ev.length > 1 && <span className="absolute right-1 top-1 rounded bg-white/90 px-1 text-[9px] font-bold text-primary" title="Overlap">{ev.length}</span>}
                      </button>
                    );
                  })}
                </div>
              </section>
            );
          })}
        </div>
      )}

      <div className="mt-6 rounded-xl border bg-card p-4">
        <h2 className="flex items-center gap-2 font-semibold"><Lock className="size-4" /> Block dates</h2>
        {!sel ? (
          <p className="mt-1 text-sm text-muted-foreground">Click the first night, then the last night to block. Blocks are exported to Airbnb.</p>
        ) : (
          <div className="mt-2 flex flex-wrap items-center gap-2 text-sm">
            <span>Nights {fmtDate(sel.a)} {sel.b ? `→ ${fmtDate(addDays(sel.b, -1))} (${Math.round((Date.parse(sel.b) - Date.parse(sel.a)) / 864e5)} nights)` : "— now click the last night"}</span>
            {sel.b && <Input placeholder="Reason (optional, internal)" value={reason} onChange={(e) => setReason(e.target.value)} className="w-64" />}
            {sel.b && <Button onClick={createBlock} disabled={act.busy === "block"}>Block these nights</Button>}
            <Button variant="ghost" onClick={() => setSel(null)}>Clear</Button>
          </div>
        )}
      </div>

      <div className="mt-6 rounded-xl border bg-card">
        <h2 className="border-b p-4 font-semibold">Events in view</h2>
        {visible.length === 0 ? <p className="p-4 text-sm text-muted-foreground">Nothing booked or blocked in these months.</p> : (
          <ul className="divide-y text-sm">
            {visible.map((e) => (
              <li key={`${e.kind}-${e.id}`} className="flex items-center justify-between gap-3 px-4 py-2.5">
                <span className="flex min-w-0 items-center gap-2">
                  <span className={cn("size-2.5 shrink-0 rounded-full", KINDS[e.kind]?.dot)} />
                  <span className="truncate">{fmtDate(e.start, { day: "numeric", month: "short" })} – {fmtDate(e.end, { day: "numeric", month: "short" })} · {e.label}</span>
                </span>
                {(e.kind === "direct" || e.kind === "pending") && <Link className="shrink-0 text-primary underline" href={`/admin/bookings/${e.id}`}>{e.reference}</Link>}
                {e.kind === "block" && <Button variant="ghost" size="sm" onClick={() => deleteBlock(e.id)}><Trash2 /> Remove</Button>}
                {e.kind === "external" && <span className="shrink-0 text-xs text-muted-foreground">Manage on Airbnb</span>}
              </li>
            ))}
          </ul>
        )}
      </div>
    </>
  );
}
