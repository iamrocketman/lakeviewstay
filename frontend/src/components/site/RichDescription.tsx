import { Check } from "lucide-react";

const BULLET = /^\s*(?:[•\-*–]|\d+[.)])\s+/;

/**
 * Renders an owner-written description: blank lines separate paragraphs, and lines starting
 * with •, -, * or "1." become a tidy checklist. Plain text in, so nothing is injected as HTML.
 */
export function RichDescription({ text }: { text: string }) {
  const blocks = text.replace(/\r\n/g, "\n").split(/\n\s*\n/).map((b) => b.split("\n").filter((l) => l.trim()));
  return (
    <div className="mt-4 space-y-4 leading-relaxed text-charcoal/75">
      {blocks.map((lines, i) => {
        const items = lines.filter((l) => BULLET.test(l));
        if (items.length === 0) return <p key={i}>{lines.join(" ")}</p>;
        const intro = lines.filter((l) => !BULLET.test(l));
        return (
          <div key={i}>
            {intro.length > 0 && <p className="mb-3">{intro.join(" ")}</p>}
            <ul className="space-y-3">
              {items.map((l, j) => (
                <li key={j} className="flex items-start gap-3">
                  <span className="mt-0.5 grid size-5 shrink-0 place-items-center rounded-full bg-brand/10 text-brand">
                    <Check className="size-3.5" strokeWidth={3} aria-hidden />
                  </span>
                  <span>{l.replace(BULLET, "")}</span>
                </li>
              ))}
            </ul>
          </div>
        );
      })}
    </div>
  );
}
