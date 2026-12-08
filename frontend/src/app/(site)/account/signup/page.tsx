import { AuthCard } from "@/components/account/AuthCard";
import { SignupForm } from "@/components/account/SignupForm";

export const metadata = { title: "Create an account" };

export default function SignupPage() {
  return (
    <AuthCard
      eyebrow="My account"
      title="Create an account"
      intro="Keep track of your stays: booked dates, check-in times, house rules and the status of every request. Bookings you've already made with this email appear automatically."
    >
      <SignupForm />
    </AuthCard>
  );
}
