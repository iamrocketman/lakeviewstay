"use client";

import { useCallback, useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { api, ClientApiError } from "@/lib/client";
import { cn } from "@/lib/utils";

export { formatBDT } from "@/lib/pricing";

/** Fetch JSON from the API and keep it in state; `reload` refetches (stale data stays visible). */
export function useLoad<T>(path: string | null) {
  const [tick, setTick] = useState(0);
  const key = path ? `${tick}:${path}` : null;
  const [res, setRes] = useState<{ key: string | null; data: T | null; error: string | null }>({ key: null, data: null, error: null });
  useEffect(() => {
    if (!path || !key) return;
    let alive = true;
    api<T>(path).then(
      (data) => alive && setRes({ key, data, error: null }),
      (e) => alive && setRes((r) => ({ key, data: r.data, error: e instanceof Error ? e.message : "Failed to load" })),
    );
    return () => {
      alive = false;
    };
  }, [path, key]);
  const reload = useCallback(() => setTick((t) => t + 1), []);
  const setData = useCallback((data: T) => setRes((r) => ({ ...r, data })), []);
  return { data: res.data, error: res.error, loading: !!key && res.key !== key, reload, setData };
}

/**
 * Run an action, tracking busy state and error message. Resolves to the action's value
 * (or `true` when it has none, e.g. a 204 response) on success and `undefined` on failure.
 */
export function useAction() {
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});
  const run = useCallback(async <T,>(key: string, fn: () => Promise<T>): Promise<T | undefined> => {
    setBusy(key);
    setError(null);
    setFieldErrors({});
    try {
      const v = await fn();
      return (v ?? true) as T;
    } catch (e) {
      if (e instanceof ClientApiError) {
        setError(e.message);
        setFieldErrors(e.errors);
      } else setError("Something went wrong");
      return undefined;
    } finally {
      setBusy(null);
    }
  }, []);
  return { busy, error, fieldErrors, run, setError };
}

export function PageHeader({ title, description, children }: { title: string; description?: string; children?: React.ReactNode }) {
  return (
    <div className="mb-6 flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 className="text-2xl font-extrabold md:text-3xl">{title}</h1>
        {description && <p className="mt-1 text-sm text-muted-foreground">{description}</p>}
      </div>
      {children && <div className="flex flex-wrap gap-2">{children}</div>}
    </div>
  );
}

export function Loading({ label = "Loading…" }: { label?: string }) {
  return (
    <p className="flex items-center gap-2 py-10 text-sm text-muted-foreground">
      <Loader2 className="size-4 animate-spin" /> {label}
    </p>
  );
}

export function ErrorNote({ children }: { children: React.ReactNode }) {
  if (!children) return null;
  return (
    <p role="alert" className="rounded-lg bg-accent p-3 text-sm font-medium text-accent-foreground">
      {children}
    </p>
  );
}

export function FieldError({ e, name }: { e: Record<string, string>; name: string }) {
  return e[name] ? <p className="mt-1 text-xs text-primary">{e[name]}</p> : null;
}

const STATUS_CLS: Record<string, string> = {
  PENDING_APPROVAL: "bg-amber-100 text-amber-900",
  AWAITING_PAYMENT: "bg-orange-100 text-orange-900",
  PAYMENT_SUBMITTED: "bg-sky-100 text-sky-900",
  REJECTED: "bg-zinc-200 text-zinc-700",
  SUBMITTED: "bg-sky-100 text-sky-900",
  VERIFIED: "bg-emerald-100 text-emerald-900",
  CONFIRMED: "bg-emerald-100 text-emerald-900",
  CANCELLED: "bg-zinc-200 text-zinc-700 line-through",
  COMPLETED: "bg-sky-100 text-sky-900",
  UNPAID: "bg-zinc-100 text-zinc-700",
  PARTIALLY_PAID: "bg-amber-100 text-amber-900",
  PAID: "bg-emerald-100 text-emerald-900",
  REFUNDED: "bg-zinc-200 text-zinc-700",
  ACTIVE: "bg-emerald-100 text-emerald-900",
  INACTIVE: "bg-zinc-200 text-zinc-700",
};

export function StatusBadge({ s, className }: { s: string; className?: string }) {
  return (
    <Badge variant="outline" className={cn("border-transparent font-semibold", STATUS_CLS[s] ?? "bg-muted", className)}>
      {s.replace(/_/g, " ").toLowerCase().replace(/^\w/, (c) => c.toUpperCase())}
    </Badge>
  );
}

export function fmtDate(iso: string, opts: Intl.DateTimeFormatOptions = { day: "numeric", month: "short", year: "numeric" }) {
  return new Intl.DateTimeFormat("en-GB", { ...opts, timeZone: "UTC" }).format(new Date(`${iso.slice(0, 10)}T00:00:00Z`));
}

export function fmtDateTime(iso: string | null | undefined) {
  if (!iso) return "—";
  return new Intl.DateTimeFormat("en-GB", { dateStyle: "medium", timeStyle: "short", timeZone: "Asia/Dhaka" }).format(new Date(iso));
}

export function Stat({ label, value, hint, tone }: { label: string; value: React.ReactNode; hint?: React.ReactNode; tone?: "warn" | "bad" }) {
  return (
    <div className={cn("rounded-xl border bg-card p-5", tone === "warn" && "border-amber-300 bg-amber-50", tone === "bad" && "border-primary/40 bg-accent")}>
      <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">{label}</p>
      <p className="mt-2 font-display text-3xl font-extrabold">{value}</p>
      {hint && <p className="mt-1 text-xs text-muted-foreground">{hint}</p>}
    </div>
  );
}
