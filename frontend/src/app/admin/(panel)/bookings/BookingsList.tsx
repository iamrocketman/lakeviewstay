"use client";

import Link from "next/link";
import { usePathname, useRouter, useSearchParams } from "next/navigation";
import { Plus, Search } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { ErrorNote, fmtDate, formatBDT, Loading, PageHeader, StatusBadge, useLoad } from "@/components/admin/kit";
import type { Schemas } from "@/lib/client";

const STATUSES = ["", "PENDING_APPROVAL", "AWAITING_PAYMENT", "PAYMENT_SUBMITTED", "CONFIRMED", "COMPLETED", "REJECTED", "CANCELLED"];

export function BookingsList() {
  const sp = useSearchParams();
  const router = useRouter();
  const path = usePathname();
  const q = new URLSearchParams(sp.toString());
  if (!q.get("perPage")) q.set("perPage", "25");
  const { data, error, loading } = useLoad<Schemas["Page_BookingListItem"]>(`/api/admin/bookings?${q}`);
  const { data: props } = useLoad<Schemas["AdminPropertyListItem"][]>("/api/admin/properties");

  function set(k: string, v: string) {
    const n = new URLSearchParams(sp.toString());
    if (v) n.set(k, v);
    else n.delete(k);
    if (k !== "page") n.delete("page");
    router.replace(`${path}?${n}`);
  }
  const page = data?.page ?? 1;
  const pages = data ? Math.max(1, Math.ceil(data.total / data.perPage)) : 1;

  return (
    <>
      <PageHeader title="Bookings" description="Direct booking requests and confirmed stays. Airbnb reservations appear on the calendar.">
        <Button asChild><Link href="/admin/bookings/new"><Plus /> New booking</Link></Button>
      </PageHeader>

      <form
        className="mb-4 flex flex-wrap gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          set("q", String(new FormData(e.currentTarget).get("q") ?? "").trim());
        }}
      >
        <div className="relative min-w-60 flex-1">
          <Search className="absolute left-3 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input name="q" defaultValue={sp.get("q") ?? ""} placeholder="Reference, name, email or phone" className="pl-9" />
        </div>
        <select className="h-9 rounded-md border bg-card px-3 text-sm" value={sp.get("status") ?? ""} onChange={(e) => set("status", e.target.value)} aria-label="Status">
          {STATUSES.map((s) => <option key={s} value={s}>{s ? (s[0] + s.slice(1).toLowerCase()).replace(/_/g, " ") : "All statuses"}</option>)}
        </select>
        <select className="h-9 rounded-md border bg-card px-3 text-sm" value={sp.get("propertyId") ?? ""} onChange={(e) => set("propertyId", e.target.value)} aria-label="Property">
          <option value="">All properties</option>
          {props?.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <select className="h-9 rounded-md border bg-card px-3 text-sm" value={sp.get("when") ?? "all"} onChange={(e) => set("when", e.target.value === "all" ? "" : e.target.value)} aria-label="When">
          <option value="all">Any time</option>
          <option value="upcoming">Upcoming & current</option>
          <option value="past">Past</option>
        </select>
        <Button type="submit" variant="secondary">Search</Button>
      </form>

      <ErrorNote>{error}</ErrorNote>
      {loading && !data ? (
        <Loading />
      ) : data && data.items.length === 0 ? (
        <p className="rounded-xl border border-dashed bg-card p-10 text-center text-sm text-muted-foreground">No bookings match.</p>
      ) : data ? (
        <div className="overflow-hidden rounded-xl border bg-card">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Reference</TableHead>
                <TableHead>Guest</TableHead>
                <TableHead>Property</TableHead>
                <TableHead>Dates</TableHead>
                <TableHead className="text-right">Total</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Payment</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.items.map((b) => (
                <TableRow key={b.id} className="cursor-pointer" onClick={() => router.push(`/admin/bookings/${b.id}`)}>
                  <TableCell className="font-mono text-xs"><Link href={`/admin/bookings/${b.id}`} className="hover:text-primary">{b.reference}</Link></TableCell>
                  <TableCell>
                    <span className="block font-medium">{b.guestName}</span>
                    <span className="block text-xs text-muted-foreground">{b.guestPhone}</span>
                  </TableCell>
                  <TableCell className="text-sm">{b.propertyName}</TableCell>
                  <TableCell className="text-sm">
                    {fmtDate(b.checkIn, { day: "numeric", month: "short" })} – {fmtDate(b.checkOut)}
                    <span className="block text-xs text-muted-foreground">{b.nights} night{b.nights === 1 ? "" : "s"} · {b.guests} guest{b.guests === 1 ? "" : "s"}</span>
                  </TableCell>
                  <TableCell className="text-right text-sm">{formatBDT(b.totalAmount)}</TableCell>
                  <TableCell><StatusBadge s={b.status} /></TableCell>
                  <TableCell><StatusBadge s={b.paymentStatus} /></TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      ) : null}

      {data && pages > 1 && (
        <div className="mt-4 flex items-center justify-between text-sm">
          <p className="text-muted-foreground">{data.total} bookings · page {page} of {pages}</p>
          <div className="flex gap-2">
            <Button variant="outline" size="sm" disabled={page <= 1} onClick={() => set("page", String(page - 1))}>Previous</Button>
            <Button variant="outline" size="sm" disabled={page >= pages} onClick={() => set("page", String(page + 1))}>Next</Button>
          </div>
        </div>
      )}
    </>
  );
}
