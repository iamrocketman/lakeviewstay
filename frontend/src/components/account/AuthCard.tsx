export function AuthCard({ eyebrow, title, intro, children }: { eyebrow?: string; title: string; intro?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="container-page max-w-md py-12 md:py-16">
      {eyebrow && <p className="eyebrow">{eyebrow}</p>}
      <h1 className="mt-2 text-3xl font-extrabold md:text-4xl">{title}</h1>
      {intro && <p className="mt-3 text-charcoal/70">{intro}</p>}
      <div className="card mt-8 p-6">{children}</div>
    </div>
  );
}

export function FieldError({ msg }: { msg?: string }) {
  return msg ? <p className="mt-1 text-sm text-brand">{msg}</p> : null;
}

export function FormAlert({ msg, tone = "error" }: { msg?: string; tone?: "error" | "ok" }) {
  if (!msg) return null;
  return (
    <p role={tone === "error" ? "alert" : "status"} className={`rounded-xl p-3 text-sm font-medium ${tone === "error" ? "bg-brand-soft text-brand-dark" : "bg-emerald-50 text-emerald-900"}`}>
      {msg}
    </p>
  );
}
