import { redirect } from "next/navigation";
import { ApiError, apiGet, type Schemas } from "./api";

export type Guest = Schemas["GuestUser"];

/** GET with the guest session; a missing or expired session goes to the sign-in page. */
export async function guestGet<T>(path: string, back = "/account"): Promise<T> {
  try {
    return await apiGet<T>(path, { guest: true });
  } catch (e) {
    if (e instanceof ApiError && e.status === 401) redirect(`/account/login?next=${encodeURIComponent(back)}`);
    throw e;
  }
}
