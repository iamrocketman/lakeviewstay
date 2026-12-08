import { Footer } from "@/components/site/Footer";
import { Header } from "@/components/site/Header";
import { WhatsAppButton } from "@/components/site/WhatsAppButton";
import { cookies } from "next/headers";
import { GUEST_COOKIE } from "@/lib/api";
import { getSettings } from "@/lib/settings";

export default async function SiteLayout({ children }: LayoutProps<"/">) {
  const s = await getSettings();
  const signedIn = (await cookies()).has(GUEST_COOKIE);
  return (
    <>
      <a href="#main" className="sr-only focus:not-sr-only focus:fixed focus:left-4 focus:top-4 focus:z-50 focus:rounded-full focus:bg-white focus:px-4 focus:py-2">
        Skip to content
      </a>
      <Header phone={s.phone} signedIn={signedIn} />
      <main id="main" className="flex-1">
        {children}
      </main>
      <Footer s={s} />
      <WhatsAppButton number={s.whatsapp} />
    </>
  );
}
