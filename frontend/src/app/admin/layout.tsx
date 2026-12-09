import type { Metadata, Viewport } from "next";

export const metadata: Metadata = {
  title: { default: "Admin", template: "%s · Lakeview Stay Admin" },
  robots: { index: false, follow: false },
  // Installable admin app (scope /admin/), so hosts get push notifications, also on iPhone.
  manifest: "/admin/manifest.webmanifest",
  appleWebApp: { capable: true, title: "Lakeview Admin", statusBarStyle: "black-translucent" },
  icons: { apple: "/admin/icon-192.png" },
};

export const viewport: Viewport = { themeColor: "#202020" };

export default function AdminRoot({ children }: LayoutProps<"/admin">) {
  return <div className="min-h-screen bg-background">{children}</div>;
}
