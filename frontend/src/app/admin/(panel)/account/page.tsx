"use client";

import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ErrorNote, FieldError, PageHeader, useAction } from "@/components/admin/kit";
import { api } from "@/lib/client";
import { NotificationsCard } from "@/components/admin/NotificationsCard";

export default function AccountPage() {
  const act = useAction();
  const [done, setDone] = useState(false);
  async function submit(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    if (f.get("newPassword") !== f.get("confirm")) return act.setError("The new passwords do not match");
    if (await act.run("pw", () => api("/api/auth/password", { json: { currentPassword: f.get("currentPassword"), newPassword: f.get("newPassword") } }))) {
      form.reset();
      setDone(true);
    }
  }
  return (
    <div className="max-w-xl space-y-6">
      <PageHeader title="Account" description="Notifications for your devices, and your password." />
      <NotificationsCard />
      <Card>
        <CardContent>
          <h2 className="font-bold">Change password</h2>
          <p className="mb-4 text-sm text-muted-foreground">Other signed-in sessions are signed out.</p>
          <form onSubmit={submit} className="space-y-4">
            <div className="space-y-1.5"><Label htmlFor="cp">Current password</Label><Input id="cp" name="currentPassword" type="password" required autoComplete="current-password" /><FieldError e={act.fieldErrors} name="currentPassword" /></div>
            <div className="space-y-1.5"><Label htmlFor="np">New password (min 12 characters)</Label><Input id="np" name="newPassword" type="password" minLength={12} required autoComplete="new-password" /><FieldError e={act.fieldErrors} name="newPassword" /></div>
            <div className="space-y-1.5"><Label htmlFor="cf">Confirm new password</Label><Input id="cf" name="confirm" type="password" minLength={12} required autoComplete="new-password" /></div>
            <ErrorNote>{act.error}</ErrorNote>
            {done && <p className="text-sm text-emerald-700" role="status">Password changed.</p>}
            <Button disabled={act.busy === "pw"}>Change password</Button>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
