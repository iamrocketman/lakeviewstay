import { Suspense } from "react";
import { CalendarView } from "./CalendarView";

export const metadata = { title: "Calendar" };

export default function Page() {
  return (
    <Suspense>
      <CalendarView />
    </Suspense>
  );
}
