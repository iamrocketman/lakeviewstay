import Image from "next/image";
import { LoginForm } from "./LoginForm";

export const metadata = { title: "Sign in" };

export default async function LoginPage({ searchParams }: PageProps<"/admin/login">) {
  const sp = await searchParams;
  const raw = Array.isArray(sp.next) ? sp.next[0] : sp.next;
  // Only allow same-site admin paths as redirect targets.
  const next = raw && /^\/admin(\/[A-Za-z0-9/_\-?=&%.]*)?$/.test(raw) && !raw.startsWith("//") ? raw : "/admin";
  return (
    <main className="grid min-h-screen place-items-center p-6">
      <div className="w-full max-w-sm">
        <Image src="/brand/logo-stacked.svg" alt="Lakeview Stay" width={1200} height={760} priority className="mx-auto h-28 w-auto" />
        <div className="mt-8 rounded-2xl border bg-card p-7 shadow-sm">
          <h1 className="text-xl font-bold">Owner sign in</h1>
          <p className="mt-1 text-sm text-muted-foreground">Manage bookings, calendars and apartments.</p>
          <LoginForm next={next} />
        </div>
      </div>
    </main>
  );
}
