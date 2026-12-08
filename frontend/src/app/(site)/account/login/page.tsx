import Link from "next/link";
import { AuthCard } from "@/components/account/AuthCard";
import { GuestLoginForm } from "@/components/account/GuestLoginForm";
import { safeAccountNext } from "@/lib/booking-status";

export const metadata = { title: "Sign in" };

export default async function GuestLoginPage({ searchParams }: PageProps<"/account/login">) {
  const next = safeAccountNext((await searchParams).next);
  return (
    <>
      <AuthCard eyebrow="My account" title="Sign in" intro="See your bookings, dates and stay details in one place.">
        <GuestLoginForm next={next} />
      </AuthCard>
      <p className="-mt-6 pb-12 text-center text-sm text-charcoal/70">
        Booked without an account? <Link href="/booking/status" className="font-semibold text-brand hover:underline">Look up a booking</Link>
      </p>
    </>
  );
}
