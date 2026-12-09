"use client";

import { ErrorNote, Loading, PageHeader, useLoad } from "@/components/admin/kit";
import { QueueList } from "@/components/admin/QueueCard";
import type { Schemas } from "@/lib/client";
import { usePoll } from "../Inbox";

export default function PaymentsPage() {
  const { data, error, reload } = useLoad<Schemas["QueueItem"][]>("/api/admin/payments-to-verify");
  usePoll(reload);
  return (
    <>
      <PageHeader title="Payments to verify" description="Check that the money has arrived in your bKash or Nagad account, then press Received. Not received gives the guest a new link and 6 more hours." />
      <ErrorNote>{error}</ErrorNote>
      {!data ? <Loading /> : <QueueList items={data} empty="No payments waiting." onChanged={reload} />}
    </>
  );
}
