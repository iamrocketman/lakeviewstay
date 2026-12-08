import { BookingDetailView } from "./BookingDetailView";

export const metadata = { title: "Booking" };

export default async function Page({ params }: PageProps<"/admin/bookings/[id]">) {
  const { id } = await params;
  return <BookingDetailView id={id} />;
}
