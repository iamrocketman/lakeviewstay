import Image from "next/image";
import Link from "next/link";
import { Mail, MapPin, MessageCircle, Phone } from "lucide-react";
import type { PublicSettings } from "@/lib/api";
import { whatsappLink } from "@/lib/whatsapp";

function Social({ href, label, path }: { href: string; label: string; path: string }) {
  return (
    <a href={href} target="_blank" rel="noopener noreferrer" aria-label={label} className="grid size-10 place-items-center rounded-full bg-white/10 transition hover:bg-brand">
      <svg viewBox="0 0 24 24" className="size-4 fill-current" aria-hidden>
        <path d={path} />
      </svg>
    </a>
  );
}

const FB = "M14 13.5h2.5l1-4H14v-2c0-1.03 0-2 2-2h1.5V2.14c-.326-.043-1.557-.14-2.857-.14C11.928 2 10 3.657 10 6.7v2.8H7v4h3V22h4v-8.5z";
const IG = "M12 2.2c3.2 0 3.6 0 4.8.1 3.3.1 4.8 1.7 4.9 4.9.1 1.3.1 1.6.1 4.8s0 3.6-.1 4.8c-.1 3.2-1.7 4.8-4.9 4.9-1.3.1-1.6.1-4.8.1s-3.6 0-4.8-.1c-3.3-.1-4.8-1.7-4.9-4.9C2.2 15.6 2.2 15.2 2.2 12s0-3.6.1-4.8C2.4 3.9 3.9 2.4 7.2 2.3c1.2-.1 1.6-.1 4.8-.1zM12 7a5 5 0 1 0 0 10 5 5 0 0 0 0-10zm0 8.2A3.2 3.2 0 1 1 12 8.8a3.2 3.2 0 0 1 0 6.4zm5.2-9.6a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4z";

export function Footer({ s }: { s: PublicSettings }) {
  const wa = whatsappLink(s.whatsapp, "Hello Lakeview Stay, I'd like to ask about a stay.");
  return (
    <footer className="mt-auto bg-charcoal text-white/80">
      <div className="container-page grid gap-12 py-16 md:grid-cols-[1.3fr_1fr_1fr]">
        <div>
          <div className="inline-block rounded-2xl bg-ivory p-3">
            <Image src="/brand/logo.svg" alt="Lakeview Stay" width={1276} height={334} className="h-12 w-auto" />
          </div>
          <p className="mt-5 max-w-sm text-sm leading-relaxed text-white/60">
            Furnished apartments in Uttara, Dhaka. Book directly with us for clear pricing and a personal welcome.
          </p>
          <div className="mt-6 flex gap-2">
            {s.facebookUrl && <Social href={s.facebookUrl} label="Lakeview Stay on Facebook" path={FB} />}
            {s.instagramUrl && <Social href={s.instagramUrl} label="Lakeview Stay on Instagram" path={IG} />}
          </div>
        </div>
        <div>
          <h2 className="font-display text-sm font-bold uppercase tracking-widest text-white">Explore</h2>
          <ul className="mt-4 space-y-2.5 text-sm">
            <li><Link className="hover:text-white" href="/properties">All apartments</Link></li>
            <li><Link className="hover:text-white" href="/booking/status">Check booking status</Link></li>
            <li><Link className="hover:text-white" href="/#faq">FAQ</Link></li>
            <li><Link className="hover:text-white" href="/admin/login">Owner login</Link></li>
          </ul>
        </div>
        <div>
          <h2 className="font-display text-sm font-bold uppercase tracking-widest text-white">Contact</h2>
          <ul className="mt-4 space-y-3 text-sm">
            {s.phone && (
              <li><a className="flex items-center gap-2 hover:text-white" href={`tel:${s.phone.replace(/\s/g, "")}`}><Phone className="size-4 text-brand" aria-hidden />{s.phone}</a></li>
            )}
            {wa && (
              <li><a className="flex items-center gap-2 hover:text-white" href={wa} target="_blank" rel="noopener noreferrer"><MessageCircle className="size-4 text-brand" aria-hidden />WhatsApp us</a></li>
            )}
            {s.email && (
              <li><a className="flex items-center gap-2 hover:text-white" href={`mailto:${s.email}`}><Mail className="size-4 text-brand" aria-hidden />{s.email}</a></li>
            )}
            <li className="flex items-start gap-2"><MapPin className="mt-0.5 size-4 shrink-0 text-brand" aria-hidden />{s.address}</li>
          </ul>
        </div>
      </div>
      <div className="border-t border-white/10">
        <div className="container-page flex flex-col gap-2 py-6 text-xs text-white/50 sm:flex-row sm:justify-between">
          <p>© {new Date().getFullYear()} {s.businessName}. All rights reserved.</p>
          <p>Stay Comfortably. Feel at Home.</p>
        </div>
      </div>
    </footer>
  );
}
