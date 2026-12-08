import { NextResponse, type NextRequest } from "next/server";

/** Guest account pages anyone may open (signed in or not). */
const PUBLIC_ACCOUNT = new Set(["/account/login", "/account/signup", "/account/verify", "/account/forgot", "/account/reset"]);

/**
 * Optimistic redirect only: sends visitors without a session cookie to the right login page.
 * Real authorisation happens in the Rust API on every request.
 */
export function proxy(request: NextRequest) {
  const { pathname, search } = request.nextUrl;
  const isAdmin = pathname === "/admin" || pathname.startsWith("/admin/");
  if (isAdmin ? pathname === "/admin/login" : PUBLIC_ACCOUNT.has(pathname)) return NextResponse.next();
  const cookie = isAdmin ? "lakeviewstay_session" : "lakeviewstay_guest";
  if (!request.cookies.has(cookie)) {
    const url = request.nextUrl.clone();
    url.pathname = isAdmin ? "/admin/login" : "/account/login";
    url.search = `?next=${encodeURIComponent(pathname + search)}`;
    return NextResponse.redirect(url);
  }
  return NextResponse.next();
}

export const config = { matcher: ["/admin", "/admin/:path*", "/account", "/account/:path*"] };
