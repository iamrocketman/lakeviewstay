"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect, useState } from "react";
import { Menu, Phone, X } from "lucide-react";

export function MobileNav({ items, phone }: { items: { href: string; label: string }[]; phone?: string }) {
  const pathname = usePathname();
  // Remember which page the menu was opened on, so navigating closes it.
  const [openOn, setOpenOn] = useState<string | null>(null);
  const open = openOn === pathname;
  const setOpen = (v: boolean | ((o: boolean) => boolean)) => setOpenOn((typeof v === "function" ? v(open) : v) ? pathname : null);
  useEffect(() => {
    document.body.style.overflow = open ? "hidden" : "";
    return () => {
      document.body.style.overflow = "";
    };
  }, [open]);

  return (
    <div className="lg:hidden">
      <button
        type="button"
        className="grid size-11 place-items-center rounded-full border border-line bg-white"
        aria-label={open ? "Close menu" : "Open menu"}
        aria-expanded={open}
        aria-controls="mobile-menu"
        onClick={() => setOpen((v) => !v)}
      >
        {open ? <X className="size-5" /> : <Menu className="size-5" />}
      </button>
      {open && (
        <div id="mobile-menu" className="fixed inset-x-0 top-[72px] bottom-0 z-40 animate-fade-up bg-ivory px-6 py-8">
          <nav aria-label="Mobile" className="flex flex-col gap-1">
            {items.map((n) => (
              <Link key={n.href} href={n.href} onClick={() => setOpen(false)} className="rounded-xl px-3 py-3 font-display text-xl font-bold hover:bg-white">
                {n.label}
              </Link>
            ))}
          </nav>
          <div className="mt-8 flex flex-col gap-3">
            <Link href="/properties" onClick={() => setOpen(false)} className="btn btn-primary">
              Book a stay
            </Link>
            {phone && (
              <a href={`tel:${phone.replace(/\s/g, "")}`} className="btn btn-ghost">
                <Phone className="size-4" /> {phone}
              </a>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
