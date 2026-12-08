"use client";

import Link from "next/link";
import { useState } from "react";
import { Loader2, MailCheck, UserPlus } from "lucide-react";
import { api, ClientApiError } from "@/lib/client";
import { FieldError, FormAlert } from "./AuthCard";

export function SignupForm() {
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [error, setError] = useState("");
  const [sentTo, setSentTo] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const str = (k: string) => String(f.get(k) ?? "");
    setErrors({});
    setError("");
    if (str("password") !== str("confirm")) {
      setErrors({ confirm: "Passwords don't match" });
      return;
    }
    setPending(true);
    try {
      await api("/api/account/signup", { json: { name: str("name"), email: str("email"), phone: str("phone") || null, password: str("password") } });
      setSentTo(str("email").trim());
    } catch (err) {
      if (err instanceof ClientApiError) {
        setErrors(err.errors);
        setError(Object.keys(err.errors).length ? "" : err.message);
      } else setError("Something went wrong. Please try again.");
    } finally {
      setPending(false);
    }
  }

  if (sentTo) {
    return (
      <div role="status" className="text-center">
        <MailCheck className="mx-auto size-10 text-brand" aria-hidden />
        <h2 className="mt-4 text-xl font-bold">Check your email</h2>
        <p className="mt-2 text-sm text-charcoal/75">
          We sent a link to <strong>{sentTo}</strong>. Open it to confirm your address and finish creating your account. The link works for 24 hours.
        </p>
        <p className="mt-4 text-xs text-slate">Can&apos;t find it? Check your spam folder, or <Link href="/account/login" className="font-semibold text-brand hover:underline">sign in</Link> to send a new link.</p>
      </div>
    );
  }

  return (
    <form onSubmit={submit} className="space-y-4" noValidate>
      <div>
        <label className="label" htmlFor="name">Full name</label>
        <input id="name" name="name" required autoComplete="name" className="field" aria-invalid={!!errors.name} />
        <FieldError msg={errors.name} />
      </div>
      <div>
        <label className="label" htmlFor="email">Email</label>
        <input id="email" name="email" type="email" required autoComplete="email" className="field" aria-invalid={!!errors.email} />
        <FieldError msg={errors.email} />
      </div>
      <div>
        <label className="label" htmlFor="phone">Phone / WhatsApp (optional)</label>
        <input id="phone" name="phone" type="tel" autoComplete="tel" placeholder="+8801XXXXXXXXX" className="field" aria-invalid={!!errors.phone} />
        <FieldError msg={errors.phone} />
      </div>
      <div>
        <label className="label" htmlFor="password">Password</label>
        <input id="password" name="password" type="password" required minLength={10} autoComplete="new-password" className="field" aria-invalid={!!errors.password} aria-describedby="pw-hint" />
        <p id="pw-hint" className="mt-1 text-xs text-slate">At least 10 characters.</p>
        <FieldError msg={errors.password} />
      </div>
      <div>
        <label className="label" htmlFor="confirm">Confirm password</label>
        <input id="confirm" name="confirm" type="password" required autoComplete="new-password" className="field" aria-invalid={!!errors.confirm} />
        <FieldError msg={errors.confirm} />
      </div>
      <FormAlert msg={error} />
      <button className="btn btn-primary w-full" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <UserPlus className="size-4" />} Create account
      </button>
      <p className="text-center text-sm text-charcoal/70">
        Already have an account? <Link href="/account/login" className="font-semibold text-brand hover:underline">Sign in</Link>
      </p>
    </form>
  );
}
