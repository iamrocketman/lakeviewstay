"use client";

import Link from "next/link";
import { useState } from "react";
import { AlertTriangle, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { ErrorNote, fmtDate, fmtDateTime, formatBDT, Loading, PageHeader, Stat, StatusBadge, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";

type D = Schemas["Dashboard"];
type Item = Schemas["BookingListItem"];

function List({ title, items, dateKey, empty }: { title: string; items: Item[]; dateKey: "checkIn" | "checkOut" | "createdAt"; empty: string }) {
  return (
    <Card>
      <CardHeader><CardTitle>{title}</CardTitle></CardHeader>
      <CardContent>
        {items.length === 0 ? (
          <p className="text-sm text-muted-foreground">{empty}</p>
        ) : (
          <ul className="divide-y">
            {items.map((b) => (
              <li key={b.id}>
                <Link href={`/admin/bookings/${b.id}`} className="flex items-center justify-between gap-3 py-2.5 text-sm hover:text-primary">
                  <span className="min-w-0">
                    <span className="block truncate font-semibold">{b.guestName}</span>
                    <span className="block truncate text-xs text-muted-foreground">{b.propertyName} · {fmtDate(b.checkIn, { day: "numeric", month: "short" })} – {fmtDate(b.checkOut, { day: "numeric", month: "short" })}</span>
                  </span>
                  <span className="shrink-0 text-right text-xs">
                    {dateKey === "createdAt" ? fmtDateTime(b.createdAt) : fmtDate(b[dateKey], { weekday: "short", day: "numeric", month: "short" })}
                    <StatusBadge s={b.status} className="ml-2" />
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}

export function Dashboard() {
  const { data: d, error, reload } = useLoad<D>("/api/admin/dashboard");
  const act = useAction();
  const [syncMsg, setSyncMsg] = useState<string | null>(null);

  async function syncAll() {
    const r = await act.run("sync", () => api<Schemas["SyncResult"][]>("/api/admin/calendars/sync", { json: {} }));
    if (r) {
      const failed = r.filter((x) => !x.ok).length;
      setSyncMsg(r.length === 0 ? "No calendars connected yet." : `${r.length - failed} of ${r.length} calendar(s) synced${failed ? `, ${failed} failed` : ""}.`);
      reload();
    }
  }

  if (error) return <ErrorNote>{error}</ErrorNote>;
  if (!d) return <Loading />;
  return (
    <>
      <PageHeader title="Dashboard" description={`Today in Dhaka: ${fmtDate(d.today, { weekday: "long", day: "numeric", month: "long", year: "numeric" })}`}>
        <Button variant="outline" onClick={syncAll} disabled={act.busy === "sync"}>
          <RefreshCw className={act.busy === "sync" ? "animate-spin" : ""} /> Sync Airbnb calendars
        </Button>
        <Button asChild><Link href="/admin/bookings/new">New booking</Link></Button>
      </PageHeader>
      {syncMsg && <p className="mb-4 text-sm text-muted-foreground">{syncMsg}</p>}
      <ErrorNote>{act.error}</ErrorNote>

      {(d.calendarsWithErrors > 0 || d.staleCalendars > 0) && (
        <div className="mb-6 flex items-start gap-3 rounded-xl border border-amber-300 bg-amber-50 p-4 text-sm text-amber-900">
          <AlertTriangle className="mt-0.5 size-4 shrink-0" />
          <p>
            {d.calendarsWithErrors > 0 && <>{d.calendarsWithErrors} calendar(s) failed their last sync. </>}
            {d.staleCalendars > 0 && <>{d.staleCalendars} calendar(s) have not synced successfully in 6 hours. </>}
            Availability may be out of date — check <Link className="font-semibold underline" href="/admin/properties">Properties → Calendars</Link>.
          </p>
        </div>
      )}

      <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
        <Stat label="Pending requests" value={d.pendingRequests} tone={d.pendingRequests > 0 ? "warn" : undefined} hint={<Link className="underline" href="/admin/bookings?status=PENDING">Review requests</Link>} />
        <Stat label="Upcoming confirmed" value={d.confirmedUpcoming} hint={`${d.totalBookings} bookings in total`} />
        <Stat label="Revenue this month" value={formatBDT(d.monthlyRevenue)} hint="Confirmed & completed nights in this month" />
        <Stat label="Occupancy this month" value={`${Math.round(d.occupancyRate * 100)}%`} hint={`${d.activeProperties} of ${d.totalProperties} properties active`} />
      </div>
      <p className="mt-3 text-xs text-muted-foreground">Last successful calendar sync: {fmtDateTime(d.lastCalendarSync)}</p>

      <div className="mt-6 grid gap-6 xl:grid-cols-3">
        <List title="New requests" items={d.recentRequests} dateKey="createdAt" empty="No pending requests." />
        <List title="Check-ins (next 7 days)" items={d.upcomingCheckIns} dateKey="checkIn" empty="No check-ins this week." />
        <List title="Check-outs (next 7 days)" items={d.upcomingCheckOuts} dateKey="checkOut" empty="No check-outs this week." />
      </div>
    </>
  );
}
