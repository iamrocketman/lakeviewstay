import type { Metadata } from "next";
import Link from "next/link";
import { notFound } from "next/navigation";
import { Bath, BedDouble, ChevronLeft, Clock, DoorOpen, Info, MapPin, Ruler, Star, Users } from "lucide-react";
import { AmenityIcon } from "@/components/icons";
import { BookingWidget } from "@/components/site/BookingWidget";
import { Gallery } from "@/components/site/Gallery";
import { RichDescription } from "@/components/site/RichDescription";
import { apiGetOrNull, type PropertyDetail } from "@/lib/api";
import { formatDate, formatTime } from "@/lib/dates";
import { formatBDT } from "@/lib/pricing";
import { getSettings, whatsappLink } from "@/lib/settings";

const SLUG_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

async function load(slug: string) {
  if (!SLUG_RE.test(slug) || slug.length > 80) return null;
  return apiGetOrNull<PropertyDetail>(`/api/properties/${slug}`);
}

export async function generateMetadata({ params }: PageProps<"/properties/[slug]">): Promise<Metadata> {
  const { slug } = await params;
  const p = await load(slug);
  if (!p) return { title: "Apartment not found", robots: { index: false } };
  const description = (p.summary || p.description || `Furnished apartment in ${p.approxLocation || "Uttara, Dhaka"}.`).slice(0, 160);
  const img = p.images[0];
  return {
    title: p.name,
    description,
    alternates: { canonical: `/properties/${p.slug}` },
    robots: p.isPlaceholder ? { index: false, follow: true } : undefined,
    openGraph: { title: p.name, description, type: "website", url: `/properties/${p.slug}`, images: img ? [{ url: img.url, alt: img.alt || p.name }] : undefined },
  };
}

function one(v: string | string[] | undefined) {
  return Array.isArray(v) ? v[0] : v;
}

export default async function PropertyPage({ params, searchParams }: PageProps<"/properties/[slug]">) {
  const [{ slug }, sp] = await Promise.all([params, searchParams]);
  const [p, settings] = await Promise.all([load(slug), getSettings()]);
  if (!p) notFound();

  const wa = whatsappLink(settings.whatsapp, `Hello Lakeview Stay, I'm interested in ${p.name}.`);
  const hasPin = p.latitude != null && p.longitude != null;
  const mapQuery = hasPin ?`${p.latitude},${p.longitude}` : `${p.approxLocation || `${p.area}, ${p.city}`}, Bangladesh`;
  const avgRating = p.reviews.length ? p.reviews.reduce((a, r) => a + r.rating, 0) / p.reviews.length : null;
  const siteUrl = process.env.NEXT_PUBLIC_SITE_URL || "http://localhost:3000";

  const ld = {
    "@context": "https://schema.org",
    "@type": "Apartment",
    name: p.name,
    description: p.summary || p.description,
    url: `${siteUrl}/properties/${p.slug}`,
    image: p.images.map((i) => new URL(i.url, siteUrl).toString()),
    numberOfRooms: p.bedrooms,
    numberOfBedrooms: p.bedrooms,
    numberOfBathroomsTotal: p.bathrooms,
    occupancy: { "@type": "QuantitativeValue", maxValue: p.maxGuests },
    ...(p.sizeSqft ? { floorSize: { "@type": "QuantitativeValue", value: p.sizeSqft, unitCode: "FTK" } } : {}),
    amenityFeature: p.amenities.map((a) => ({ "@type": "LocationFeatureSpecification", name: a.name, value: true })),
    address: { "@type": "PostalAddress", addressLocality: p.area || "Uttara", addressRegion: p.city || "Dhaka", addressCountry: "BD" },
    ...(p.latitude != null && p.longitude != null ? { geo: { "@type": "GeoCoordinates", latitude: p.latitude, longitude: p.longitude } } : {}),
    ...(avgRating ? { aggregateRating: { "@type": "AggregateRating", ratingValue: avgRating.toFixed(1), reviewCount: p.reviews.length } } : {}),
  };

  return (
    <div className="container-page py-8 md:py-12">
      <Link href="/properties" className="inline-flex items-center gap-1 text-sm text-slate hover:text-charcoal">
        <ChevronLeft className="size-4" aria-hidden /> All apartments
      </Link>

      <header className="mt-4 flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-extrabold md:text-4xl">{p.name}</h1>
          <p className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-charcoal/70">
            <span className="flex items-center gap-1"><MapPin className="size-4 text-brand" aria-hidden /> {p.approxLocation || `${p.area}, ${p.city}`}</span>
            {avgRating && (
              <span className="flex items-center gap-1"><Star className="size-4 fill-current text-brand" aria-hidden /> {avgRating.toFixed(1)} · {p.reviews.length} review{p.reviews.length === 1 ? "" : "s"}</span>
            )}
          </p>
        </div>
        {p.isPlaceholder && <span className="badge bg-amber-100 text-amber-800">Listing details coming soon</span>}
      </header>

      <div className="mt-6">
        <Gallery images={p.images} name={p.name} />
      </div>

      <div className="mt-10 grid gap-10 lg:grid-cols-[1fr_380px]">
        <div className="min-w-0 space-y-10">
          <ul className="flex flex-wrap gap-3 text-sm">
            <li className="badge bg-white px-4 py-2 text-charcoal shadow-card"><Users className="size-4 text-brand" aria-hidden /> Up to {p.maxGuests} guests</li>
            <li className="badge bg-white px-4 py-2 text-charcoal shadow-card"><BedDouble className="size-4 text-brand" aria-hidden /> {p.bedrooms} bedroom{p.bedrooms === 1 ? "" : "s"} · {p.beds} bed{p.beds === 1 ? "" : "s"}</li>
            <li className="badge bg-white px-4 py-2 text-charcoal shadow-card"><Bath className="size-4 text-brand" aria-hidden /> {p.bathrooms} bathroom{p.bathrooms === 1 ? "" : "s"}</li>
            {p.sizeSqft ? <li className="badge bg-white px-4 py-2 text-charcoal shadow-card"><Ruler className="size-4 text-brand" aria-hidden /> {p.sizeSqft.toLocaleString("en-US")} sq ft</li> : null}
            <li className="badge bg-white px-4 py-2 text-charcoal shadow-card"><Clock className="size-4 text-brand" aria-hidden /> Min. {p.minNights} night{p.minNights === 1 ? "" : "s"}</li>
          </ul>

          {(p.summary || p.description) && (
            <section aria-labelledby="about-h">
              <h2 id="about-h" className="text-2xl font-bold">About this apartment</h2>
              {p.summary && <p className="mt-3 text-lg text-charcoal/80">{p.summary}</p>}
              {p.description && <RichDescription text={p.description} summary={p.summary} />}
            </section>
          )}

          {p.amenities.length > 0 && (
            <section aria-labelledby="amen-h">
              <h2 id="amen-h" className="text-2xl font-bold">What this place offers</h2>
              <ul className="mt-4 grid gap-3 sm:grid-cols-2">
                {p.amenities.map((a) => (
                  <li key={a.id} className="flex items-center gap-3 rounded-2xl border border-line bg-white px-4 py-3 text-sm">
                    <AmenityIcon name={a.icon} className="size-5 text-brand" /> {a.name}
                  </li>
                ))}
              </ul>
            </section>
          )}

          <section aria-labelledby="rules-h" className="grid gap-6 sm:grid-cols-2">
            <div className="card p-6">
              <h2 id="rules-h" className="flex items-center gap-2 text-lg font-bold"><DoorOpen className="size-5 text-brand" aria-hidden /> Check-in & check-out</h2>
              <dl className="mt-3 space-y-1 text-sm">
                <div className="flex justify-between"><dt className="text-slate">Check-in from</dt><dd className="font-semibold">{formatTime(p.checkInTime)}</dd></div>
                <div className="flex justify-between"><dt className="text-slate">Check-out by</dt><dd className="font-semibold">{formatTime(p.checkOutTime)}</dd></div>
                <div className="flex justify-between"><dt className="text-slate">Stay length</dt><dd className="font-semibold">{p.minNights}–{p.maxNights} nights</dd></div>
                {p.cleaningFee > 0 && <div className="flex justify-between"><dt className="text-slate">Cleaning fee</dt><dd className="font-semibold">{formatBDT(p.cleaningFee)}</dd></div>}
              </dl>
            </div>
            {p.houseRules.length > 0 && (
              <div className="card p-6">
                <h2 className="flex items-center gap-2 text-lg font-bold"><Info className="size-5 text-brand" aria-hidden /> House rules</h2>
                <ul className="mt-3 list-disc space-y-1 pl-5 text-sm text-charcoal/80">
                  {p.houseRules.map((r, i) => <li key={i}>{r}</li>)}
                </ul>
              </div>
            )}
          </section>

          <section aria-labelledby="map-h">
            <h2 id="map-h" className="text-2xl font-bold">Location</h2>
            {hasPin ? (
              <p className="mt-2 text-sm text-charcoal/70">
                {p.approxLocation || `${p.area}, ${p.city}`}.{" "}
                <a href={`https://www.google.com/maps/search/?api=1&query=${encodeURIComponent(mapQuery)}`} target="_blank" rel="noopener noreferrer" className="font-medium text-brand underline-offset-4 hover:underline">
                  Open in Google Maps
                </a>
              </p>
            ) : (
              <p className="mt-2 text-sm text-charcoal/70">{p.approxLocation || `${p.area}, ${p.city}`}. The exact address is shared after your booking is confirmed.</p>
            )}
            <div className="mt-4 overflow-hidden rounded-[1.5rem] border border-line">
              <iframe
                title={hasPin ? `Map showing ${p.name}` : `Map showing the area of ${p.name}`}
                src={`https://www.google.com/maps?q=${encodeURIComponent(mapQuery)}&z=${hasPin ? 17 : 14}&output=embed`}
                className="h-[340px] w-full"
                loading="lazy"
                referrerPolicy="no-referrer-when-downgrade"
              />
            </div>
          </section>

          {p.reviews.length > 0 && (
            <section aria-labelledby="rev-h">
              <h2 id="rev-h" className="text-2xl font-bold">Guest reviews</h2>
              <div className="mt-4 grid gap-4 sm:grid-cols-2">
                {p.reviews.map((r) => (
                  <figure key={r.id} className="card p-5">
                    <div className="flex gap-0.5 text-brand" aria-label={`${r.rating} out of 5 stars`}>
                      {Array.from({ length: 5 }, (_, i) => <Star key={i} className={`size-4 ${i < r.rating ? "fill-current" : "opacity-25"}`} aria-hidden />)}
                    </div>
                    <blockquote className="mt-3 text-sm leading-relaxed text-charcoal/80">“{r.comment}”</blockquote>
                    <figcaption className="mt-3 text-xs text-slate">
                      <span className="font-semibold text-charcoal">{r.guestName}</span>
                      {r.guestOrigin && <> · {r.guestOrigin}</>} · {formatDate(r.createdAt.slice(0, 10), { month: "short", year: "numeric" })}
                    </figcaption>
                  </figure>
                ))}
              </div>
            </section>
          )}
        </div>

        <aside className="lg:sticky lg:top-24 lg:self-start" aria-label="Book this apartment">
          <BookingWidget
            property={{
              id: p.id,
              slug: p.slug,
              name: p.name,
              nightlyPrice: p.nightlyPrice,
              cleaningFee: p.cleaningFee,
              minNights: p.minNights,
              maxNights: p.maxNights,
              maxGuests: p.maxGuests,
              checkInTime: p.checkInTime,
              checkOutTime: p.checkOutTime,
            }}
            unavailable={p.availability.unavailable}
            today={p.availability.today}
            initial={{ checkIn: one(sp.checkIn), checkOut: one(sp.checkOut), guests: Number(one(sp.guests)) || undefined }}
            whatsappHref={wa}
          />
          <p className="mt-3 px-2 text-xs text-slate">
            Availability combines our direct bookings, manual blocks and our Airbnb calendar (imported periodically, not in real time). Every request is re-checked before it is confirmed.
          </p>
        </aside>
      </div>

      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(ld).replace(/</g, "\\u003c") }} />
    </div>
  );
}
