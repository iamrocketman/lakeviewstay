import { Suspense } from "react";
import { BookingsList } from "./BookingsList";

export const metadata = { title: "Bookings" };

export default function Page() {
  return (
    <Suspense>
      <BookingsList />
    </Suspense>
  );
}
