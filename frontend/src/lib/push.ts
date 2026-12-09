"use client";
/**
 * Web Push for the admin app: service worker at /admin/sw.js (scope /admin), subscription
 * sent to the API, which encrypts and sends notifications itself (no third-party service).
 */
import { api, type Schemas } from "./client";

export type PushInfo = Schemas["PushInfo"];

export const SW_URL = "/admin/sw.js";
/** "/admin", not "/admin/": the inbox is /admin and must be controlled too (see next.config). */
export const SW_SCOPE = "/admin";

export function pushSupported() {
  return typeof window !== "undefined" && "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
}

/** iPhone/iPad (including iPadOS that reports itself as a Mac). */
export function isIOS() {
  if (typeof navigator === "undefined") return false;
  return /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
}

/** Opened from the home screen as an installed app. */
export function isStandalone() {
  if (typeof window === "undefined") return false;
  return window.matchMedia("(display-mode: standalone)").matches || (navigator as Navigator & { standalone?: boolean }).standalone === true;
}

export async function registration() {
  return navigator.serviceWorker.register(SW_URL, { scope: SW_SCOPE, updateViaCache: "none" });
}

/** This device's current subscription endpoint, if any. */
export async function currentEndpoint(): Promise<string | null> {
  if (!pushSupported()) return null;
  const reg = await navigator.serviceWorker.getRegistration(SW_SCOPE);
  const sub = await reg?.pushManager.getSubscription();
  return sub?.endpoint ?? null;
}

function b64urlToBytes(s: string) {
  const pad = "=".repeat((4 - (s.length % 4)) % 4);
  const raw = atob((s + pad).replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(raw, (c) => c.charCodeAt(0));
}

function deviceName() {
  const ua = navigator.userAgent;
  const os = isIOS() ? "iPhone/iPad" : /Android/.test(ua) ? "Android" : /Mac/.test(ua) ? "Mac" : /Windows/.test(ua) ? "Windows" : /Linux/.test(ua) ? "Linux" : "Device";
  const br = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "Browser";
  return `${os} · ${br}`;
}

/** Ask permission (must be called from a button press) and register this device. */
export async function enablePush(publicKey: string): Promise<PushInfo> {
  const perm = await Notification.requestPermission();
  if (perm !== "granted") throw new Error(perm === "denied" ? "Notifications are blocked for this site. Allow them in the browser or phone settings, then try again." : "Notifications were not allowed.");
  const reg = await registration();
  await navigator.serviceWorker.ready;
  let sub = await reg.pushManager.getSubscription();
  const key = b64urlToBytes(publicKey);
  // a subscription made with an older server key would be rejected by the push service
  const old = sub?.options.applicationServerKey;
  if (sub && old && !equal(new Uint8Array(old), key)) {
    await sub.unsubscribe();
    sub = null;
  }
  try {
    sub ??= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  } catch (e) {
    throw new Error(await subscribeHelp(e));
  }
  const j = sub.toJSON();
  return api<PushInfo>("/api/admin/push/subscribe", { json: { endpoint: j.endpoint, keys: j.keys, device: deviceName() } });
}

export async function disablePush(): Promise<PushInfo> {
  const reg = await navigator.serviceWorker.getRegistration(SW_SCOPE);
  const sub = await reg?.pushManager.getSubscription();
  if (!sub) return api<PushInfo>("/api/admin/push");
  const endpoint = sub.endpoint;
  await sub.unsubscribe().catch(() => {});
  return api<PushInfo>("/api/admin/push/unsubscribe", { json: { endpoint } });
}

function equal(a: Uint8Array, b: Uint8Array) {
  return a.length === b.length && a.every((v, i) => v === b[i]);
}

/** Same tag the API shows for each device: first 16 hex chars of SHA-256(endpoint). */
export async function endpointTag(endpoint: string) {
  const h = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(endpoint)));
  return Array.from(h.slice(0, 8), (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Turn the browser's terse push-service error into steps the host can follow. */
async function subscribeHelp(e: unknown): Promise<string> {
  const brave = await (navigator as Navigator & { brave?: { isBrave(): Promise<boolean> } }).brave?.isBrave().catch(() => false);
  if (brave)
    return "Brave blocks push notifications by default. Open brave://settings/privacy, turn on \"Use Google services for push messaging\", restart Brave, then try again.";
  const msg = e instanceof Error ? e.message : "";
  return `This browser's push service did not respond${msg ? ` (${msg})` : ""}. Check your connection and try again, or use Chrome, Edge, Firefox or Safari.`;
}
