"use client";

import Link from "next/link";
import { useState } from "react";
import { Loader2, LogIn, MailCheck } from "lucide-react";
import { api, ClientApiError } from "@/lib/client";
import { FormAlert } from "./AuthCard";

export function GuestLoginForm({ next }: { next: string }) {
  const [error, setError] = useState("");
  const [unverified, setUnverified] = useState<string | null>(null);
  const [notice, setNotice] = useState("");
  const [pending, setPending] = useState(false);

  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    const email = String(f.get("email") ?? "").trim();
    setPending(true);
    setError("");
    setNotice("");
    setUnverified(null);
    try {
      await api("/api/account/login", { json: { email, password: f.get("password") } });
      window.location.assign(next); // full navigation so server components see the new cookie
    } catch (err) {
      if (err instanceof ClientApiError && err.code === "EMAIL_NOT_VERIFIED") setUnverified(email);
      setError(err instanceof Error ? err.message : "Sign in failed");
      setPending(false);
    }
  }

  async function resend() {
    if (!unverified) return;
    try {
      const r = await api<{ message: string }>("/api/account/resend", { json: { email: unverified } });
      setError("");
      setNotice(r.message);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not send the email");
    }
  }

  return (
    <form onSubmit={submit} className="space-y-4">
      <div>
        <label className="label" htmlFor="email">Email</label>
        <input id="email" name="email" type="email" autoComplete="username" required autoFocus className="field" />
      </div>
      <div>
        <div className="flex items-baseline justify-between">
          <label className="label" htmlFor="password">Password</label>
          <Link href="/account/forgot" className="text-xs font-semibold text-brand hover:underline">Forgot password?</Link>
        </div>
        <input id="password" name="password" type="password" autoComplete="current-password" required className="field" />
      </div>
      <FormAlert msg={error} />
      {unverified && (
        <button type="button" onClick={resend} className="btn btn-ghost w-full">
          <MailCheck className="size-4" /> Send me a new confirmation link
        </button>
      )}
      <FormAlert msg={notice} tone="ok" />
      <button className="btn btn-primary w-full" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <LogIn className="size-4" />} Sign in
      </button>
      <p className="text-center text-sm text-charcoal/70">
        New here? <Link href="/account/signup" className="font-semibold text-brand hover:underline">Create an account</Link>
      </p>
    </form>
  );
}
