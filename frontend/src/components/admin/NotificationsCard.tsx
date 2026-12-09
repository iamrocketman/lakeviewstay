"use client";

import { useEffect, useState } from "react";
import { Bell, BellOff, Send, Smartphone, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { ErrorNote, fmtDateTime, Loading, useAction, useLoad } from "@/components/admin/kit";
import { api, ClientApiError } from "@/lib/client";
import { currentEndpoint, disablePush, endpointTag, enablePush, isIOS, isStandalone, pushSupported, type PushInfo } from "@/lib/push";

async function mineTag() {
  const e = await currentEndpoint();
  return e ? endpointTag(e) : null;
}

/** Turn phone / desktop notifications on or off for this device, test them, and see other devices. */
export function NotificationsCard() {
  const info = useLoad<PushInfo>("/api/admin/push");
  const act = useAction();
  const [mine, setMine] = useState<string | null | undefined>(undefined);
  const [note, setNote] = useState<string | null>(null);
  const [env, setEnv] = useState<{ supported: boolean; iosBrowser: boolean } | null>(null);
  useEffect(() => {
    const supported = pushSupported();
    // eslint-disable-next-line react-hooks/set-state-in-effect -- browser capabilities are only known after mount
    setEnv({ supported, iosBrowser: isIOS() && !isStandalone() });
    mineTag().then(setMine, () => setMine(null));
  }, []);

  const d = info.data;
  const devices = d?.devices ?? [];
  const thisDevice = mine ? devices.some((x) => x.endpointTag === mine) : false;

  async function enable() {
    if (!d?.publicKey) return;
    setNote(null);
    let failed: string | null = null;
    const r = await act.run("on", () =>
      enablePush(d.publicKey!).catch((e) => {
        // browser errors (permission, push service) are not API errors: show their message
        if (!(e instanceof ClientApiError)) failed = e instanceof Error ? e.message : "Could not turn on notifications.";
        throw e;
      }),
    );
    if (r) {
      info.setData(r);
      setMine(await mineTag().catch(() => null));
      setNote("Notifications are on for this device. Send a test to check.");
    } else if (failed) act.setError(failed);
  }
  async function disable() {
    setNote(null);
    const r = await act.run("off", disablePush);
    if (r) {
      info.setData(r);
      setMine(null);
    }
  }
  async function remove(id: string) {
    const r = await act.run(`rm:${id}`, () => api<PushInfo>("/api/admin/push/unsubscribe", { json: { id } }));
    if (r) info.setData(r);
  }
  async function test() {
    setNote(null);
    const r = await act.run("test", () => api<{ queued: number }>("/api/admin/push/test", { json: {} }));
    if (r) setNote(r.queued ? `Test sent to ${r.queued} device${r.queued > 1 ? "s" : ""}. It should arrive within a few seconds.` : "No devices to send to yet.");
  }

  return (
    <Card>
      <CardContent className="space-y-4">
        <div className="flex items-start gap-3">
          <Bell className="mt-0.5 size-5 shrink-0 text-primary" />
          <div>
            <h2 className="font-bold">Phone notifications</h2>
            <p className="text-sm text-muted-foreground">Get an alert on this device when a guest asks to book, reports a payment, or something needs your attention. Turn it on separately on each phone or computer.</p>
          </div>
        </div>
        {info.loading && !d ? (
          <Loading />
        ) : !d?.configured ? (
          <p className="rounded-lg bg-muted p-3 text-sm">Notifications are not set up on the server yet (VAPID keys are missing). Emails still work.</p>
        ) : env && env.iosBrowser ? (
          <div className="rounded-lg bg-muted p-3 text-sm">
            <p className="font-medium">On iPhone, add the admin to your Home Screen first.</p>
            <p className="mt-1 text-muted-foreground">In Safari tap <b>Share</b>, then <b>Add to Home Screen</b>. Open Lakeview Admin from the new icon, sign in, and come back here to turn notifications on.</p>
          </div>
        ) : env && !env.supported ? (
          <p className="rounded-lg bg-muted p-3 text-sm">This browser cannot receive notifications. Try Chrome, Edge, Firefox or Safari.</p>
        ) : (
          <div className="flex flex-wrap gap-2">
            {thisDevice ? (
              <Button variant="outline" onClick={disable} disabled={!!act.busy}><BellOff className="size-4" /> Turn off on this device</Button>
            ) : (
              <Button onClick={enable} disabled={!!act.busy || mine === undefined}><Bell className="size-4" /> Turn on for this device</Button>
            )}
            <Button variant="outline" onClick={test} disabled={!!act.busy || devices.length === 0}><Send className="size-4" /> Send a test</Button>
          </div>
        )}
        <ErrorNote>{act.error}</ErrorNote>
        {note && <p className="text-sm text-emerald-700" role="status">{note}</p>}
        {devices.length > 0 && (
          <div>
            <h3 className="mb-2 text-sm font-semibold">Your devices</h3>
            <ul className="divide-y rounded-lg border">
              {devices.map((x) => (
                <li key={x.id} className="flex items-center gap-3 p-3 text-sm">
                  <Smartphone className="size-4 shrink-0 text-muted-foreground" />
                  <div className="min-w-0 flex-1">
                    <p className="truncate font-medium">{x.device}{x.endpointTag === mine && <span className="ml-2 rounded bg-primary/10 px-1.5 py-0.5 text-xs text-primary">This device</span>}</p>
                    <p className="text-xs text-muted-foreground">Added {fmtDateTime(x.createdAt)}{x.lastUsedAt ? ` · last notified ${fmtDateTime(x.lastUsedAt)}` : ""}</p>
                  </div>
                  <Button size="icon" variant="ghost" aria-label={`Remove ${x.device}`} onClick={() => remove(x.id)} disabled={!!act.busy}><Trash2 className="size-4" /></Button>
                </li>
              ))}
            </ul>
          </div>
        )}
      </CardContent>
    </Card>
  );
}
