import Link from "next/link";

export default function NotFound() {
  return (
    <main className="grid min-h-screen place-items-center p-8 text-center">
      <div>
        <p className="eyebrow">404</p>
        <h1 className="mt-3 text-4xl font-extrabold">Page not found</h1>
        <Link href="/" className="btn btn-primary mt-8">Go home</Link>
      </div>
    </main>
  );
}
