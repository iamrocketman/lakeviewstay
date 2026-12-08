"use client";
/**
 * Browser-side calls to the Rust API through the same-origin /api/* rewrite
 * (so the HttpOnly session cookie is first-party and CSRF origin checks pass).
 */
import type { components } from "./api-types";

export type Schemas = components["schemas"];
type ErrorBody = Schemas["ErrorBody"];

export class ClientApiError extends Error {
  status: number;
  code: string;
  errors: Record<string, string>;
  data: unknown;
  constructor(status: number, body: Partial<ErrorBody> | null) {
    super(body?.message || (status === 0 ? "Network error — please check your connection." : `Request failed (${status})`));
    this.status = status;
    this.code = body?.code ?? "ERROR";
    this.errors = (body?.errors as Record<string, string>) ?? {};
    this.data = body?.data;
  }
}

export async function api<T = unknown>(path: string, init: { method?: string; json?: unknown; form?: FormData } = {}): Promise<T> {
  const headers: Record<string, string> = { accept: "application/json" };
  let body: BodyInit | undefined;
  if (init.form) body = init.form;
  else if (init.json !== undefined) {
    headers["content-type"] = "application/json";
    body = JSON.stringify(init.json);
  }
  let res: Response;
  try {
    res = await fetch(path, { method: init.method ?? (body ? "POST" : "GET"), headers, body, credentials: "same-origin", cache: "no-store" });
  } catch {
    throw new ClientApiError(0, null);
  }
  if (res.status === 401 && path.startsWith("/api/admin") && typeof window !== "undefined") {
    // eslint-disable-next-line @next/next/no-location-assign-relative-destination -- full reload so server components see the changed session cookie
    window.location.href = `/admin/login?next=${encodeURIComponent(window.location.pathname)}`;
  }
  if (!res.ok) {
    let b: Partial<ErrorBody> | null = null;
    try {
      b = await res.json();
    } catch {}
    throw new ClientApiError(res.status, b);
  }
  if (res.status === 204) return undefined as T;
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
}
