import Link from "next/link";
import { Bath, BedDouble, MapPin, Ruler, Users } from "lucide-react";
import type { PublicProperty } from "@/lib/api";
import { formatBDT } from "@/lib/pricing";
import { AmenityIcon } from "../icons";
import { PropertyPhoto } from "./PropertyPhoto";

export function PropertyCard({
  p,
  available,
  query,
  priority,
}: {
  p: PublicProperty;
  available?: boolean | null;
  query?: string;
  priority?: boolean;
}) {
  const href = `/properties/${p.slug}${query ? `?${query}` : ""}`;
  const img = p.images[0];
  return (
    <article className="group card overflow-hidden transition-shadow hover:shadow-float">
      <Link href={href} className="block" aria-label={`View ${p.name}`}>
        <div className="relative aspect-[4/3] overflow-hidden">
          <PropertyPhoto
            src={img?.url}
            alt={img?.alt || p.name}
            sizes="(min-width:1024px) 33vw, (min-width:640px) 50vw, 100vw"
            priority={priority}
            className="transition-transform duration-700 group-hover:scale-[1.03]"
          />
          <div className="absolute left-3 top-3 flex gap-2">
            {available === true && <span className="badge bg-white/95 text-emerald-700 shadow">Available for your dates</span>}
            {available === false && <span className="badge bg-white/95 text-brand shadow">Not available for your dates</span>}
            {p.isPlaceholder && <span className="badge bg-amber-100 text-amber-800">Details coming soon</span>}
          </div>
        </div>
      </Link>
      <div className="p-5">
        <p className="flex items-center gap-1 text-xs text-slate">
          <MapPin className="size-3.5" aria-hidden /> {p.approxLocation || `${p.area}, ${p.city}`}
        </p>
        <h3 className="mt-1 text-lg font-bold leading-snug">
          <Link href={href} className="hover:text-brand">
            {p.name}
          </Link>
        </h3>
        <ul className="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-sm text-charcoal/80">
          <li className="flex items-center gap-1.5"><BedDouble className="size-4 text-slate" aria-hidden />{p.bedrooms} bedroom{p.bedrooms === 1 ? "" : "s"}</li>
          <li className="flex items-center gap-1.5"><Bath className="size-4 text-slate" aria-hidden />{p.bathrooms} bath{p.bathrooms === 1 ? "" : "s"}</li>
          <li className="flex items-center gap-1.5"><Users className="size-4 text-slate" aria-hidden />Up to {p.maxGuests}</li>
          {p.sizeSqft ? <li className="flex items-center gap-1.5"><Ruler className="size-4 text-slate" aria-hidden />{p.sizeSqft.toLocaleString("en-US")} sq ft</li> : null}
        </ul>
        {p.amenities.length > 0 && (
          <ul className="mt-3 flex flex-wrap gap-1.5" aria-label="Amenities">
            {p.amenities.slice(0, 5).map((amenity) => (
              <li key={amenity.id} className="badge bg-ivory text-charcoal/80" title={amenity.name}>
                <AmenityIcon name={amenity.icon} className="size-3.5" /> {amenity.name}
              </li>
            ))}
            {p.amenities.length > 5 && <li className="badge bg-ivory text-slate">+{p.amenities.length - 5}</li>}
          </ul>
        )}
        <div className="mt-5 flex items-end justify-between gap-3 border-t border-line pt-4">
          <p>
            {p.nightlyPrice > 0 ? (
              <>
                <span className="text-xl font-bold">{formatBDT(p.nightlyPrice)}</span>
                <span className="text-sm text-slate"> / night</span>
              </>
            ) : (
              <span className="text-sm font-semibold text-slate">Price on request</span>
            )}
          </p>
          <Link href={href} className="btn btn-dark btn-sm">
            View details
          </Link>
        </div>
      </div>
    </article>
  );
}
