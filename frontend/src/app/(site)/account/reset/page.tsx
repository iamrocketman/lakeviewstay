import { AuthCard } from "@/components/account/AuthCard";
import { ResetForm } from "@/components/account/TokenActions";

export const metadata = { title: "Choose a new password" };

export default async function ResetPage({ searchParams }: PageProps<"/account/reset">) {
  const t = (await searchParams).token;
  const token = (Array.isArray(t) ? t[0] : t) ?? "";
  return (
    <AuthCard eyebrow="My account" title="Choose a new password">
      <ResetForm token={token} />
    </AuthCard>
  );
}
