"use client";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { ErrorNote, FieldError, fmtDateTime, Loading, PageHeader, useAction, useLoad } from "@/components/admin/kit";
import { api, type Schemas } from "@/lib/client";

export default function UsersPage() {
  const { data, error, reload } = useLoad<Schemas["UserDto"][]>("/api/admin/users");
  const act = useAction();
  async function add(e: React.FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const form = e.currentTarget;
    const f = new FormData(form);
    if (await act.run("add", () => api("/api/admin/users", { json: { email: f.get("email"), name: f.get("name") || null, role: f.get("role"), password: f.get("password") } }))) {
      form.reset();
      reload();
    }
  }
  const patch = async (id: string, json: Record<string, unknown>) => (await act.run("p", () => api(`/api/admin/users/${id}`, { method: "PATCH", json }))) && reload();
  return (
    <div className="max-w-4xl">
      <PageHeader title="Users" description="Administrators can manage everything. Staff can handle bookings, payments, manual blocks, photos, reviews and calendar syncs; property details, calendar connections, settings and users are administrator-only." />
      <ErrorNote>{error || act.error}</ErrorNote>
      {!data ? <Loading /> : (
        <div className="mb-6 overflow-hidden rounded-xl border bg-card">
          <Table>
            <TableHeader><TableRow><TableHead>User</TableHead><TableHead>Role</TableHead><TableHead>Last sign-in</TableHead><TableHead /></TableRow></TableHeader>
            <TableBody>
              {data.map((u) => (
                <TableRow key={u.id} className={u.isActive ? "" : "opacity-50"}>
                  <TableCell><span className="block font-medium">{u.name || u.email}</span><span className="text-xs text-muted-foreground">{u.email}</span></TableCell>
                  <TableCell>
                    <select className="h-8 rounded-md border bg-card px-2 text-sm" value={u.role} onChange={(e) => patch(u.id, { role: e.target.value })} aria-label="Role">
                      <option value="ADMIN">Admin</option><option value="STAFF">Staff</option>
                    </select>
                  </TableCell>
                  <TableCell className="text-sm">{fmtDateTime(u.lastLoginAt)}</TableCell>
                  <TableCell className="text-right"><Button size="sm" variant="outline" onClick={() => patch(u.id, { isActive: !u.isActive })}>{u.isActive ? "Deactivate" : "Reactivate"}</Button></TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
      <Card>
        <CardHeader><CardTitle>Add user</CardTitle></CardHeader>
        <CardContent>
          <form onSubmit={add} className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5"><Label htmlFor="ue">Email</Label><Input id="ue" name="email" type="email" required /><FieldError e={act.fieldErrors} name="email" /></div>
            <div className="space-y-1.5"><Label htmlFor="un">Name</Label><Input id="un" name="name" /></div>
            <div className="space-y-1.5"><Label htmlFor="ur">Role</Label><select id="ur" name="role" className="h-9 w-full rounded-md border bg-card px-3 text-sm"><option value="STAFF">Staff</option><option value="ADMIN">Admin</option></select></div>
            <div className="space-y-1.5"><Label htmlFor="up">Initial password (min 12 characters)</Label><Input id="up" name="password" type="password" minLength={12} required autoComplete="new-password" /><FieldError e={act.fieldErrors} name="password" /></div>
            <div><Button disabled={act.busy === "add"}>Create user</Button></div>
          </form>
        </CardContent>
      </Card>
    </div>
  );
}
