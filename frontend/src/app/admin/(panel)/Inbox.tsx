"use client";

import { useEffect } from "react";
import { ErrorNote, Loading, PageHeader, useLoad } from "@/components/admin/kit";
import { QueueList } from "@/components/admin/QueueCard";
import type { Schemas } from "@/lib/client";

/** Re-fetch every `ms` while the tab is visible (new requests show up without a reload). */
export function usePoll(reload: () => void, ms = 15_000) {
  useEffect(() => {
    const id = setInterval(() => document.visibilityState === "visible" && reload(), ms);
    const onShow = () => document.visibilityState === "visible" && reload();
    document.addEventListener("visibilitychange", onShow);
    // the nav's watcher saw new work: refresh now rather than at the next tick
    window.addEventListener("admin:new", reload);
    return () => {
      clearInterval(id);
      document.removeEventListener("visibilitychange", onShow);
      window.removeEventListener("admin:new", reload);
    };
  }, [reload, ms]);
}

export function Inbox() {
  const { data, error, reload } = useLoad<Schemas["Inbox"]>("/api/admin/inbox");
  usePoll(reload);
  return (
    <>
      <PageHeader title="Inbox" description="New requests, newest first. Approving checks Airbnb again and holds the dates for 6 hours while the guest pays." />
      <ErrorNote>{error}</ErrorNote>
      {!data ? (
        <Loading />
      ) : (
        <div className="space-y-10">
          <section>
            <h2 className="mb-3 text-lg font-bold">Waiting for your approval ({data.pending.length})</h2>
            <QueueList items={data.pending} empty="No new requests." onChanged={reload} />
          </section>
          <section>
            <h2 className="mb-3 text-lg font-bold">Approved, waiting for the guest to pay ({data.awaitingPayment.length})</h2>
            <QueueList items={data.awaitingPayment} empty="Nobody is in the middle of paying." onChanged={reload} />
          </section>
        </div>
      )}
    </>
  );
}
