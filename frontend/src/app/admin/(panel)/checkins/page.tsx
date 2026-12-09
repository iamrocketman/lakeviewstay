"use client";

import { ErrorNote, Loading, PageHeader, useLoad } from "@/components/admin/kit";
import { QueueList } from "@/components/admin/QueueCard";
import type { Schemas } from "@/lib/client";
import { usePoll } from "../Inbox";

export default function CheckinsPage() {
  const { data, error, reload } = useLoad<Schemas["QueueItem"][]>("/api/admin/checkins");
  usePoll(reload, 60_000);
  return (
    <>
      <PageHeader title="Check-ins" description="Confirmed stays in the next 7 days (or in progress) with money still to collect." />
      <ErrorNote>{error}</ErrorNote>
      {!data ? <Loading /> : <QueueList items={data} empty="No balances to collect in the next 7 days." onChanged={reload} />}
    </>
  );
}
