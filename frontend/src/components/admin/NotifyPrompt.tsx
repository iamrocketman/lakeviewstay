"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useState } from "react";
import { Bell, Share, X } from "lucide-react";
import { api } from "@/lib/client";
import { isIOS, isStandalone, pushSupported, registration, type PushInfo } from "@/lib/push";

const DISMISS_KEY = "lakeview-admin-notify-prompt";

/**
 * A slim banner for hosts who would miss requests without notifications:
 * - iPhone Safari (not installed): how to Add to Home Screen, which iOS needs for push;
 * - elsewhere, when this browser has never been asked: a link to turn notifications on.
 * Dismissed for 14 days. Also keeps the service worker registered and up to date.
 */
export function NotifyPrompt() {
  const [kind, setKind] = useState<"ios" | "enable" | null>(null);
  const path = usePathname();
  useEffect(() => {
    if (pushSupported() && Notification.permission === "granted") registration().catch(() => {});
    const until = Number(localStorage.getItem(DISMISS_KEY) ?? 0);
    if (until > Date.now()) return;
    if (isIOS() && !isStandalone()) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- depends on the browser, known only after mount
      setKind("ios");
      return;
    }
    if (!pushSupported() || Notification.permission !== "default") return;
    api<PushInfo>("/api/admin/push").then((p) => p.configured && setKind("enable"), () => {});
  }, []);
  if (!kind || path === "/admin/account") return null;
  const close = () => {
    localStorage.setItem(DISMISS_KEY, String(Date.now() + 14 * 86_400_000));
    setKind(null);
  };
  return (
    <div className="mb-4 flex items-start gap-3 rounded-xl border border-primary/30 bg-primary/5 p-3 text-sm">
      {kind === "ios" ? <Share className="mt-0.5 size-4 shrink-0 text-primary" /> : <Bell className="mt-0.5 size-4 shrink-0 text-primary" />}
      <div className="min-w-0 flex-1">
        {kind === "ios" ? (
          <p><b>Get booking alerts on this iPhone.</b> Tap <b>Share</b> in Safari, then <b>Add to Home Screen</b>. Open Lakeview Admin from the icon and turn on notifications in <Link href="/admin/account" className="underline">Account</Link>.</p>
        ) : (
          <p><b>Never miss a request.</b> <Link href="/admin/account" className="font-semibold underline">Turn on notifications</Link> for this device.</p>
        )}
      </div>
      <button onClick={close} aria-label="Dismiss" className="rounded p-0.5 text-muted-foreground hover:bg-muted"><X className="size-4" /></button>
    </div>
  );
}
