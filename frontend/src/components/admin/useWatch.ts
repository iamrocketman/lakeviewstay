"use client";
/**
 * Keeps the admin's waiting-work counts fresh (every 10s while visible, on focus, after
 * actions, and when a push arrives) and reports what is NEW since the last check, so the
 * page can chime and show a banner. Never fires on the first load.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { api, type Schemas } from "@/lib/client";

export type Counts = Schemas["Counts"];
export type News = { id: number; text: string; href: string };

const MUTE_KEY = "lakeview-admin-muted";

function newer(a?: string | null, b?: string | null) {
  return !!a && (!b || Date.parse(a) > Date.parse(b));
}

/** What rose between two snapshots, most urgent first. */
export function whatsNew(prev: Counts, next: Counts): Omit<News, "id"> | null {
  const req = next.pendingApproval > prev.pendingApproval || (next.pendingApproval > 0 && newer(next.latestRequestAt, prev.latestRequestAt));
  const pay = next.paymentsToVerify > prev.paymentsToVerify || (next.paymentsToVerify > 0 && newer(next.latestPaymentAt, prev.latestPaymentAt));
  const alert = next.openAlerts > prev.openAlerts;
  if (req) return { text: next.pendingApproval > 1 ? `New booking request (${next.pendingApproval} waiting)` : "New booking request", href: "/admin" };
  if (pay) return { text: next.paymentsToVerify > 1 ? `Payment to verify (${next.paymentsToVerify} waiting)` : "Payment to verify", href: "/admin/payments" };
  if (alert) return { text: "New alert needs attention", href: "/admin/alerts" };
  return null;
}

let ctx: AudioContext | null = null;
function audio() {
  if (typeof window === "undefined") return null;
  const AC = window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!AC) return null;
  ctx ??= new AC();
  return ctx;
}

/** Two soft tones. Browsers only allow sound after the user has touched the page once. */
export function chime() {
  const ac = audio();
  if (!ac || ac.state !== "running") return;
  const t = ac.currentTime;
  for (const [i, f] of [880, 1320].entries()) {
    const o = ac.createOscillator();
    const g = ac.createGain();
    o.type = "sine";
    o.frequency.value = f;
    g.gain.setValueAtTime(0.0001, t + i * 0.18);
    g.gain.exponentialRampToValueAtTime(0.25, t + i * 0.18 + 0.02);
    g.gain.exponentialRampToValueAtTime(0.0001, t + i * 0.18 + 0.35);
    o.connect(g).connect(ac.destination);
    o.start(t + i * 0.18);
    o.stop(t + i * 0.18 + 0.4);
  }
}

export function useWatch(intervalMs = 10_000) {
  const [counts, setCounts] = useState<Counts | null>(null);
  const [news, setNews] = useState<News | null>(null);
  const [muted, setMuted] = useState(false);
  const prev = useRef<Counts | null>(null);
  const mutedRef = useRef(false);

  useEffect(() => {
    const m = localStorage.getItem(MUTE_KEY) === "1";
    mutedRef.current = m;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- stored preference is only readable after mount
    setMuted(m);
    // unlock audio on the first touch / click / key
    const unlock = () => {
      audio()?.resume().catch(() => {});
    };
    const opts = { once: true, capture: true } as const;
    window.addEventListener("pointerdown", unlock, opts);
    window.addEventListener("keydown", unlock, opts);
    return () => {
      window.removeEventListener("pointerdown", unlock, opts);
      window.removeEventListener("keydown", unlock, opts);
    };
  }, []);

  const toggleMute = useCallback(() => {
    const m = !mutedRef.current;
    mutedRef.current = m;
    setMuted(m);
    localStorage.setItem(MUTE_KEY, m ? "1" : "0");
    if (!m) {
      audio()?.resume().then(chime, () => {});
    }
  }, []);

  useEffect(() => {
    let live = true;
    let busy = false;
    const load = () => {
      if (document.visibilityState !== "visible" || busy) return;
      busy = true;
      api<Counts>("/api/admin/counts")
        .then((c) => {
          if (!live) return;
          const p = prev.current;
          prev.current = c;
          setCounts(c);
          const n = p && whatsNew(p, c);
          if (n) {
            setNews({ ...n, id: Date.now() });
            if (!mutedRef.current) chime();
            window.dispatchEvent(new Event("admin:new"));
          }
        }, () => {})
        .finally(() => {
          busy = false;
        });
    };
    load();
    const id = setInterval(load, intervalMs);
    const onMsg = (e: MessageEvent) => e.data?.type === "push" && load();
    document.addEventListener("visibilitychange", load);
    window.addEventListener("admin:changed", load);
    navigator.serviceWorker?.addEventListener("message", onMsg);
    return () => {
      live = false;
      clearInterval(id);
      document.removeEventListener("visibilitychange", load);
      window.removeEventListener("admin:changed", load);
      navigator.serviceWorker?.removeEventListener("message", onMsg);
    };
  }, [intervalMs]);

  const dismiss = useCallback(() => setNews(null), []);
  return { counts, news, dismiss, muted, toggleMute };
}
