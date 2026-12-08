import Link from "next/link";
import { ChevronLeft } from "lucide-react";
import { PasswordForm, ProfileForm, SignOutButton } from "@/components/account/AccountActions";
import { guestGet, type Guest } from "@/lib/account";

export const dynamic = "force-dynamic";
export const metadata = { title: "Account settings" };

export default async function AccountSettingsPage() {
  const me = await guestGet<Guest>("/api/account/me", "/account/settings");
  return (
    <div className="container-page max-w-2xl py-12 md:py-16">
      <Link href="/account" className="inline-flex items-center gap-1 text-sm text-slate hover:text-charcoal">
        <ChevronLeft className="size-4" aria-hidden /> My account
      </Link>
      <h1 className="mt-3 text-3xl font-extrabold md:text-4xl">Account settings</h1>
      <p className="mt-2 text-charcoal/70">Signed in as {me.email}</p>

      <section className="card mt-8 p-6" aria-labelledby="pd-h">
        <h2 id="pd-h" className="text-xl font-bold">Your details</h2>
        <p className="mt-1 text-sm text-slate">Used to fill in your booking requests.</p>
        <div className="mt-5"><ProfileForm name={me.name} phone={me.phone} /></div>
      </section>

      <section className="card mt-6 p-6" aria-labelledby="pw-h">
        <h2 id="pw-h" className="text-xl font-bold">Password</h2>
        <div className="mt-5"><PasswordForm /></div>
      </section>

      <div className="mt-8"><SignOutButton /></div>
    </div>
  );
}
