"use client";

import { useRouter } from "next/navigation";
import { Save, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { AmenityIcon } from "@/components/icons";
import { ErrorNote, FieldError, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";

type Row = Schemas["PropertyRow"];

const EMPTY: Partial<Row> = {
  status: "ACTIVE", city: "Dhaka", area: "Uttara", approxLocation: "Uttara, Dhaka", bedrooms: 1, beds: 1, bathrooms: 1, maxGuests: 2,
  nightlyPrice: 0, cleaningFee: 0, minNights: 1, maxNights: 30, checkInTime: "13:00", checkOutTime: "11:00", houseRules: [], sortOrder: 0,
};

function F({ label, name, e, children, hint, className }: { label: string; name: string; e: Record<string, string>; children: React.ReactNode; hint?: string; className?: string }) {
  return (
    <div className={`space-y-1.5 ${className ?? ""}`}>
      <Label htmlFor={`f-${name}`}>{label}</Label>
      {children}
      {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
      <FieldError e={e} name={name} />
    </div>
  );
}

export function PropertyForm({ initial, amenityIds, onSaved }: { initial?: Row; amenityIds?: string[]; onSaved?: (p: Schemas["AdminProperty"]) => void }) {
  const router = useRouter();
  const p = { ...EMPTY, ...initial };
  const { data: amenities } = useLoad<Schemas["AmenityDto"][]>("/api/admin/amenities");
  const act = useAction();
  const e = act.fieldErrors;

  async function submit(ev: React.FormEvent<HTMLFormElement>) {
    ev.preventDefault();
    const f = new FormData(ev.currentTarget);
    const s = (k: string) => String(f.get(k) ?? "");
    const n = (k: string) => Number(f.get(k) ?? 0);
    const opt = (k: string) => (s(k).trim() === "" ? null : Number(s(k)));
    const body = {
      name: s("name"), slug: s("slug"), status: s("status"), isPlaceholder: f.get("isPlaceholder") === "on", isFeatured: f.get("isFeatured") === "on",
      summary: s("summary"), description: s("description"), addressLine: s("addressLine"), approxLocation: s("approxLocation"), area: s("area"), city: s("city"),
      latitude: opt("latitude"), longitude: opt("longitude"), bedrooms: n("bedrooms"), beds: n("beds"), bathrooms: n("bathrooms"), maxGuests: n("maxGuests"), sizeSqft: opt("sizeSqft"),
      nightlyPrice: n("nightlyPrice"), cleaningFee: n("cleaningFee"), minNights: n("minNights"), maxNights: n("maxNights"),
      checkInTime: s("checkInTime"), checkOutTime: s("checkOutTime"), houseRules: s("houseRules").split("\n").map((r) => r.trim()).filter(Boolean),
      sortOrder: n("sortOrder"), amenityIds: f.getAll("amenity").map(String),
    };
    const r = await act.run("save", () =>
      initial ? api<Schemas["AdminProperty"]>(`/api/admin/properties/${initial.id}`, { method: "PUT", json: body }) : api<Schemas["AdminProperty"]>("/api/admin/properties", { json: body }),
    );
    if (r && typeof r === "object") {
      if (!initial) router.replace(`/admin/properties/${r.id}`);
      else onSaved?.(r);
    }
  }

  async function remove() {
    if (!initial || !confirm(`Delete "${initial.name}" permanently? This is only possible when it has no bookings.`)) return;
    if (await act.run("delete", () => api(`/api/admin/properties/${initial.id}`, { method: "DELETE" }))) router.replace("/admin/properties");
  }

  const selected = new Set(amenityIds ?? []);
  return (
    <form onSubmit={submit} className="space-y-6" key={initial?.id ?? "new"}>
      <Card>
        <CardHeader><CardTitle>Listing</CardTitle></CardHeader>
        <CardContent className="grid gap-4 md:grid-cols-2">
          <F label="Name" name="name" e={e}><Input id="f-name" name="name" defaultValue={p.name} required /></F>
          <F label="URL slug" name="slug" e={e} hint="Used in the page address: /properties/your-slug"><Input id="f-slug" name="slug" defaultValue={p.slug} required pattern="[a-z0-9]+(-[a-z0-9]+)*" /></F>
          <F label="Status" name="status" e={e} hint="Inactive properties are hidden from the website">
            <select id="f-status" name="status" defaultValue={p.status} className="h-9 w-full rounded-md border bg-card px-3 text-sm"><option value="ACTIVE">Active</option><option value="INACTIVE">Inactive</option></select>
          </F>
          <div className="flex flex-col justify-center gap-2 text-sm">
            <label className="flex items-center gap-2"><input type="checkbox" name="isFeatured" defaultChecked={p.isFeatured} className="size-4 accent-primary" /> Featured on homepage</label>
            <label className="flex items-center gap-2"><input type="checkbox" name="isPlaceholder" defaultChecked={p.isPlaceholder} className="size-4 accent-primary" /> Placeholder (details not final — hidden from search engines)</label>
          </div>
          <F label="Short summary" name="summary" e={e} className="md:col-span-2"><Input id="f-summary" name="summary" defaultValue={p.summary} maxLength={300} /></F>
          <F label="Description" name="description" e={e} className="md:col-span-2"><Textarea id="f-description" name="description" defaultValue={p.description} rows={6} maxLength={8000} /></F>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle>Location</CardTitle></CardHeader>
        <CardContent className="grid gap-4 md:grid-cols-2">
          <F label="Public location" name="approxLocation" e={e} hint="Shown publicly, e.g. “Sector 7, Uttara, Dhaka”"><Input id="f-approxLocation" name="approxLocation" defaultValue={p.approxLocation} /></F>
          <F label="Exact address (private)" name="addressLine" e={e} hint="Never shown on the website; for your records and confirmation messages"><Input id="f-addressLine" name="addressLine" defaultValue={p.addressLine} /></F>
          <F label="Area" name="area" e={e}><Input id="f-area" name="area" defaultValue={p.area} /></F>
          <F label="City" name="city" e={e}><Input id="f-city" name="city" defaultValue={p.city} /></F>
          <F label="Map latitude" name="latitude" e={e} hint="Optional — approximate is fine (shown publicly on the map)"><Input id="f-latitude" name="latitude" type="number" step="any" defaultValue={p.latitude ?? ""} /></F>
          <F label="Map longitude" name="longitude" e={e}><Input id="f-longitude" name="longitude" type="number" step="any" defaultValue={p.longitude ?? ""} /></F>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle>Capacity, price & rules</CardTitle></CardHeader>
        <CardContent className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          <F label="Bedrooms" name="bedrooms" e={e}><Input id="f-bedrooms" name="bedrooms" type="number" min={0} defaultValue={p.bedrooms} /></F>
          <F label="Beds" name="beds" e={e}><Input id="f-beds" name="beds" type="number" min={0} defaultValue={p.beds} /></F>
          <F label="Bathrooms" name="bathrooms" e={e}><Input id="f-bathrooms" name="bathrooms" type="number" min={0} defaultValue={p.bathrooms} /></F>
          <F label="Max guests" name="maxGuests" e={e}><Input id="f-maxGuests" name="maxGuests" type="number" min={1} defaultValue={p.maxGuests} /></F>
          <F label="Size (sq ft)" name="sizeSqft" e={e} hint="Optional"><Input id="f-sizeSqft" name="sizeSqft" type="number" min={50} placeholder="e.g. 1200" defaultValue={p.sizeSqft ?? ""} /></F>
          <F label="Nightly price (BDT)" name="nightlyPrice" e={e} hint="0 = not bookable online"><Input id="f-nightlyPrice" name="nightlyPrice" type="number" min={0} defaultValue={p.nightlyPrice} /></F>
          <F label="Cleaning fee (BDT)" name="cleaningFee" e={e}><Input id="f-cleaningFee" name="cleaningFee" type="number" min={0} defaultValue={p.cleaningFee} /></F>
          <F label="Minimum nights" name="minNights" e={e}><Input id="f-minNights" name="minNights" type="number" min={1} defaultValue={p.minNights} /></F>
          <F label="Maximum nights" name="maxNights" e={e}><Input id="f-maxNights" name="maxNights" type="number" min={1} defaultValue={p.maxNights} /></F>
          <F label="Check-in from" name="checkInTime" e={e}><Input id="f-checkInTime" name="checkInTime" type="time" defaultValue={p.checkInTime} /></F>
          <F label="Check-out by" name="checkOutTime" e={e}><Input id="f-checkOutTime" name="checkOutTime" type="time" defaultValue={p.checkOutTime} /></F>
          <F label="Sort order" name="sortOrder" e={e}><Input id="f-sortOrder" name="sortOrder" type="number" min={0} defaultValue={p.sortOrder} /></F>
          <F label="House rules (one per line)" name="houseRules" e={e} className="sm:col-span-2 lg:col-span-4"><Textarea id="f-houseRules" name="houseRules" rows={5} defaultValue={(p.houseRules ?? []).join("\n")} /></F>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle>Amenities</CardTitle></CardHeader>
        <CardContent>
          <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
            {amenities?.map((a) => (
              <label key={a.id} className="flex items-center gap-2 rounded-lg border px-3 py-2 text-sm">
                <input type="checkbox" name="amenity" value={a.id} defaultChecked={selected.has(a.id)} className="size-4 accent-primary" />
                <AmenityIcon name={a.icon} className="size-4 text-primary" /> {a.name}
              </label>
            ))}
          </div>
        </CardContent>
      </Card>

      <div className="sticky bottom-0 -mx-4 flex flex-wrap items-center gap-3 border-t bg-background/95 px-4 py-3 backdrop-blur md:-mx-8 md:px-8">
        <Button disabled={act.busy === "save"}><Save /> {initial ? "Save changes" : "Create property"}</Button>
        {initial && <Button type="button" variant="ghost" onClick={remove} disabled={!!act.busy}><Trash2 /> Delete</Button>}
        <div className="flex-1"><ErrorNote>{act.error}</ErrorNote></div>
      </div>
    </form>
  );
}
