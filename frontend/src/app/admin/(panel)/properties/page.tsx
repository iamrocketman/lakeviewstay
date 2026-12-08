"use client";

import Link from "next/link";
import { AlertTriangle, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { ErrorNote, fmtDateTime, formatBDT, Loading, PageHeader, StatusBadge, useLoad } from "@/components/admin/kit";
import type { Schemas } from "@/lib/client";

export default function PropertiesPage() {
  const { data, error } = useLoad<Schemas["AdminPropertyListItem"][]>("/api/admin/properties");
  return (
    <>
      <PageHeader title="Properties" description="Apartments, photos, prices and Airbnb calendar connections.">
        <Button asChild><Link href="/admin/properties/new"><Plus /> Add property</Link></Button>
      </PageHeader>
      <ErrorNote>{error}</ErrorNote>
      {!data ? <Loading /> : (
        <div className="overflow-hidden rounded-xl border bg-card">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Property</TableHead>
                <TableHead>Status</TableHead>
                <TableHead className="text-right">Nightly</TableHead>
                <TableHead>Photos</TableHead>
                <TableHead>Airbnb sync</TableHead>
                <TableHead className="text-right">Upcoming</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.map((p) => (
                <TableRow key={p.id}>
                  <TableCell>
                    <Link href={`/admin/properties/${p.id}`} className="font-semibold hover:text-primary">{p.name}</Link>
                    <span className="block text-xs text-muted-foreground">/{p.slug}</span>
                    {p.isPlaceholder && <span className="mt-1 inline-block rounded bg-amber-100 px-1.5 text-xs text-amber-900">Placeholder — edit before launch</span>}
                  </TableCell>
                  <TableCell><StatusBadge s={p.status} /></TableCell>
                  <TableCell className="text-right">{p.nightlyPrice > 0 ? formatBDT(p.nightlyPrice) : <span className="text-xs text-amber-700">Not set (not bookable)</span>}</TableCell>
                  <TableCell>{p.imageCount}</TableCell>
                  <TableCell className="text-sm">
                    {p.calendarCount === 0 ? <span className="text-muted-foreground">Not connected</span> : p.calendarsWithErrors > 0 ? (
                      <span className="flex items-center gap-1 text-primary"><AlertTriangle className="size-4" /> {p.calendarsWithErrors} failing</span>
                    ) : <span>OK · {fmtDateTime(p.lastCalendarSuccess)}</span>}
                  </TableCell>
                  <TableCell className="text-right">{p.upcomingBookings}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
    </>
  );
}
