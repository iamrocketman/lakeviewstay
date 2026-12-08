"use client";

import Link from "next/link";
import { useState } from "react";
import { CheckCircle2, KeyRound, Loader2, MailCheck } from "lucide-react";
import { api, ClientApiError } from "@/lib/client";
import { FieldError, FormAlert } from "./AuthCard";

/**
 * Confirms the email from the link. Asks for the account password too: that proves the person
 * with the inbox also chose the password (stops someone pre-registering another person's email).
 * Needs a click, so link scanners in mail apps can't use up the link.
 */
export function VerifyEmail({ token }: { token: string }) {
  const [error, setError] = useState("");
  const [wrongPassword, setWrongPassword] = useState(false);
  const [pending, setPending] = useState(false);
  async function confirm(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    setPending(true);
    setError("");
    setWrongPassword(false);
    try {
      await api("/api/account/verify", { json: { token, password: f.get("password") } });
      // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- full reload so server components see the changed session cookie
      window.location.assign("/account");
    } catch (err) {
      setWrongPassword(err instanceof ClientApiError && err.status === 401);
      setError(err instanceof Error ? err.message : "Something went wrong.");
      setPending(false);
    }
  }
  if (!token) return <FormAlert msg="This link is incomplete. Please open the link from your email again." />;
  return (
    <form onSubmit={confirm} className="space-y-4">
      <div>
        <label className="label" htmlFor="password">Password</label>
        <input id="password" name="password" type="password" required autoComplete="current-password" autoFocus className="field" aria-invalid={wrongPassword} />
        <p className="mt-1 text-xs text-slate">The password you chose when you signed up.</p>
      </div>
      <FormAlert msg={error} />
      {error && !wrongPassword && (
        <p className="text-sm text-charcoal/70">
          <Link href="/account/login" className="font-semibold text-brand hover:underline">Sign in</Link> to send a new confirmation link.
        </p>
      )}
      <button className="btn btn-primary w-full" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <CheckCircle2 className="size-4" />} Confirm my email
      </button>
      <p className="text-center text-sm text-charcoal/70">
        Forgot it, or didn&apos;t sign up yourself? <Link href="/account/forgot" className="font-semibold text-brand hover:underline">Reset the password</Link>
      </p>
    </form>
  );
}

export function ForgotForm() {
  const [done, setDone] = useState("");
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    setPending(true);
    setError("");
    try {
      const r = await api<{ message: string }>("/api/account/forgot", { json: { email: f.get("email") } });
      setDone(r.message);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Something went wrong.");
    } finally {
      setPending(false);
    }
  }
  if (done)
    return (
      <div role="status" className="text-center">
        <MailCheck className="mx-auto size-10 text-brand" aria-hidden />
        <p className="mt-4 text-sm text-charcoal/75">{done} The link works for 1 hour.</p>
      </div>
    );
  return (
    <form onSubmit={submit} className="space-y-4">
      <div>
        <label className="label" htmlFor="email">Email</label>
        <input id="email" name="email" type="email" required autoComplete="email" autoFocus className="field" />
      </div>
      <FormAlert msg={error} />
      <button className="btn btn-primary w-full" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <MailCheck className="size-4" />} Email me a reset link
      </button>
      <p className="text-center text-sm"><Link href="/account/login" className="font-semibold text-brand hover:underline">Back to sign in</Link></p>
    </form>
  );
}

export function ResetForm({ token }: { token: string }) {
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [error, setError] = useState("");
  const [pending, setPending] = useState(false);
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    setErrors({});
    setError("");
    if (f.get("password") !== f.get("confirm")) {
      setErrors({ confirm: "Passwords don't match" });
      return;
    }
    setPending(true);
    try {
      await api("/api/account/reset", { json: { token, password: f.get("password") } });
      // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- full reload so server components see the changed session cookie
      window.location.assign("/account");
    } catch (err) {
      if (err instanceof ClientApiError) {
        setErrors(err.errors);
        setError(Object.keys(err.errors).length ? "" : err.message);
      } else setError("Something went wrong.");
      setPending(false);
    }
  }
  if (!token) return <FormAlert msg="This link is incomplete. Please open the link from your email again." />;
  return (
    <form onSubmit={submit} className="space-y-4" noValidate>
      <div>
        <label className="label" htmlFor="password">New password</label>
        <input id="password" name="password" type="password" required minLength={10} autoComplete="new-password" autoFocus className="field" aria-invalid={!!errors.password} />
        <p className="mt-1 text-xs text-slate">At least 10 characters. You&apos;ll be signed out on your other devices.</p>
        <FieldError msg={errors.password} />
      </div>
      <div>
        <label className="label" htmlFor="confirm">Confirm new password</label>
        <input id="confirm" name="confirm" type="password" required autoComplete="new-password" className="field" aria-invalid={!!errors.confirm} />
        <FieldError msg={errors.confirm} />
      </div>
      <FormAlert msg={error} />
      {error && <p className="text-sm"><Link href="/account/forgot" className="font-semibold text-brand hover:underline">Request a new link</Link></p>}
      <button className="btn btn-primary w-full" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <KeyRound className="size-4" />} Save new password
      </button>
    </form>
  );
}
