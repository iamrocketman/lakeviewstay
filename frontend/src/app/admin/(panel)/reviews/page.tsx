"use client";

import { Star, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { ErrorNote, FieldError, fmtDate, Loading, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";

export default function ReviewsPage() {
  const { data, error, reload } = useLoad<Schemas["AdminReview"][]>("/api/admin/reviews");
  const { data: props } = useLoad<Schemas["AdminPropertyListItem"][]>("/api/admin/properties");
  const act = useAction();

  async function add(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    const ok = await act.run("add", () =>
      api("/api/admin/reviews", {
        json: { propertyId: f.get("propertyId") || null, guestName: f.get("guestName"), guestOrigin: f.get("guestOrigin") || null, rating: Number(f.get("rating")), comment: f.get("comment"), isPublished: f.get("isPublished") === "on" },
      }),
    );
    if (ok) {
      form.reset();
      reload();
    }
  }
  const toggle = async (r: Schemas["AdminReview"]) => (await act.run("t", () => api(`/api/admin/reviews/${r.id}`, { method: "PATCH", json: { isPublished: !r.isPublished } }))) && reload();
  const remove = async (id: string) => confirm("Delete this review?") && (await act.run("d", () => api(`/api/admin/reviews/${id}`, { method: "DELETE" }))) && reload();

  return (
    <div className="max-w-4xl">
      <PageHeader title="Reviews" description="Only add genuine reviews from real guests (with their permission). Only published reviews appear on the website." />
      <ErrorNote>{error || act.error}</ErrorNote>
      <Card className="mb-6">
        <CardHeader><CardTitle>Add a review</CardTitle></CardHeader>
        <CardContent>
          <form onSubmit={add} className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5"><Label htmlFor="rn">Guest name</Label><Input id="rn" name="guestName" required /><FieldError e={act.fieldErrors} name="guestName" /></div>
            <div className="space-y-1.5"><Label htmlFor="ro">From (optional)</Label><Input id="ro" name="guestOrigin" placeholder="e.g. London, UK" /></div>
            <div className="space-y-1.5"><Label htmlFor="rp">Property</Label>
              <select id="rp" name="propertyId" className="h-9 w-full rounded-md border bg-card px-3 text-sm"><option value="">General</option>{props?.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}</select>
            </div>
            <div className="space-y-1.5"><Label htmlFor="rr">Rating</Label>
              <select id="rr" name="rating" defaultValue="5" className="h-9 w-full rounded-md border bg-card px-3 text-sm">{[5, 4, 3, 2, 1].map((n) => <option key={n} value={n}>{n} star{n > 1 ? "s" : ""}</option>)}</select>
            </div>
            <div className="space-y-1.5 sm:col-span-2"><Label htmlFor="rc">Review</Label><Textarea id="rc" name="comment" rows={3} required /><FieldError e={act.fieldErrors} name="comment" /></div>
            <label className="flex items-center gap-2 text-sm"><input type="checkbox" name="isPublished" defaultChecked className="size-4 accent-primary" /> Publish now</label>
            <div className="sm:text-right"><Button disabled={act.busy === "add"}>Add review</Button></div>
          </form>
        </CardContent>
      </Card>
      {!data ? <Loading /> : data.length === 0 ? <p className="text-sm text-muted-foreground">No reviews yet.</p> : (
        <ul className="space-y-3">
          {data.map((r) => (
            <li key={r.id} className="rounded-xl border bg-card p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="text-sm"><span className="font-semibold">{r.guestName}</span>{r.guestOrigin && ` · ${r.guestOrigin}`} · {r.propertyName ?? "General"} · {fmtDate(r.createdAt)}</p>
                <span className="flex items-center gap-1">
                  <span className="flex text-primary" aria-label={`${r.rating} stars`}>{Array.from({ length: r.rating }, (_, i) => <Star key={i} className="size-3.5 fill-current" />)}</span>
                  <Button size="sm" variant={r.isPublished ? "outline" : "default"} onClick={() => toggle(r)}>{r.isPublished ? "Unpublish" : "Publish"}</Button>
                  <Button size="icon-sm" variant="ghost" onClick={() => remove(r.id)} aria-label="Delete"><Trash2 /></Button>
                </span>
              </div>
              <p className="mt-2 text-sm text-muted-foreground">“{r.comment}”</p>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
