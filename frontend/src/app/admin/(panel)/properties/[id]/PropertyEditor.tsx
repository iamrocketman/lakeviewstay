"use client";

import Image from "next/image";
import Link from "next/link";
import { useState } from "react";
import { ArrowDown, ArrowUp, CalendarSync, ChevronLeft, Copy, ExternalLink, ImagePlus, KeyRound, Pause, Play, RefreshCw, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ErrorNote, FieldError, fmtDateTime, Loading, PageHeader, StatusBadge, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";
import { cn } from "@/lib/utils";
import { PropertyForm } from "../PropertyForm";

type P = Schemas["AdminProperty"];
const TABS = ["Details", "Photos", "Calendar sync"] as const;

export function PropertyEditor({ id }: { id: string }) {
  const { data, error, setData, reload } = useLoad<P>(`/api/admin/properties/${id}`);
  const [tab, setTab] = useState<(typeof TABS)[number]>("Details");
  const [saved, setSaved] = useState(false);
  if (error) return <ErrorNote>{error}</ErrorNote>;
  if (!data) return <Loading />;
  return (
    <div className="max-w-5xl">
      <Link href="/admin/properties" className="mb-3 inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"><ChevronLeft className="size-4" /> Properties</Link>
      <PageHeader title={data.name} description={`/${data.slug}`}>
        <StatusBadge s={data.status} className="h-7 px-3" />
        <Button variant="outline" asChild><a href={`/properties/${data.slug}`} target="_blank"><ExternalLink /> View page</a></Button>
      </PageHeader>
      {data.isPlaceholder && <p className="mb-4 rounded-lg border border-amber-300 bg-amber-50 p-3 text-sm text-amber-900">This property still contains placeholder content. Replace the text, set a price, upload real photos and untick “Placeholder”.</p>}
      <div className="mb-6 flex gap-1 border-b" role="tablist">
        {TABS.map((t) => (
          <button key={t} role="tab" aria-selected={tab === t} onClick={() => setTab(t)}
            className={cn("-mb-px border-b-2 px-4 py-2 text-sm font-medium", tab === t ? "border-primary text-primary" : "border-transparent text-muted-foreground hover:text-foreground")}>
            {t}{t === "Photos" ? ` (${data.images.length})` : t === "Calendar sync" ? ` (${data.calendars.length})` : ""}
          </button>
        ))}
      </div>
      {saved && tab === "Details" && <p className="mb-4 rounded-lg bg-emerald-50 p-3 text-sm text-emerald-900" role="status">Saved.</p>}
      {tab === "Details" && <PropertyForm initial={data} amenityIds={data.amenities.map((a) => a.id)} onSaved={(p) => { setData(p); setSaved(true); }} />}
      {tab === "Photos" && <Photos p={data} reload={reload} />}
      {tab === "Calendar sync" && <Calendars p={data} reload={reload} setData={setData} />}
    </div>
  );
}

function Photos({ p, reload }: { p: P; reload: () => void }) {
  const act = useAction();
  const [alt, setAlt] = useState("");
  async function upload(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const fd = new FormData(form);
    if (!(fd.getAll("files") as File[]).some((f) => f.size > 0)) return act.setError("Choose at least one photo");
    if (await act.run("upload", () => api(`/api/admin/properties/${p.id}/images`, { form: fd }))) {
      form.reset();
      setAlt("");
      reload();
    }
  }
  async function move(i: number, d: number) {
    const ids = p.images.map((x) => x.id);
    const j = i + d;
    if (j < 0 || j >= ids.length) return;
    [ids[i], ids[j]] = [ids[j], ids[i]];
    if (await act.run("order", () => api(`/api/admin/properties/${p.id}/images/order`, { method: "PUT", json: { ids } }))) reload();
  }
  async function remove(id: string) {
    if (!confirm("Delete this photo?")) return;
    if (await act.run("del", () => api(`/api/admin/images/${id}`, { method: "DELETE" }))) reload();
  }
  async function saveAlt(id: string, value: string) {
    await act.run("alt", () => api(`/api/admin/images/${id}`, { method: "PATCH", json: { alt: value } }));
  }
  return (
    <div className="space-y-6">
      <Card>
        <CardHeader><CardTitle>Upload photos</CardTitle></CardHeader>
        <CardContent>
          <form onSubmit={upload} className="flex flex-wrap items-end gap-3">
            <div className="space-y-1.5"><Label htmlFor="files">JPEG, PNG or WebP · max 8 MB each · up to 20 at once</Label><Input id="files" name="files" type="file" accept="image/jpeg,image/png,image/webp" multiple className="w-80" /></div>
            <div className="min-w-60 flex-1 space-y-1.5"><Label htmlFor="alt">Description (for accessibility & SEO)</Label><Input id="alt" name="alt" value={alt} onChange={(e) => setAlt(e.target.value)} placeholder="e.g. Living room with sofa and balcony" /></div>
            <Button disabled={act.busy === "upload"}><ImagePlus /> {act.busy === "upload" ? "Uploading…" : "Upload"}</Button>
          </form>
          <div className="mt-3"><ErrorNote>{act.error}</ErrorNote></div>
        </CardContent>
      </Card>
      {p.images.length === 0 ? <p className="text-sm text-muted-foreground">No photos yet. The website shows a “photos coming soon” placeholder — never stock photos.</p> : (
        <ul className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {p.images.map((img, i) => (
            <li key={img.id} className="overflow-hidden rounded-xl border bg-card">
              <div className="relative aspect-[4/3]"><Image src={img.url} alt={img.alt || ""} fill sizes="33vw" className="object-cover" />{i === 0 && <span className="absolute left-2 top-2 rounded bg-white/90 px-2 py-0.5 text-xs font-semibold">Cover</span>}</div>
              <div className="space-y-2 p-3">
                <Input defaultValue={img.alt} placeholder="Description" onBlur={(e) => e.target.value !== img.alt && saveAlt(img.id, e.target.value)} aria-label="Photo description" />
                <div className="flex gap-1">
                  <Button size="icon-sm" variant="outline" onClick={() => move(i, -1)} disabled={i === 0} aria-label="Move earlier"><ArrowUp /></Button>
                  <Button size="icon-sm" variant="outline" onClick={() => move(i, 1)} disabled={i === p.images.length - 1} aria-label="Move later"><ArrowDown /></Button>
                  <Button size="sm" variant="ghost" className="ml-auto" onClick={() => remove(img.id)}><Trash2 /> Delete</Button>
                </div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Calendars({ p, reload, setData }: { p: P; reload: () => void; setData: (p: P) => void }) {
  const act = useAction();
  const [result, setResult] = useState<string | null>(null);
  const [logsFor, setLogsFor] = useState<string | null>(null);
  const { data: logs } = useLoad<Schemas["SyncLogDto"][]>(logsFor ? `/api/admin/calendars/${logsFor}/logs` : null);
  const [copied, setCopied] = useState(false);

  function describe(r: Schemas["SyncResult"]) {
    return r.ok ? `Synced: ${r.added} added, ${r.updated} updated, ${r.removed} removed${r.conflicts ? `, ⚠ ${r.conflicts} overlap(s) with direct bookings` : ""}.` : `Sync failed: ${r.message ?? "unknown error"}. Existing imported dates were kept.`;
  }
  async function add(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    const r = await act.run("add", () => api<Schemas["SyncResult"]>(`/api/admin/properties/${p.id}/calendars`, { json: { url: f.get("url"), name: f.get("name") || null, provider: f.get("provider") } }));
    if (r && typeof r === "object") {
      form.reset();
      setResult(describe(r));
      reload();
    }
  }
  async function sync(id: string) {
    const r = await act.run(`sync-${id}`, () => api<Schemas["SyncResult"]>(`/api/admin/calendars/${id}/sync`, { json: {} }));
    if (r && typeof r === "object") {
      setResult(describe(r));
      reload();
    }
  }
  async function toggle(c: Schemas["CalendarDto"]) {
    if (await act.run("toggle", () => api(`/api/admin/calendars/${c.id}`, { method: "PATCH", json: { isActive: !c.isActive } }))) reload();
  }
  async function remove(id: string) {
    if (!confirm("Disconnect this calendar? Its imported dates will be removed from availability.")) return;
    if (await act.run("del", () => api(`/api/admin/calendars/${id}`, { method: "DELETE" }))) reload();
  }
  async function rotate() {
    if (!confirm("Create a new export link? The old link stops working and you must update it in Airbnb.")) return;
    const r = await act.run("rotate", () => api<P>(`/api/admin/properties/${p.id}/ical-token`, { json: {} }));
    if (r && typeof r === "object") setData(r);
  }

  return (
    <div className="space-y-6">
      <p className="rounded-lg bg-muted p-3 text-sm">
        iCal sync is <strong>not real-time</strong>: our server imports Airbnb every 30 minutes (and right before confirming a request), and Airbnb typically refreshes imported calendars every few hours. Confirm quickly and keep both calendars connected to minimise the double-booking window.
      </p>
      {result && <p className="rounded-lg border bg-card p-3 text-sm" role="status">{result}</p>}
      <ErrorNote>{act.error}</ErrorNote>

      <Card>
        <CardHeader><CardTitle>1 · Export to Airbnb</CardTitle></CardHeader>
        <CardContent className="space-y-3 text-sm">
          <p>In Airbnb: <em>Calendar → Availability → Connect calendars → Import calendar</em>, paste this link. It contains confirmed direct bookings and manual blocks (no guest details).</p>
          <div className="flex flex-wrap gap-2">
            <Input readOnly value={p.icalExportUrl} className="min-w-72 flex-1 font-mono text-xs" onFocus={(e) => e.target.select()} />
            <Button variant="outline" onClick={() => { navigator.clipboard.writeText(p.icalExportUrl); setCopied(true); setTimeout(() => setCopied(false), 2000); }}><Copy /> {copied ? "Copied" : "Copy"}</Button>
            <Button variant="ghost" onClick={rotate} disabled={act.busy === "rotate"}><KeyRound /> New link</Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader><CardTitle>2 · Import from Airbnb</CardTitle></CardHeader>
        <CardContent className="space-y-4">
          {p.calendars.length === 0 ? <p className="text-sm text-muted-foreground">No calendars connected.</p> : (
            <ul className="divide-y rounded-lg border">
              {p.calendars.map((c) => (
                <li key={c.id} className="space-y-2 p-3 text-sm">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-semibold">{c.name} <span className="font-normal text-muted-foreground">· {c.provider.replace("_", ".").toLowerCase()}</span>{!c.isActive && <span className="ml-2 rounded bg-zinc-200 px-1.5 text-xs">paused</span>}</span>
                    <span className="flex gap-1">
                      <Button size="sm" variant="outline" onClick={() => sync(c.id)} disabled={!!act.busy}><RefreshCw className={act.busy === `sync-${c.id}` ? "animate-spin" : ""} /> Sync now</Button>
                      <Button size="sm" variant="ghost" onClick={() => toggle(c)} aria-label={c.isActive ? "Pause" : "Resume"}>{c.isActive ? <Pause /> : <Play />}</Button>
                      <Button size="sm" variant="ghost" onClick={() => setLogsFor(logsFor === c.id ? null : c.id)}>Logs</Button>
                      <Button size="sm" variant="ghost" onClick={() => remove(c.id)} aria-label="Disconnect"><Trash2 /></Button>
                    </span>
                  </div>
                  <p className="break-all font-mono text-xs text-muted-foreground">{c.urlMasked}</p>
                  <p className="text-xs">
                    Last attempt: {fmtDateTime(c.lastSyncAt)} · Last success: {fmtDateTime(c.lastSuccessAt)} · {c.lastEventCount} event(s)
                  </p>
                  {c.lastError && <p className="rounded bg-accent p-2 text-xs text-accent-foreground">Last error: {c.lastError}</p>}
                  {logsFor === c.id && (
                    <ul className="max-h-60 overflow-auto rounded bg-muted p-2 text-xs">
                      {!logs ? <li>Loading…</li> : logs.length === 0 ? <li>No syncs yet.</li> : logs.map((l) => (
                        <li key={l.id} className={l.ok ? "" : "text-primary"}>
                          {fmtDateTime(l.startedAt)} · {l.trigger} · {l.ok ? `+${l.added} ~${l.updated} −${l.removed}${l.conflicts ? ` ⚠${l.conflicts}` : ""}` : `failed: ${l.message}`}
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          )}
          <form onSubmit={add} className="grid gap-3 rounded-lg border border-dashed p-3 sm:grid-cols-[1fr_160px_140px_auto] sm:items-end">
            <div className="space-y-1.5"><Label htmlFor="cu">Airbnb export link (https://…ics)</Label><Input id="cu" name="url" type="url" required placeholder="https://www.airbnb.com/calendar/ical/….ics?s=…" /><FieldError e={act.fieldErrors} name="url" /></div>
            <div className="space-y-1.5"><Label htmlFor="cn">Name</Label><Input id="cn" name="name" placeholder="Airbnb" /></div>
            <div className="space-y-1.5"><Label htmlFor="cp">Source</Label>
              <select id="cp" name="provider" className="h-9 w-full rounded-md border bg-card px-3 text-sm"><option value="AIRBNB">Airbnb</option><option value="BOOKING_COM">Booking.com</option><option value="OTHER">Other</option></select>
            </div>
            <Button disabled={act.busy === "add"}><CalendarSync /> Connect</Button>
          </form>
          <p className="text-xs text-muted-foreground">In Airbnb: <em>Calendar → Availability → Connect calendars → Export calendar</em>. The link is stored privately and only shown masked.</p>
        </CardContent>
      </Card>
    </div>
  );
}
