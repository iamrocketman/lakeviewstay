import Link from "next/link";

export default function NotFound() {
  return (
    <div className="container-page py-24 text-center">
      <p className="eyebrow">404</p>
      <h1 className="mt-3 text-4xl font-extrabold">We couldn&apos;t find that page</h1>
      <p className="mt-3 text-charcoal/70">The apartment or page may have moved.</p>
      <Link href="/properties" className="btn btn-primary mt-8">Browse apartments</Link>
    </div>
  );
}
