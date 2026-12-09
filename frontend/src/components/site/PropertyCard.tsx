import Link from "next/link";
import { Bath, BedDouble, MapPin, Ruler, Users } from "lucide-react";
import type { PublicProperty } from "@/lib/api";
import { formatBDT } from "@/lib/pricing";
import { AmenityIcon } from "../icons";
import { PropertyPhoto } from "./PropertyPhoto";

/** Card-length location: drop house/road numbers and the country ("Sector 10, Uttara, Dhaka"). */
function shortLocation(p: PublicProperty) {
  const parts = (p.approxLocation || "")
    .split(",")
    .map((x) => x.trim())
    .filter((x) => x && !/^(house|road|flat|apt|apartment|plot|block)\b/i.test(x) && !/^bangladesh$/i.test(x));
  return parts.length ? parts.slice(-3).join(", ") : [p.area, p.city].filter(Boolean).join(", ");
}

const MAX_AMENITIES = 4;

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
        <p className="flex min-w-0 items-center gap-1 text-xs font-medium uppercase tracking-wide text-slate">
          <MapPin className="size-3.5 shrink-0 text-brand" aria-hidden /> <span className="truncate">{shortLocation(p)}</span>
        </p>
        <h3 className="mt-1.5 text-lg font-bold leading-snug">
          <Link href={href} className="hover:text-brand">
            {p.name}
          </Link>
        </h3>
        <dl className={`mt-4 grid ${p.sizeSqft ? "grid-cols-4" : "grid-cols-3"} divide-x divide-line rounded-2xl bg-ivory px-1 py-2.5 text-center`}>
          {[
            { icon: BedDouble, value: p.bedrooms, label: p.bedrooms === 1 ? "Bedroom" : "Bedrooms" },
            { icon: Bath, value: p.bathrooms, label: p.bathrooms === 1 ? "Bath" : "Baths" },
            { icon: Users, value: p.maxGuests, label: "Guests" },
            ...(p.sizeSqft ? [{ icon: Ruler, value: p.sizeSqft.toLocaleString("en-US"), label: "Sq ft" }] : []),
          ].map(({ icon: Icon, value, label }) => (
            <div key={label} className="flex min-w-0 flex-col items-center gap-0.5 px-0.5">
              <Icon className="size-4 text-slate" aria-hidden />
              <dt className="order-last text-[10.5px] leading-tight tracking-tight text-slate">{label}</dt>
              <dd className="text-sm font-bold leading-tight">{value}</dd>
            </div>
          ))}
        </dl>
        {p.amenities.length > 0 && (
          <ul className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 text-xs text-charcoal/75" aria-label="Amenities">
            {p.amenities.slice(0, MAX_AMENITIES).map((amenity) => (
              <li key={amenity.id} className="flex items-center gap-1" title={amenity.name}>
                <AmenityIcon name={amenity.icon} className="size-3.5 text-slate" /> {amenity.name}
              </li>
            ))}
            {p.amenities.length > MAX_AMENITIES && <li className="font-semibold text-slate">+{p.amenities.length - MAX_AMENITIES} more</li>}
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
