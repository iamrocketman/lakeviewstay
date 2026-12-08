"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { ChevronLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { ErrorNote, FieldError, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";

export default function NewBookingPage() {
  const router = useRouter();
  const { data: props } = useLoad<Schemas["AdminPropertyListItem"][]>("/api/admin/properties");
  const act = useAction();
  const e = act.fieldErrors;

  async function submit(ev: React.FormEvent<HTMLFormElement>) {
    ev.preventDefault();
    const f = new FormData(ev.currentTarget);
    const b = await act.run("create", () =>
      api<Schemas["Booking"]>("/api/admin/bookings", {
        json: {
          propertyId: f.get("propertyId"),
          checkIn: f.get("checkIn"),
          checkOut: f.get("checkOut"),
          guests: Number(f.get("guests")),
          guestName: f.get("guestName"),
          guestEmail: f.get("guestEmail"),
          guestPhone: f.get("guestPhone"),
          internalNotes: f.get("internalNotes") || null,
        },
      }),
    );
    if (b) router.push(`/admin/bookings/${b.id}`);
  }

  return (
    <div className="max-w-2xl">
      <Link href="/admin/bookings" className="mb-3 inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"><ChevronLeft className="size-4" /> Bookings</Link>
      <PageHeader title="New booking" description="For bookings taken by phone or in person. Created as CONFIRMED after the same availability checks as website requests." />
      <Card>
        <CardContent>
          <form onSubmit={submit} className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="p">Property</Label>
              <select id="p" name="propertyId" required className="h-9 w-full rounded-md border bg-card px-3 text-sm">
                {props?.map((p) => <option key={p.id} value={p.id}>{p.name}{p.status !== "ACTIVE" ? " (inactive)" : ""}</option>)}
              </select>
            </div>
            <div className="space-y-1.5"><Label htmlFor="ci">Check-in</Label><Input id="ci" name="checkIn" type="date" required /><FieldError e={e} name="checkIn" /></div>
            <div className="space-y-1.5"><Label htmlFor="co">Check-out</Label><Input id="co" name="checkOut" type="date" required /><FieldError e={e} name="checkOut" /></div>
            <div className="space-y-1.5"><Label htmlFor="g">Guests</Label><Input id="g" name="guests" type="number" min={1} defaultValue={1} required /><FieldError e={e} name="guests" /></div>
            <div className="space-y-1.5"><Label htmlFor="n">Guest name</Label><Input id="n" name="guestName" required /><FieldError e={e} name="guestName" /></div>
            <div className="space-y-1.5"><Label htmlFor="em">Email</Label><Input id="em" name="guestEmail" type="email" required /><FieldError e={e} name="guestEmail" /></div>
            <div className="space-y-1.5"><Label htmlFor="ph">Phone</Label><Input id="ph" name="guestPhone" required /><FieldError e={e} name="guestPhone" /></div>
            <div className="space-y-1.5 sm:col-span-2"><Label htmlFor="nt">Internal notes</Label><Textarea id="nt" name="internalNotes" rows={3} /></div>
            <div className="sm:col-span-2 space-y-3">
              <ErrorNote>{act.error}</ErrorNote>
              <Button disabled={act.busy === "create"}>{act.busy ? "Checking availability…" : "Create confirmed booking"}</Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
