import type { Metadata } from "next";
import { StatusLookup } from "./StatusLookup";

export const metadata: Metadata = {
  title: "Check your booking",
  description: "Look up the status of your Lakeview Stay booking request with your reference and email.",
  robots: { index: false },
};

export default function BookingStatusPage() {
  return (
    <div className="container-page max-w-xl py-12 md:py-16">
      <p className="eyebrow">My booking</p>
      <h1 className="mt-2 text-3xl font-extrabold md:text-4xl">Check your booking</h1>
      <p className="mt-3 text-charcoal/70">Enter the reference you received (e.g. LS-7KQ2MX9P) and the email you used for the request.</p>
      <StatusLookup />
    </div>
  );
}
