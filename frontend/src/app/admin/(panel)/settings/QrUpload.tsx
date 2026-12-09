"use client";

import { useRef } from "react";
import { ImageUp, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ErrorNote, useAction } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";

/** The bKash QR guests see on the payment page. Saved on its own (not with the form). */
export function QrUpload({ value, onChange }: { value: string | null; onChange: (s: Schemas["SettingsDto"]) => void }) {
  const act = useAction();
  const input = useRef<HTMLInputElement>(null);
  async function upload(file: File) {
    if (file.size > 2 * 1024 * 1024) return act.setError("The image is larger than 2 MB");
    const image = await new Promise<string>((res, rej) => {
      const r = new FileReader();
      r.onload = () => res(String(r.result));
      r.onerror = rej;
      r.readAsDataURL(file);
    });
    const s = await act.run("qr", () => api<Schemas["SettingsDto"]>("/api/admin/settings/bkash-qr", { method: "PUT", json: { image } }));
    if (s) onChange(s);
  }
  async function remove() {
    const s = await act.run("qr", () => api<Schemas["SettingsDto"]>("/api/admin/settings/bkash-qr", { method: "PUT", json: { image: null } }));
    if (s) onChange(s);
  }
  return (
    <div className="mt-2 flex flex-wrap items-start gap-3 rounded-lg border p-3">
      {value ? (
        // eslint-disable-next-line @next/next/no-img-element -- data: URL from our own API
        <img src={value} alt="bKash QR" className="h-32 w-auto rounded border bg-white object-contain" />
      ) : (
        <div className="grid h-32 w-24 place-items-center rounded border border-dashed text-center text-xs text-muted-foreground">No QR yet</div>
      )}
      <div className="min-w-0 flex-1 space-y-2">
        <p className="text-sm font-medium">bKash QR (optional)</p>
        <p className="text-xs text-muted-foreground">Shown on the payment page with a Save button, for guests paying from another phone or a bank app. JPEG, PNG or WebP, up to 2 MB. Saved straight away.</p>
        <input ref={input} type="file" accept="image/jpeg,image/png,image/webp" className="hidden" onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ""; if (f) upload(f); }} />
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="sm" variant="outline" disabled={act.busy === "qr"} onClick={() => input.current?.click()}><ImageUp className="size-4" /> {value ? "Replace" : "Upload"} QR</Button>
          {value && <Button type="button" size="sm" variant="ghost" disabled={act.busy === "qr"} onClick={remove}><Trash2 className="size-4" /> Remove</Button>}
        </div>
        <ErrorNote>{act.error ?? act.fieldErrors.image}</ErrorNote>
      </div>
    </div>
  );
}
