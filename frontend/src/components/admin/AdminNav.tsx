"use client";

import Image from "next/image";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { useState } from "react";
import { BedDouble, CalendarDays, ClipboardList, ExternalLink, LayoutDashboard, LogOut, Menu, ScrollText, Settings, Star, Users, X } from "lucide-react";
import { api } from "@/lib/client";
import { cn } from "@/lib/utils";

const NAV = [
  { href: "/admin", label: "Dashboard", icon: LayoutDashboard },
  { href: "/admin/bookings", label: "Bookings", icon: ClipboardList },
  { href: "/admin/calendar", label: "Calendar", icon: CalendarDays },
  { href: "/admin/properties", label: "Properties", icon: BedDouble },
  { href: "/admin/reviews", label: "Reviews", icon: Star },
  { href: "/admin/settings", label: "Settings", icon: Settings },
  { href: "/admin/users", label: "Users", icon: Users, adminOnly: true },
  { href: "/admin/audit", label: "Audit log", icon: ScrollText, adminOnly: true },
];

export function AdminNav({ user }: { user: { email: string; name: string | null; role: string } }) {
  const path = usePathname();
  const [open, setOpen] = useState(false);
  async function logout() {
    await api("/api/auth/logout", { json: {} }).catch(() => {});
    // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- full reload so server components see the changed session cookie
    window.location.assign("/admin/login");
  }
  const items = NAV.filter((n) => !n.adminOnly || user.role === "ADMIN");
  return (
    <aside className="bg-sidebar text-sidebar-foreground lg:sticky lg:top-0 lg:h-screen lg:w-64 lg:shrink-0">
      <div className="flex items-center justify-between p-4 lg:p-6">
        <Link href="/admin" className="flex items-center gap-2">
          <span className="rounded-lg bg-ivory p-1.5"><Image src="/brand/symbol-256.png" alt="" width={28} height={28} /></span>
          <span className="font-display text-lg font-bold">Lakeview Stay</span>
        </Link>
        <button className="lg:hidden" onClick={() => setOpen((o) => !o)} aria-label="Toggle menu" aria-expanded={open}>
          {open ? <X /> : <Menu />}
        </button>
      </div>
      <nav className={cn("flex-col gap-1 px-3 pb-4 lg:flex", open ? "flex" : "hidden")} aria-label="Admin">
        {items.map(({ href, label, icon: Icon }) => {
          const active = href === "/admin" ? path === "/admin" : path.startsWith(href);
          return (
            <Link key={href} href={href} onClick={() => setOpen(false)}
              className={cn("flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm font-medium transition", active ? "bg-sidebar-primary text-sidebar-primary-foreground" : "text-sidebar-foreground/80 hover:bg-sidebar-accent")}>
              <Icon className="size-4" /> {label}
            </Link>
          );
        })}
        <a href="/" target="_blank" className="flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm text-sidebar-foreground/70 hover:bg-sidebar-accent">
          <ExternalLink className="size-4" /> View site
        </a>
        <div className="mt-4 border-t border-sidebar-border pt-4 text-xs text-sidebar-foreground/60 lg:mt-auto">
          <p className="truncate px-3">{user.name || user.email}</p>
          <p className="px-3">{user.role === "ADMIN" ? "Administrator" : "Staff"}</p>
          <Link href="/admin/account" className="mt-2 flex items-center gap-3 rounded-lg px-3 py-2 text-sm hover:bg-sidebar-accent">Change password</Link>
          <button onClick={logout} className="flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm hover:bg-sidebar-accent">
            <LogOut className="size-4" /> Sign out
          </button>
        </div>
      </nav>
    </aside>
  );
}
