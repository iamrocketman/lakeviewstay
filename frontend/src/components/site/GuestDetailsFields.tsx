"use client";

import { useEffect, useRef, useState } from "react";
import { Camera, IdCard, Loader2, Lock, RefreshCw } from "lucide-react";
import { api, type Schemas } from "@/lib/client";

const FALLBACK_TERMS =
  "I confirm these details are true. I agree to the house rules, and I will pay for any damage to, or loss of, the apartment, its furniture or its contents during my stay.";

/**
 * Shrinks a phone photo to a JPEG of at most ~1800 px before upload. This keeps uploads fast
 * on mobile data, converts formats such as HEIC where the browser can read them, and drops
 * EXIF data (including GPS location) because the canvas only copies pixels.
 */
async function shrinkPhoto(file: File): Promise<string> {
  const bmp = await createImageBitmap(file, { imageOrientation: "from-image" });
  const scale = Math.min(1, 1800 / Math.max(bmp.width, bmp.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(bmp.width * scale);
  canvas.height = Math.round(bmp.height * scale);
  canvas.getContext("2d")!.drawImage(bmp, 0, 0, canvas.width, canvas.height);
  bmp.close();
  return canvas.toDataURL("image/jpeg", 0.85);
}

function Err({ msg }: { msg?: string }) {
  return msg ? <p className="mt-1 text-sm text-brand">{msg}</p> : null;
}

/** Extra details guests give with a request: address, emergency contact, other adults, ID photo, agreement. */
export function GuestDetailsFields({ guests, errors }: { guests: number; errors: Record<string, string> }) {
  const [photo, setPhoto] = useState("");
  const [photoErr, setPhotoErr] = useState("");
  const [busy, setBusy] = useState(false);
  const [terms, setTerms] = useState<Schemas["BookingTerms"] | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    api<Schemas["BookingTerms"]>("/api/booking-terms").then(setTerms).catch(() => {});
  }, []);

  async function pick(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    setPhotoErr("");
    if (file.size > 25 * 1024 * 1024) return setPhotoErr("That file is too large. Please choose a photo under 25 MB.");
    setBusy(true);
    try {
      setPhoto(await shrinkPhoto(file));
    } catch {
      setPhotoErr("This photo couldn't be read. Please choose a JPEG or PNG, or take a new photo.");
    } finally {
      setBusy(false);
    }
  }

  const others = Math.max(0, guests - 1);

  return (
    <fieldset className="space-y-4 border-t border-line pt-4">
      <legend className="mb-1 font-display font-bold">Stay details</legend>
      <p className="-mt-1 text-xs leading-relaxed text-slate">We ask every guest for these before we confirm a stay, for the building&apos;s security and your safety.</p>

      <div>
        <label className="label" htmlFor="bw-address">Permanent home address</label>
        <textarea id="bw-address" name="homeAddress" rows={2} required maxLength={300} autoComplete="street-address" className="field" placeholder="House, road, area, city" aria-invalid={!!errors.homeAddress} />
        <Err msg={errors.homeAddress} />
      </div>

      <div className="grid gap-3 sm:grid-cols-2">
        <div>
          <label className="label" htmlFor="bw-em-name">Emergency contact</label>
          <input id="bw-em-name" name="emergencyName" required maxLength={120} className="field" placeholder="Full name" aria-invalid={!!errors.emergencyName} />
          <Err msg={errors.emergencyName} />
        </div>
        <div>
          <label className="label" htmlFor="bw-em-phone">Their phone</label>
          <input id="bw-em-phone" name="emergencyPhone" type="tel" required className="field" placeholder="+8801XXXXXXXXX" aria-invalid={!!errors.emergencyPhone} />
          <Err msg={errors.emergencyPhone} />
        </div>
      </div>

      {others > 0 && (
        <div>
          <p className="label">Other adults staying</p>
          <div className="space-y-2">
            {Array.from({ length: others }, (_, i) => (
              <input key={i} name="otherAdults" maxLength={120} className="field" placeholder={`Guest ${i + 2}: full name`} aria-label={`Guest ${i + 2} full name`} aria-invalid={!!errors[`otherAdults.${i}`]} />
            ))}
          </div>
          <p className="mt-1 text-xs text-slate">Leave blank for children under 18.</p>
          <Err msg={errors.otherAdults ?? Object.entries(errors).find(([k]) => k.startsWith("otherAdults."))?.[1]} />
        </div>
      )}

      <div>
        <p className="label">Photo of your ID</p>
        <input ref={fileRef} type="file" accept="image/*" capture="environment" className="sr-only" onChange={pick} tabIndex={-1} aria-hidden />
        <input type="hidden" name="idPhoto" value={photo} />
        {photo ? (
          <div className="flex items-center gap-3 rounded-2xl border border-line p-2">
            {/* eslint-disable-next-line @next/next/no-img-element -- local preview of a data URL, never uploaded anywhere but our API */}
            <img src={photo} alt="Your ID photo" className="h-16 w-24 rounded-xl object-cover" />
            <span className="min-w-0 flex-1 text-sm font-semibold text-emerald-700">ID photo added</span>
            <button type="button" onClick={() => fileRef.current?.click()} className="btn btn-ghost btn-sm">
              <RefreshCw className="size-3.5" aria-hidden /> Change
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={() => fileRef.current?.click()}
            disabled={busy}
            className={`flex w-full items-center gap-3 rounded-2xl border-2 border-dashed p-4 text-left transition hover:border-brand hover:bg-brand/5 ${errors.idPhoto || photoErr ? "border-brand" : "border-line"}`}
          >
            <span className="grid size-10 shrink-0 place-items-center rounded-xl bg-brand/10 text-brand">
              {busy ? <Loader2 className="size-5 animate-spin" /> : <IdCard className="size-5" />}
            </span>
            <span className="text-sm">
              <span className="block font-semibold">{busy ? "Preparing photo…" : "Add NID, passport or driving licence"}</span>
              <span className="flex items-center gap-1 text-xs text-slate"><Camera className="size-3.5" aria-hidden /> Take a photo or choose one</span>
            </span>
          </button>
        )}
        <Err msg={photoErr || errors.idPhoto} />
      </div>

      <label className={`flex items-start gap-3 rounded-2xl p-3 text-sm leading-relaxed ${errors.acceptTerms ? "bg-brand-soft" : "bg-ivory"}`}>
        <input type="checkbox" name="acceptTerms" required className="mt-1 size-4 shrink-0 accent-brand" />
        <span>
          {terms?.text ?? FALLBACK_TERMS}{" "}
          <a href="#rules-h" className="font-semibold text-brand hover:underline">Read the house rules</a>
        </span>
      </label>
      <Err msg={errors.acceptTerms} />

      <p className="flex items-start gap-2 text-xs leading-relaxed text-slate">
        <Lock className="mt-0.5 size-3.5 shrink-0" aria-hidden />
        <span>
          Only the owner can see your ID and these details. Your ID photo is deleted {terms?.keepIdDaysAfterStay ?? 90} days after check-out
          ({terms?.keepIdDaysIfCancelled ?? 30} days if the request is cancelled).
        </span>
      </p>
    </fieldset>
  );
}
