import Image from "next/image";
import Link from "next/link";
import { ArrowRight, BadgeCheck, CalendarCheck2, HandCoins, MapPin, MessageCircle, Plane, ShoppingBag, Star, Utensils } from "lucide-react";
import { Faq, FAQS } from "@/components/site/Faq";
import { PropertyCard } from "@/components/site/PropertyCard";
import { PropertyPhoto } from "@/components/site/PropertyPhoto";
import { SearchBar } from "@/components/site/SearchBar";
import { AmenityIcon } from "@/components/icons";
import { apiGet, type AmenityDto, type PublicProperty, type ReviewDto } from "@/lib/api";
import { getSettings, whatsappLink } from "@/lib/settings";

const WHY = [
  { icon: HandCoins, title: "Clear prices in BDT", text: "Nightly rate and any cleaning fee shown up front. The total is calculated before you send a request." },
  { icon: CalendarCheck2, title: "Up-to-date availability", text: "Direct bookings and our Airbnb calendar are combined, and every request is re-checked before confirmation." },
  { icon: BadgeCheck, title: "Book direct with the owner", text: "Talk to the people who look after the apartment — no middlemen, and a real person confirms your stay." },
  { icon: MessageCircle, title: "Easy to reach", text: "Questions before or during your stay? Call or message us on WhatsApp." },
];

// Always render with live data from the API.
export const dynamic = "force-dynamic";

export default async function HomePage() {
  const [properties, allReviews, settings, allAmenities] = await Promise.all([
    apiGet<PublicProperty[]>("/api/properties").catch(() => [] as PublicProperty[]),
    apiGet<ReviewDto[]>("/api/reviews").catch(() => [] as ReviewDto[]),
    getSettings(),
    // amenities offered by at least one active apartment
    apiGet<AmenityDto[]>("/api/amenities").catch(() => [] as AmenityDto[]),
  ]);
  const reviews = allReviews.slice(0, 3);
  const amenities = allAmenities.slice(0, 12);
  const featuredOnly = properties.filter((p) => p.isFeatured);
  const featured = (featuredOnly.length ? featuredOnly : properties).slice(0, 3);
  const heroImages = properties.flatMap((p) => p.images.map((i) => ({ ...i, name: p.name }))).slice(0, 3);
  const wa = whatsappLink(settings.whatsapp);

  const faqLd = {
    "@context": "https://schema.org",
    "@type": "FAQPage",
    mainEntity: FAQS.map((f) => ({ "@type": "Question", name: f.q, acceptedAnswer: { "@type": "Answer", text: f.a } })),
  };

  return (
    <>
      {/* HERO */}
      <section className="relative overflow-hidden">
        <div className="pointer-events-none absolute -right-40 -top-40 size-[520px] rounded-full bg-brand/5 blur-3xl" aria-hidden />
        <div className="container-page grid items-center gap-12 pb-16 pt-10 md:pt-16 lg:grid-cols-[1.05fr_1fr] lg:pb-24">
          <div className="animate-fade-up">
            <p className="eyebrow">Furnished apartments · Uttara, Dhaka</p>
            <h1 className="mt-4 text-4xl font-extrabold leading-[1.05] sm:text-5xl lg:text-6xl">
              Find Your Perfect Stay in <span className="text-brand">Dhaka.</span>
            </h1>
            <p className="mt-5 max-w-xl text-lg leading-relaxed text-charcoal/70">
              Stay Comfortably. Feel at Home. Comfortable, fully furnished apartments in Uttara — book directly with the owner.
            </p>
            <div className="relative mt-8 max-w-2xl">
              {/* soft colour behind the frosted search bar */}
              <div className="pointer-events-none absolute -left-6 -top-8 size-44 rounded-full bg-brand/25 blur-3xl" aria-hidden />
              <div className="pointer-events-none absolute right-10 -bottom-10 size-48 rounded-full bg-amber-300/40 blur-3xl" aria-hidden />
              <div className="pointer-events-none absolute left-1/3 top-2 h-20 w-56 rounded-full bg-rose-300/30 blur-2xl" aria-hidden />
              <div className="relative">
                <SearchBar />
              </div>
            </div>
            <div className="mt-6 flex flex-wrap items-center gap-x-6 gap-y-2 text-sm text-charcoal/70">
              <span className="flex items-center gap-1.5"><BadgeCheck className="size-4 text-brand" aria-hidden /> Request now, pay after confirmation</span>
              <span className="flex items-center gap-1.5"><CalendarCheck2 className="size-4 text-brand" aria-hidden /> Synced with Airbnb</span>
            </div>
          </div>

          <div className="relative animate-fade-up [animation-delay:120ms]">
            <div className="grid h-[420px] grid-cols-5 grid-rows-2 gap-3 sm:h-[520px]">
              <div className="relative col-span-3 row-span-2 overflow-hidden rounded-[2rem] shadow-float">
                <PropertyPhoto src={heroImages[0]?.url} alt={heroImages[0]?.alt || "Lakeview Stay apartment"} sizes="(min-width:1024px) 30vw, 60vw" priority />
              </div>
              <div className="relative col-span-2 overflow-hidden rounded-[2rem]">
                {heroImages[1] ? (
                  <PropertyPhoto src={heroImages[1].url} alt={heroImages[1].alt || heroImages[1].name} sizes="20vw" />
                ) : (
                  <div className="flex h-full flex-col justify-end bg-charcoal p-5 text-white">
                    <p className="font-display text-3xl font-extrabold">{properties.length || 2}</p>
                    <p className="text-sm text-white/70">furnished apartment{properties.length === 1 ? "" : "s"} in Uttara</p>
                  </div>
                )}
              </div>
              <div className="relative col-span-2 overflow-hidden rounded-[2rem]">
                {heroImages[2] ? (
                  <PropertyPhoto src={heroImages[2].url} alt={heroImages[2].alt || heroImages[2].name} sizes="20vw" />
                ) : (
                  <div className="flex h-full flex-col justify-end bg-brand p-5 text-white">
                    <Plane className="mb-auto size-7" aria-hidden />
                    <p className="font-display text-lg font-bold leading-tight">Close to Hazrat Shahjalal International Airport</p>
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>
      </section>

      {/* FEATURED */}
      <section className="py-16 md:py-24" aria-labelledby="featured-h">
        <div className="container-page">
          <div className="flex flex-wrap items-end justify-between gap-4">
            <div>
              <p className="eyebrow">Our apartments</p>
              <h2 id="featured-h" className="mt-2 text-3xl font-extrabold md:text-4xl">Featured stays</h2>
            </div>
            <Link href="/properties" className="group flex items-center gap-1.5 font-semibold text-brand">
              See all apartments <ArrowRight className="size-4 transition-transform group-hover:translate-x-1" aria-hidden />
            </Link>
          </div>
          {featured.length ? (
            <div className="mt-10 grid gap-6 sm:grid-cols-2 lg:grid-cols-3">
              {featured.map((p, i) => (
                <PropertyCard key={p.id} p={p} priority={i === 0} />
              ))}
            </div>
          ) : (
            <p className="mt-10 rounded-2xl border border-dashed border-line bg-white p-10 text-center text-slate">New apartments are being added. Please check back soon.</p>
          )}
        </div>
      </section>

      {/* WHY */}
      <section id="why" className="scroll-mt-24 bg-white py-16 md:py-24" aria-labelledby="why-h">
        <div className="container-page">
          <div className="max-w-2xl">
            <p className="eyebrow">Why Lakeview Stay</p>
            <h2 id="why-h" className="mt-2 text-3xl font-extrabold md:text-4xl">A simple, trustworthy way to stay in Dhaka</h2>
          </div>
          <div className="mt-12 grid gap-6 sm:grid-cols-2 lg:grid-cols-4">
            {WHY.map(({ icon: Icon, title, text }) => (
              <div key={title} className="rounded-3xl bg-ivory p-6">
                <span className="grid size-12 place-items-center rounded-2xl bg-white text-brand shadow-card">
                  <Icon className="size-6" aria-hidden />
                </span>
                <h3 className="mt-5 text-lg font-bold">{title}</h3>
                <p className="mt-2 text-sm leading-relaxed text-charcoal/70">{text}</p>
              </div>
            ))}
          </div>
        </div>
      </section>

      {/* AMENITIES */}
      {amenities.length > 0 && (
        <section className="py-16 md:py-24" aria-labelledby="amen-h">
          <div className="container-page grid gap-10 lg:grid-cols-[1fr_1.4fr] lg:items-center">
            <div>
              <p className="eyebrow">Amenities & facilities</p>
              <h2 id="amen-h" className="mt-2 text-3xl font-extrabold md:text-4xl">Everything you need for a comfortable stay</h2>
              <p className="mt-4 text-charcoal/70">Facilities vary by apartment — each listing shows exactly what&apos;s included.</p>
            </div>
            <ul className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {amenities.map((a) => (
                <li key={a.id} className="flex items-center gap-3 rounded-2xl border border-line bg-white px-4 py-3.5 text-sm font-medium">
                  <AmenityIcon name={a.icon} className="size-5 text-brand" />
                  {a.name}
                </li>
              ))}
            </ul>
          </div>
        </section>
      )}

      {/* LOCATION */}
      <section id="location" className="scroll-mt-24 bg-charcoal py-16 text-white md:py-24" aria-labelledby="loc-h">
        <div className="container-page grid gap-10 lg:grid-cols-2 lg:items-center">
          <div>
            <p className="eyebrow text-brand-soft">Location</p>
            <h2 id="loc-h" className="mt-2 text-3xl font-extrabold md:text-4xl">Based in Uttara, Dhaka</h2>
            <p className="mt-4 max-w-lg leading-relaxed text-white/70">
              Uttara is a planned residential area in the north of Dhaka, convenient for the airport and with everyday shops and restaurants nearby. The exact address is shared after your booking is confirmed.
            </p>
            <ul className="mt-8 grid gap-4 sm:grid-cols-3">
              {[
                { icon: Plane, t: "Airport", d: "Hazrat Shahjalal International is nearby" },
                { icon: ShoppingBag, t: "Shopping", d: "Markets and malls in the area" },
                { icon: Utensils, t: "Dining", d: "Plenty of restaurants and cafés" },
              ].map(({ icon: Icon, t, d }) => (
                <li key={t} className="rounded-2xl bg-white/5 p-4">
                  <Icon className="size-5 text-brand" aria-hidden />
                  <p className="mt-3 font-semibold">{t}</p>
                  <p className="mt-1 text-sm text-white/60">{d}</p>
                </li>
              ))}
            </ul>
          </div>
          <div className="overflow-hidden rounded-[2rem] border border-white/10">
            <iframe
              title="Map of Uttara, Dhaka"
              src="https://www.google.com/maps?q=Uttara,+Dhaka,+Bangladesh&z=13&output=embed"
              className="h-[360px] w-full grayscale-[30%]"
              loading="lazy"
              referrerPolicy="no-referrer-when-downgrade"
            />
          </div>
        </div>
      </section>

      {/* TESTIMONIALS — only real, published reviews */}
      {reviews.length > 0 && (
        <section className="py-16 md:py-24" aria-labelledby="rev-h">
          <div className="container-page">
            <p className="eyebrow">Guest reviews</p>
            <h2 id="rev-h" className="mt-2 text-3xl font-extrabold md:text-4xl">What our guests say</h2>
            <div className="mt-10 grid gap-6 md:grid-cols-3">
              {reviews.map((r) => (
                <figure key={r.id} className="card flex flex-col p-7">
                  <div className="flex gap-0.5 text-brand" aria-label={`${r.rating} out of 5 stars`}>
                    {Array.from({ length: 5 }, (_, i) => (
                      <Star key={i} className={`size-4 ${i < r.rating ? "fill-current" : "opacity-25"}`} aria-hidden />
                    ))}
                  </div>
                  <blockquote className="mt-4 flex-1 leading-relaxed text-charcoal/80">“{r.comment}”</blockquote>
                  <figcaption className="mt-6 text-sm">
                    <span className="font-semibold">{r.guestName}</span>
                    {r.guestOrigin && <span className="text-slate"> · {r.guestOrigin}</span>}
                    {r.propertyName && <span className="block text-xs text-slate">Stayed at {r.propertyName}</span>}
                  </figcaption>
                </figure>
              ))}
            </div>
          </div>
        </section>
      )}

      {/* FAQ */}
      <section id="faq" className="scroll-mt-24 bg-white py-16 md:py-24" aria-labelledby="faq-h">
        <div className="container-page grid gap-10 lg:grid-cols-[1fr_2fr]">
          <div>
            <p className="eyebrow">FAQ</p>
            <h2 id="faq-h" className="mt-2 text-3xl font-extrabold md:text-4xl">Good to know</h2>
            <p className="mt-4 text-charcoal/70">Can&apos;t find your answer? We&apos;re happy to help.</p>
            {wa && (
              <a href={wa} target="_blank" rel="noopener noreferrer" className="btn btn-dark mt-6">
                <MessageCircle className="size-4" aria-hidden /> Ask on WhatsApp
              </a>
            )}
          </div>
          <Faq />
        </div>
      </section>

      {/* CTA */}
      <section className="py-16 md:py-20">
        <div className="container-page">
          <div className="relative overflow-hidden rounded-[2.5rem] bg-brand px-8 py-14 text-white md:px-16">
            <Image src="/brand/symbol-white-256.png" alt="" width={256} height={256} className="pointer-events-none absolute -bottom-10 -right-6 opacity-15" aria-hidden />
            <h2 className="max-w-xl text-3xl font-extrabold md:text-4xl">Ready for a comfortable stay in Dhaka?</h2>
            <p className="mt-3 max-w-lg text-white/80">Check live availability and send your request in under two minutes.</p>
            <Link href="/properties" className="btn mt-8 bg-white text-charcoal hover:bg-ivory">
              Browse apartments <ArrowRight className="size-4" aria-hidden />
            </Link>
            <p className="mt-6 flex items-center gap-1.5 text-sm text-white/70">
              <MapPin className="size-4" aria-hidden /> {settings.address}
            </p>
          </div>
        </div>
      </section>

      <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(faqLd).replace(/</g, "\\u003c") }} />
    </>
  );
}
