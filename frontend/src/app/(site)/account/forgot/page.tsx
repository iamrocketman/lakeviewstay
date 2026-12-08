import { AuthCard } from "@/components/account/AuthCard";
import { ForgotForm } from "@/components/account/TokenActions";

export const metadata = { title: "Forgot password" };

export default function ForgotPage() {
  return (
    <AuthCard eyebrow="My account" title="Forgot your password?" intro="Enter your email and we'll send you a link to choose a new one.">
      <ForgotForm />
    </AuthCard>
  );
}
