/**
 * Server-side access to the Rust API (server components / route handlers only).
 * All business logic lives in the Rust backend; this module only fetches JSON.
 * API_INTERNAL_URL is a server-only env var (never exposed to the browser).
 */
import { cookies } from "next/headers";
import type { components } from "./api-types";

export type Schemas = components["schemas"];
export type PublicProperty = Schemas["PublicProperty"];
export type PropertyDetail = Schemas["PropertyDetail"];
export type PublicSettings = Schemas["PublicSettings"];
export type AmenityDto = Schemas["AmenityDto"];
export type ReviewDto = Schemas["ReviewDto"];

export const SESSION_COOKIE = "lakeviewstay_session";

function base() {
  return (process.env.API_INTERNAL_URL || "http://127.0.0.1:8080").replace(/\/$/, "");
}

export class ApiError extends Error {
  constructor(
    public status: number,
    public body: Schemas["ErrorBody"] | null,
  ) {
    super(body?.message ?? `API error ${status}`);
  }
}

/** GET a JSON resource from the API. `auth` forwards the admin session cookie. */
export async function apiGet<T>(path: string, opts: { auth?: boolean } = {}): Promise<T> {
  const headers: Record<string, string> = { accept: "application/json" };
  if (opts.auth) {
    const c = (await cookies()).get(SESSION_COOKIE);
    if (c) headers.cookie = `${SESSION_COOKIE}=${c.value}`;
  }
  const res = await fetch(`${base()}${path}`, { headers, cache: "no-store" });
  if (!res.ok) {
    let body: Schemas["ErrorBody"] | null = null;
    try {
      body = await res.json();
    } catch {}
    throw new ApiError(res.status, body);
  }
  return (await res.json()) as T;
}

/** Like apiGet but returns null on 404. */
export async function apiGetOrNull<T>(path: string, opts: { auth?: boolean } = {}): Promise<T | null> {
  try {
    return await apiGet<T>(path, opts);
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return null;
    throw e;
  }
}
