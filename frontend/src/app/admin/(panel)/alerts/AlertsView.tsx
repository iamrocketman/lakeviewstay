"use client";

import Link from "next/link";
import { useState } from "react";
import { AlertTriangle, CalendarX2, CheckCircle2, Clock, MailWarning, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { ErrorNote, fmtDateTime, Loading, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { usePoll } from "../Inbox";
import { api, type Schemas } from "@/lib/client";
import { cn } from "@/lib/utils";

type Alert = Schemas["AlertDto"];

const KIND: Record<string, { label: string; icon: typeof AlertTriangle; help: string }> = {
  AIRBNB_CLASH: { label: "Possible double booking", icon: CalendarX2, help: "Airbnb shows a reservation over dates held for a website guest. Check Airbnb and the booking, then cancel or move one of them." },
  CALENDAR_SYNC_FAILING: { label: "Airbnb sync failing", icon: RefreshCw, help: "Airbnb dates have not been read for a while, so new Airbnb bookings may be missing. Check the calendar link in Properties." },
  NOTIFICATION_FAILED: { label: "Message not delivered", icon: MailWarning, help: "An email or notification failed 5 times. Contact the guest another way if it matters." },
  REQUEST_EXPIRED: { label: "Request expired", icon: Clock, help: "Nobody answered within 24 hours, so the guest was told we could not reply in time." },
};

export function AlertsView() {
  const [all, setAll] = useState(false);
  const list = useLoad<Alert[]>(`/api/admin/alerts${all ? "?all=true" : ""}`);
  usePoll(list.reload);
  const act = useAction();
  async function resolve(a: Alert) {
    // reload either way: a 409 means someone else resolved it
    await act.run(a.id, () => api<Alert>(`/api/admin/alerts/${a.id}/resolve`, { json: {} }));
    list.reload();
    window.dispatchEvent(new Event("admin:changed"));
  }
  const items = list.data ?? [];
  return (
    <div className="max-w-3xl">
      <PageHeader title="Alerts" description="Problems that need a person: possible double bookings, sync trouble and messages that could not be delivered.">
        <Button variant="outline" size="sm" onClick={() => setAll((x) => !x)}>{all ? "Open only" : "Show resolved"}</Button>
      </PageHeader>
      <ErrorNote>{act.error ?? list.error}</ErrorNote>
      {list.loading && !list.data ? (
        <Loading />
      ) : items.length === 0 ? (
        <Card><CardContent className="flex items-center gap-3 text-sm text-muted-foreground"><CheckCircle2 className="size-5 text-emerald-600" /> {all ? "No alerts yet." : "Nothing needs attention."}</CardContent></Card>
      ) : (
        <ul className="space-y-3">
          {items.map((a) => {
            const k = KIND[a.kind] ?? { label: a.kind, icon: AlertTriangle, help: "" };
            const Icon = k.icon;
            return (
              <li key={a.id}>
                <Card className={cn(a.resolvedAt && "opacity-70")}>
                  <CardContent className="space-y-3">
                    <div className="flex items-start gap-3">
                      <Icon className={cn("mt-0.5 size-5 shrink-0", a.resolvedAt ? "text-muted-foreground" : "text-primary")} />
                      <div className="min-w-0 flex-1">
                        <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">{k.label} · {fmtDateTime(a.createdAt)}</p>
                        <h2 className="font-bold">{a.title}</h2>
                        <p className="mt-1 break-words text-sm">{a.message}</p>
                        {k.help && !a.resolvedAt && <p className="mt-2 text-sm text-muted-foreground">{k.help}</p>}
                        {a.resolvedAt && <p className="mt-2 text-xs text-muted-foreground">Resolved {fmtDateTime(a.resolvedAt)}{a.resolvedBy ? ` by ${a.resolvedBy}` : ""}</p>}
                      </div>
                    </div>
                    {!a.resolvedAt && (
                      <div className="flex flex-wrap gap-2">
                        {a.bookingId && <Button asChild variant="outline" size="sm"><Link href={`/admin/bookings/${a.bookingId}`}>Open booking</Link></Button>}
                        <Button size="sm" onClick={() => resolve(a)} disabled={act.busy === a.id}><CheckCircle2 className="size-4" /> Mark resolved</Button>
                      </div>
                    )}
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
