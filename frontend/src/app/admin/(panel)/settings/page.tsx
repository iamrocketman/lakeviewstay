"use client";

import { useState } from "react";
import { Save } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ErrorNote, FieldError, Loading, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";
import { QrUpload } from "./QrUpload";

type S = Schemas["SettingsDto"];
const FIELDS: { k: Exclude<keyof S, "bkashQr">; label: string; hint?: string; type?: string }[] = [
  { k: "businessName", label: "Business name" },
  { k: "phone", label: "Phone (shown on the website)", hint: "e.g. +880 1XXX-XXXXXX" },
  { k: "whatsapp", label: "WhatsApp number", hint: "International format, digits only, e.g. 8801XXXXXXXXX. Leave empty to hide WhatsApp buttons." },
  { k: "email", label: "Public email", type: "email" },
  { k: "notificationEmail", label: "Notification email (new requests)", hint: "Requires RESEND_API_KEY on the API server", type: "email" },
  { k: "address", label: "Public address / area" },
  { k: "facebookUrl", label: "Facebook page URL", type: "url" },
  { k: "instagramUrl", label: "Instagram URL", type: "url" },
  { k: "bkashNumber", label: "bKash number guests pay to", hint: "Shown on the payment page after you approve a request. At least one of bKash or Nagad is needed to approve." },
  { k: "nagadNumber", label: "Nagad number guests pay to" },
  { k: "paymentInstructions", label: "Payment note for guests (optional)", hint: "e.g. Use Send Money and write your booking reference as the reference." },
];

export default function SettingsPage() {
  const { data, error, setData } = useLoad<S>("/api/admin/settings");
  const act = useAction();
  const [saved, setSaved] = useState(false);
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const body = Object.fromEntries(FIELDS.map(({ k }) => [k, String(f.get(k) ?? "")]));
    setSaved(false);
    if (await act.run("save", () => api("/api/admin/settings", { method: "PUT", json: body }))) setSaved(true);
  }
  return (
    <div className="max-w-2xl">
      <PageHeader title="Settings" description="Contact details shown across the website, and where guests send payment." />
      <ErrorNote>{error}</ErrorNote>
      {!data ? <Loading /> : (
        <Card>
          <CardContent>
            <form onSubmit={submit} className="space-y-4">
              {FIELDS.map(({ k, label, hint, type }) => (
                <div key={k} className="space-y-1.5">
                  <Label htmlFor={k}>{label}</Label>
                  <Input id={k} name={k} type={type ?? "text"} defaultValue={data[k]} />
                  {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
                  <FieldError e={act.fieldErrors} name={k} />
                  {k === "bkashNumber" && <QrUpload value={data.bkashQr ?? null} onChange={setData} />}
                </div>
              ))}
              <ErrorNote>{act.error}</ErrorNote>
              {saved && <p className="text-sm text-emerald-700" role="status">Saved.</p>}
              <Button disabled={act.busy === "save"}><Save /> Save settings</Button>
            </form>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
