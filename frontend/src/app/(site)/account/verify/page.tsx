import { AuthCard } from "@/components/account/AuthCard";
import { VerifyEmail } from "@/components/account/TokenActions";

export const metadata = { title: "Confirm your email" };

export default async function VerifyPage({ searchParams }: PageProps<"/account/verify">) {
  const t = (await searchParams).token;
  const token = (Array.isArray(t) ? t[0] : t) ?? "";
  return (
    <AuthCard eyebrow="My account" title="Confirm your email" intro="Enter your password to confirm this email address and open your account.">
      <VerifyEmail token={token} />
    </AuthCard>
  );
}
