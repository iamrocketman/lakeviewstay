import { redirect } from "next/navigation";
import { ApiError, apiGet, type Schemas } from "@/lib/api";
import { AdminNav } from "@/components/admin/AdminNav";
import { NotifyPrompt } from "@/components/admin/NotifyPrompt";

export const dynamic = "force-dynamic";

export default async function PanelLayout({ children }: LayoutProps<"/admin">) {
  let me: Schemas["AdminUser"];
  try {
    me = await apiGet<Schemas["AdminUser"]>("/api/auth/me", { auth: true });
  } catch (e) {
    if (e instanceof ApiError && e.status === 401) redirect("/admin/login");
    throw e;
  }
  return (
    <div className="flex min-h-screen flex-col lg:flex-row">
      <AdminNav user={{ email: me.email, name: me.name ?? null, role: me.role }} />
      <main className="min-w-0 flex-1 p-4 md:p-8"><NotifyPrompt />{children}</main>
    </div>
  );
}
