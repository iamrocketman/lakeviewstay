import type { Metadata } from "next";

export const metadata: Metadata = { title: { default: "My account", template: "%s · Lakeview Stay" }, robots: { index: false, follow: false } };

export default function AccountLayout({ children }: LayoutProps<"/account">) {
  return children;
}
