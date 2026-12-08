"use client";

import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { ErrorNote, fmtDateTime, Loading, PageHeader, useLoad } from "@/components/admin/kit";
import type { Schemas } from "@/lib/client";

export default function AuditPage() {
  const { data, error } = useLoad<Schemas["AuditDto"][]>("/api/admin/audit-logs?limit=200");
  return (
    <>
      <PageHeader title="Audit log" description="Recent sign-ins and changes (newest first)." />
      <ErrorNote>{error}</ErrorNote>
      {!data ? <Loading /> : (
        <div className="overflow-hidden rounded-xl border bg-card">
          <Table>
            <TableHeader><TableRow><TableHead>When</TableHead><TableHead>Who</TableHead><TableHead>Action</TableHead><TableHead>Details</TableHead></TableRow></TableHeader>
            <TableBody>
              {data.map((a) => (
                <TableRow key={a.id}>
                  <TableCell className="whitespace-nowrap text-xs">{fmtDateTime(a.createdAt)}</TableCell>
                  <TableCell className="text-xs">{a.userEmail ?? "guest / system"}{a.ip ? <span className="block text-muted-foreground">{a.ip}</span> : null}</TableCell>
                  <TableCell className="font-mono text-xs">{a.action}</TableCell>
                  <TableCell className="max-w-md truncate font-mono text-xs text-muted-foreground">{a.entityType}{a.entityId ? ` ${a.entityId.slice(0, 8)}` : ""} {a.details ? JSON.stringify(a.details) : ""}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
    </>
  );
}
