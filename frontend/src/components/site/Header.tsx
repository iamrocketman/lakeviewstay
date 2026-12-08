import Image from "next/image";
import Link from "next/link";
import { Phone } from "lucide-react";
import { MobileNav } from "./MobileNav";

const NAV = [
  { href: "/properties", label: "Apartments" },
  { href: "/#why", label: "Why Lakeview Stay" },
  { href: "/#location", label: "Location" },
  { href: "/#faq", label: "FAQ" },
  { href: "/booking/status", label: "My booking" },
];

export function Header({ phone }: { phone?: string }) {
  return (
    <header className="sticky top-0 z-40 border-b border-line/70 bg-ivory/85 backdrop-blur-md">
      <div className="container-page flex h-[72px] items-center justify-between gap-6">
        <Link href="/" className="flex shrink-0 items-center" aria-label="Lakeview Stay home">
          <Image src="/brand/logo.svg" alt="Lakeview Stay" width={1276} height={334} priority className="h-11 w-auto" />
        </Link>
        <nav aria-label="Main" className="hidden items-center gap-7 text-sm font-medium lg:flex">
          {NAV.map((n) => (
            <Link key={n.href} href={n.href} className="text-charcoal/80 transition-colors hover:text-brand">
              {n.label}
            </Link>
          ))}
        </nav>
        <div className="hidden items-center gap-3 lg:flex">
          {phone && (
            <a href={`tel:${phone.replace(/\s/g, "")}`} className="flex items-center gap-1.5 text-sm font-semibold">
              <Phone className="size-4 text-brand" aria-hidden /> {phone}
            </a>
          )}
          <Link href="/properties" className="btn btn-primary btn-sm">
            Book a stay
          </Link>
        </div>
        <MobileNav items={NAV} phone={phone} />
      </div>
    </header>
  );
}
