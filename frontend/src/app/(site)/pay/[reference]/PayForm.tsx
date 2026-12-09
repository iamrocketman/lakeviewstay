"use client";

import { useEffect, useState } from "react";
import { useRouter } from "next/navigation";
import { Check, Copy, Download, Loader2, Send, TicketPercent, X } from "lucide-react";
import { api, ClientApiError, type Schemas } from "@/lib/client";
import { formatBDT } from "@/lib/pricing";

type PayInfo = Schemas["PayInfo"];

function useCountdown(until: string | null | undefined) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(id);
  }, []);
  if (!until) return null;
  const ms = Date.parse(until) - now;
  if (ms <= 0) return "time is up";
  const h = Math.floor(ms / 3_600_000);
  const m = Math.floor((ms % 3_600_000) / 60_000);
  return h > 0 ? `${h} h ${m} min left` : `${m} min left`;
}

function CopyNumber({ n }: { n: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(n);
          setDone(true);
          setTimeout(() => setDone(false), 1500);
        } catch {}
      }}
      className="btn btn-ghost btn-sm"
      aria-label={`Copy ${n}`}
    >
      {done ? <Check className="size-4" /> : <Copy className="size-4" />} {done ? "Copied" : "Copy"}
    </button>
  );
}

/** Optional coupon, applied before paying: the server works out the new amount. */
function Coupon({ info, token, onChange }: { info: PayInfo; token: string; onChange: (i: PayInfo) => void }) {
  const [open, setOpen] = useState(false);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function send(c: string | null) {
    setBusy(true);
    setError("");
    try {
      const next = await api<PayInfo>(`/api/pay/${encodeURIComponent(info.reference)}/coupon`, { json: { t: token || undefined, code: c } });
      onChange(next);
      setCode("");
      setOpen(false);
    } catch (err) {
      setError(err instanceof ClientApiError ? (err.errors.couponCode ?? err.message) : "Something went wrong. Please try again.");
    } finally {
      setBusy(false);
    }
  }
  if (info.couponCode)
    return (
      <div className="flex items-center gap-3 rounded-2xl bg-emerald-50 p-3 text-sm text-emerald-900">
        <TicketPercent className="size-5 shrink-0" aria-hidden />
        <p className="min-w-0 flex-1">
          Coupon <b className="font-mono">{info.couponCode}</b> applied: you save <b>{formatBDT(info.discountAmount)}</b>.
        </p>
        <button type="button" onClick={() => send(null)} disabled={busy} className="btn btn-ghost btn-sm" aria-label="Remove coupon">
          {busy ? <Loader2 className="size-4 animate-spin" /> : <X className="size-4" />} Remove
        </button>
      </div>
    );
  if (!open)
    return (
      <button type="button" onClick={() => setOpen(true)} className="flex items-center gap-2 text-sm font-semibold text-brand underline-offset-2 hover:underline">
        <TicketPercent className="size-4" aria-hidden /> Have a coupon code?
      </button>
    );
  return (
    <form
      className="card p-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (code.trim()) send(code);
      }}
    >
      <label className="label" htmlFor="coupon">Coupon code</label>
      <p className="mb-2 text-xs text-slate">Apply it before you send money, so you pay the new amount.</p>
      <div className="flex gap-2">
        <input id="coupon" value={code} onChange={(e) => setCode(e.target.value)} autoComplete="off" autoCapitalize="characters" maxLength={30} placeholder="e.g. EID10" className="field min-w-0 flex-1 font-mono uppercase placeholder:font-sans placeholder:normal-case" aria-invalid={!!error} />
        <button className="btn btn-primary shrink-0" disabled={busy || !code.trim()}>{busy ? <Loader2 className="size-4 animate-spin" /> : null} Apply</button>
      </div>
      {error && <p role="alert" className="mt-2 text-sm text-brand">{error}</p>}
    </form>
  );
}

export function PayForm({ info: initial, token }: { info: PayInfo; token: string }) {
  const router = useRouter();
  const [info, setInfo] = useState(initial);
  const wallets = [
    { id: "BKASH", name: "bKash", number: info.bkashNumber },
    { id: "NAGAD", name: "Nagad", number: info.nagadNumber },
  ].filter((w) => w.number);
  const [method, setMethod] = useState(wallets[0]?.id ?? "BKASH");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  const left = useCountdown(info.paymentExpiresAt);
  const chosen = wallets.find((w) => w.id === method);

  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    setPending(true);
    setErrors({});
    setError("");
    try {
      await api(`/api/pay/${encodeURIComponent(info.reference)}`, {
        json: { t: token || undefined, method, senderNumber: String(f.get("senderNumber") ?? ""), trxId: String(f.get("trxId") ?? "") },
      });
      window.location.reload();
    } catch (err) {
      if (err instanceof ClientApiError) {
        setErrors(err.errors);
        setError(err.code === "ALREADY_HANDLED" ? "This booking has already moved on. Refresh to see its status." : err.message);
      } else setError("Something went wrong. Please try again.");
      setPending(false);
    }
  }

  if (wallets.length === 0)
    return <p className="mt-6 rounded-2xl bg-amber-100 p-4 text-sm text-amber-900">Payment details are not set up yet. Please contact us and mention {info.reference}.</p>;

  return (
    <div className="mt-6 space-y-5">
      <Coupon
        info={info}
        token={token}
        onChange={(i) => {
          setInfo(i);
          router.refresh(); // the summary above comes from the server
        }}
      />

      <p className="rounded-2xl bg-amber-100 p-4 text-sm text-amber-900">
        We are holding these dates for you. Please pay <b>{formatBDT(info.depositAmount)}</b>
        {left ? ` (${left})` : ""}. If payment does not arrive in time, the dates are released.
      </p>

      <div>
        <p className="label">1. Choose how you pay</p>
        <div className="grid grid-cols-2 gap-2" role="radiogroup" aria-label="Payment method">
          {wallets.map((w) => (
            <button
              key={w.id}
              type="button"
              role="radio"
              aria-checked={method === w.id}
              onClick={() => setMethod(w.id)}
              className={`rounded-2xl border p-3 text-left font-semibold transition ${method === w.id ? "border-brand bg-brand/5 ring-2 ring-brand/30" : "border-line bg-white"}`}
            >
              {w.name}
            </button>
          ))}
        </div>
      </div>

      {chosen && (
        <div className="card p-4">
          <p className="label">2. Send Money in your {chosen.name} app</p>
          <div className="mt-1 flex items-center justify-between gap-3">
            <p className="font-mono text-xl font-bold tracking-wide">{chosen.number}</p>
            <CopyNumber n={chosen.number} />
          </div>
          <ol className="mt-3 list-decimal space-y-1 pl-5 text-sm text-charcoal/80">
            <li>Open the {chosen.name} app and tap <b>Send Money</b>.</li>
            <li>Paste the number above.</li>
            <li>Amount: <b>{formatBDT(info.depositAmount)}</b>. Reference: <b className="font-mono">{info.reference}</b></li>
            <li>Confirm with your PIN and keep the TrxID from the SMS.</li>
          </ol>
          {info.paymentInstructions && <p className="mt-2 text-sm text-charcoal/75">{info.paymentInstructions}</p>}
          {chosen.id === "BKASH" && info.bkashQr && (
            <div className="mt-4 flex flex-col items-center gap-2 border-t border-line pt-4 text-center">
              <p className="text-sm text-charcoal/75">Paying from another phone or a bank app? Scan this QR.</p>
              {/* eslint-disable-next-line @next/next/no-img-element -- data: URL from our API */}
              <img src={info.bkashQr} alt={`bKash QR for ${chosen.number}`} className="w-full max-w-[220px] rounded-xl border border-line bg-white" />
              <a href={info.bkashQr} download={`lakeview-bkash-${info.reference}.${info.bkashQr.startsWith("data:image/png") ? "png" : info.bkashQr.startsWith("data:image/webp") ? "webp" : "jpg"}`} className="btn btn-ghost btn-sm">
                <Download className="size-4" /> Save QR image
              </a>
            </div>
          )}
        </div>
      )}

      <form onSubmit={submit} className="card space-y-4 p-4" noValidate>
        <p className="label">3. Tell us about the payment</p>
        <div>
          <label className="label" htmlFor="sender">Number you sent from</label>
          <input id="sender" name="senderNumber" inputMode="tel" autoComplete="tel" required placeholder="01XXXXXXXXX" className="field" aria-invalid={!!errors.senderNumber} />
          {errors.senderNumber && <p className="mt-1 text-xs text-brand">{errors.senderNumber}</p>}
        </div>
        <div>
          <label className="label" htmlFor="trx">Transaction ID (TrxID)</label>
          <input id="trx" name="trxId" required autoComplete="off" autoCapitalize="characters" maxLength={30} placeholder="From your confirmation SMS" className="field font-mono uppercase placeholder:font-sans placeholder:normal-case" aria-invalid={!!errors.trxId} />
          {errors.trxId && <p className="mt-1 text-xs text-brand">{errors.trxId}</p>}
        </div>
        {error && <p role="alert" className="rounded-xl bg-brand-soft p-3 text-sm text-brand-dark">{error}</p>}
        <button className="btn btn-primary w-full" disabled={pending}>
          {pending ? <Loader2 className="size-4 animate-spin" /> : <Send className="size-4" />} I have paid
        </button>
        <p className="text-xs text-slate">We check every payment by hand. Your booking is confirmed once we verify it, and we will email you.</p>
      </form>
    </div>
  );
}
