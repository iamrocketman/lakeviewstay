"use client";

import { useEffect, useState } from "react";
import { Check, Copy, Link2, Loader2, MessageCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import { api, ClientApiError } from "@/lib/client";

/**
 * The guest's payment link, so the host can send it by WhatsApp or copy it (also useful when
 * email is not set up). The server only keeps a hash, so a link is shown when it is made
 * (approve, "not received", or "new link") and remembered for this browser tab only.
 */
const key = (id: string) => `lakeview-paylink:${id}`;

export function rememberPayLink(id: string, link: unknown) {
  if (typeof link === "string") sessionStorage.setItem(key(id), link);
  window.dispatchEvent(new Event("admin:paylink"));
}

function waNumber(phone?: string) {
  const d = (phone ?? "").replace(/\D/g, "");
  if (!d) return "";
  return d.startsWith("0") ? `88${d}` : d;
}

export function PayLinkBox({ id, reference, guestName, guestPhone }: { id: string; reference: string; guestName?: string; guestPhone?: string }) {
  const [link, setLink] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    const read = () => setLink(sessionStorage.getItem(key(id)));
    read();
    window.addEventListener("admin:paylink", read);
    return () => window.removeEventListener("admin:paylink", read);
  }, [id]);

  async function renew() {
    if (!confirm("Make a new payment link? The link already sent to the guest will stop working.")) return;
    setBusy(true);
    setError("");
    try {
      const r = await api<{ payLink: string }>(`/api/admin/bookings/${id}/pay-link`, { json: {} });
      rememberPayLink(id, r.payLink);
    } catch (e) {
      setError(e instanceof ClientApiError ? e.message : "Something went wrong");
    } finally {
      setBusy(false);
    }
  }

  if (!link)
    return (
      <div className="space-y-1">
        <Button variant="ghost" size="sm" className="h-auto px-0 text-xs text-muted-foreground" disabled={busy} onClick={renew}>
          {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Link2 className="size-3.5" />} Guest lost the link? Make a new one
        </Button>
        {error && <p className="text-xs text-destructive">{error}</p>}
      </div>
    );

  const first = guestName?.trim().split(/\s+/)[0] ?? "";
  const text = `Hello${first ? ` ${first}` : ""}, your Lakeview Stay booking ${reference} is approved. Please pay here within 6 hours: ${link}`;
  const wa = `https://wa.me/${waNumber(guestPhone)}?text=${encodeURIComponent(text)}`;
  return (
    <div className="space-y-2 rounded-lg border border-primary/30 bg-primary/5 p-3">
      <p className="text-xs font-semibold">Guest payment link</p>
      <p className="break-all font-mono text-xs">{link}</p>
      <div className="grid grid-cols-2 gap-2">
        <Button size="sm" variant="outline" onClick={async () => { await navigator.clipboard.writeText(link).catch(() => {}); setCopied(true); setTimeout(() => setCopied(false), 1500); }}>
          {copied ? <Check className="size-4" /> : <Copy className="size-4" />} {copied ? "Copied" : "Copy"}
        </Button>
        <Button size="sm" asChild><a href={wa} target="_blank" rel="noopener noreferrer"><MessageCircle className="size-4" /> WhatsApp</a></Button>
      </div>
    </div>
  );
}
