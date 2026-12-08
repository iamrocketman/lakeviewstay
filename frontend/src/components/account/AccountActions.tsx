"use client";

import { useState } from "react";
import { KeyRound, Loader2, LogOut, Save, XCircle } from "lucide-react";
import { api, ClientApiError } from "@/lib/client";
import { FieldError, FormAlert } from "./AuthCard";

export function CancelRequestButton({ reference }: { reference: string }) {
  const [asking, setAsking] = useState(false);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  async function cancel() {
    setPending(true);
    setError("");
    try {
      await api(`/api/account/bookings/${encodeURIComponent(reference)}/cancel`, { method: "POST" });
      window.location.reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not cancel the request.");
      setPending(false);
    }
  }
  if (!asking)
    return (
      <button onClick={() => setAsking(true)} className="btn btn-ghost w-full">
        <XCircle className="size-4" /> Withdraw this request
      </button>
    );
  return (
    <div className="space-y-3 rounded-2xl border border-brand/30 bg-brand-soft/40 p-4" role="group" aria-label="Confirm withdrawal">
      <p className="text-sm font-medium">Withdraw request {reference}? This can&apos;t be undone; you can always send a new request.</p>
      <FormAlert msg={error} />
      <div className="flex gap-2">
        <button onClick={cancel} disabled={pending} className="btn btn-primary btn-sm flex-1">
          {pending ? <Loader2 className="size-4 animate-spin" /> : <XCircle className="size-4" />} Yes, withdraw
        </button>
        <button onClick={() => setAsking(false)} disabled={pending} className="btn btn-ghost btn-sm flex-1">Keep it</button>
      </div>
    </div>
  );
}

export function ProfileForm({ name, phone }: { name: string; phone: string }) {
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [msg, setMsg] = useState<{ text: string; tone: "ok" | "error" } | null>(null);
  const [pending, setPending] = useState(false);
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const f = new FormData(e.currentTarget);
    setPending(true);
    setErrors({});
    setMsg(null);
    try {
      await api("/api/account/me", { method: "PATCH", json: { name: f.get("name"), phone: f.get("phone") || null } });
      setMsg({ text: "Saved.", tone: "ok" });
    } catch (err) {
      if (err instanceof ClientApiError && Object.keys(err.errors).length) setErrors(err.errors);
      else setMsg({ text: err instanceof Error ? err.message : "Could not save.", tone: "error" });
    } finally {
      setPending(false);
    }
  }
  return (
    <form onSubmit={submit} className="space-y-4" noValidate>
      <div>
        <label className="label" htmlFor="name">Full name</label>
        <input id="name" name="name" defaultValue={name} required autoComplete="name" className="field" aria-invalid={!!errors.name} />
        <FieldError msg={errors.name} />
      </div>
      <div>
        <label className="label" htmlFor="phone">Phone / WhatsApp</label>
        <input id="phone" name="phone" type="tel" defaultValue={phone} autoComplete="tel" placeholder="+8801XXXXXXXXX" className="field" aria-invalid={!!errors.phone} />
        <FieldError msg={errors.phone} />
      </div>
      {msg && <FormAlert msg={msg.text} tone={msg.tone} />}
      <button className="btn btn-dark" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <Save className="size-4" />} Save details
      </button>
    </form>
  );
}

export function PasswordForm() {
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [msg, setMsg] = useState<{ text: string; tone: "ok" | "error" } | null>(null);
  const [pending, setPending] = useState(false);
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    setErrors({});
    setMsg(null);
    if (f.get("newPassword") !== f.get("confirm")) {
      setErrors({ confirm: "Passwords don't match" });
      return;
    }
    setPending(true);
    try {
      await api("/api/account/password", { json: { currentPassword: f.get("currentPassword"), newPassword: f.get("newPassword") } });
      form.reset();
      setMsg({ text: "Password changed. Your other devices have been signed out.", tone: "ok" });
    } catch (err) {
      if (err instanceof ClientApiError && Object.keys(err.errors).length) setErrors(err.errors);
      else setMsg({ text: err instanceof Error ? err.message : "Could not change the password.", tone: "error" });
    } finally {
      setPending(false);
    }
  }
  return (
    <form onSubmit={submit} className="space-y-4" noValidate>
      <div>
        <label className="label" htmlFor="currentPassword">Current password</label>
        <input id="currentPassword" name="currentPassword" type="password" required autoComplete="current-password" className="field" aria-invalid={!!errors.currentPassword} />
        <FieldError msg={errors.currentPassword} />
      </div>
      <div>
        <label className="label" htmlFor="newPassword">New password</label>
        <input id="newPassword" name="newPassword" type="password" required minLength={10} autoComplete="new-password" className="field" aria-invalid={!!errors.newPassword} />
        <p className="mt-1 text-xs text-slate">At least 10 characters.</p>
        <FieldError msg={errors.newPassword} />
      </div>
      <div>
        <label className="label" htmlFor="confirm">Confirm new password</label>
        <input id="confirm" name="confirm" type="password" required autoComplete="new-password" className="field" aria-invalid={!!errors.confirm} />
        <FieldError msg={errors.confirm} />
      </div>
      {msg && <FormAlert msg={msg.text} tone={msg.tone} />}
      <button className="btn btn-dark" disabled={pending}>
        {pending ? <Loader2 className="size-4 animate-spin" /> : <KeyRound className="size-4" />} Change password
      </button>
    </form>
  );
}

export function SignOutButton() {
  const [pending, setPending] = useState(false);
  return (
    <button
      className="btn btn-ghost"
      disabled={pending}
      onClick={async () => {
        setPending(true);
        try {
          await api("/api/account/logout", { method: "POST" });
        } finally {
          // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- full reload so server components see the changed session cookie
          window.location.assign("/");
        }
      }}
    >
      {pending ? <Loader2 className="size-4 animate-spin" /> : <LogOut className="size-4" />} Sign out
    </button>
  );
}
