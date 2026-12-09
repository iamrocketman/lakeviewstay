import type { NextConfig } from "next";

const securityHeaders = [
  { key: "X-Content-Type-Options", value: "nosniff" },
  { key: "Referrer-Policy", value: "strict-origin-when-cross-origin" },
  { key: "X-Frame-Options", value: "SAMEORIGIN" },
  { key: "Permissions-Policy", value: "camera=(), microphone=(), geolocation=()" },
  { key: "Strict-Transport-Security", value: "max-age=63072000; includeSubDomains; preload" },
];

// Server-only: where the Rust API lives (e.g. https://lakeviewstay-api.fly.dev). Never NEXT_PUBLIC_.
const API = (process.env.API_INTERNAL_URL || "http://127.0.0.1:8080").replace(/\/$/, "");

const nextConfig: NextConfig = {
  // Booking/availability pages must always render fresh per request; we use the
  // classic dynamic rendering model (connection()) rather than Cache Components.
  cacheComponents: false,
  // Docker/Fly builds set NEXT_OUTPUT=standalone (frontend/Dockerfile); Vercel and dev don't.
  output: process.env.NEXT_OUTPUT === "standalone" ? "standalone" : undefined,
  poweredByHeader: false,
  images: {
    formats: ["image/avif", "image/webp"],
    // Property photos are served by the Rust API at /api/images/{id} (proxied below).
    localPatterns: [{ pathname: "/api/images/**" }, { pathname: "/brand/**" }],
  },
  // The browser only ever talks to this origin; /api/* is proxied to the Rust backend so the
  // session cookie is first-party and the backend's Origin check sees the site's own origin.
  async rewrites() {
    return [{ source: "/api/:path*", destination: `${API}/api/:path*` }];
  },
  async headers() {
    return [
      { source: "/:path*", headers: securityHeaders },
      { source: "/admin/:path*", headers: [{ key: "X-Robots-Tag", value: "noindex, nofollow" }, { key: "Cache-Control", value: "no-store" }] },
      // The admin service worker lives in /admin/ but must also control the /admin page itself
      // (the inbox and the installed app's start page), so it is allowed the wider scope "/admin".
      { source: "/admin/sw.js", headers: [{ key: "Service-Worker-Allowed", value: "/admin" }, { key: "Content-Type", value: "application/javascript; charset=utf-8" }] },
    ];
  },
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
};

export default nextConfig;
