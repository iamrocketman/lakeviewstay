import { cache } from "react";
import { apiGet, type PublicSettings } from "./api";

export type { PublicSettings };

const FALLBACK: PublicSettings = { businessName: "Lakeview Stay", phone: "", whatsapp: "", email: "", address: "Uttara, Dhaka, Bangladesh", facebookUrl: "", instagramUrl: "" };

/** Contact details configured in Admin → Settings (deduplicated per request). */
export const getSettings = cache(async (): Promise<PublicSettings> => {
  try {
    return await apiGet<PublicSettings>("/api/settings");
  } catch {
    return FALLBACK;
  }
});

export { whatsappLink } from "./whatsapp";
