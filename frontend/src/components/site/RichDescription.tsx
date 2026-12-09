import {
  AirVent, Bath, BedDouble, Car, Cctv, Check, CookingPot, Droplets, ShieldCheck, Sofa, Trees, Tv,
  UtensilsCrossed, WashingMachine, Wifi, type LucideIcon,
} from "lucide-react";

const BULLET = /^\s*(?:[•\-*–]|\d+[.)])\s+/;

/** Picks an icon from the words in a feature line; falls back to a tick. */
const ICONS: [RegExp, LucideIcon][] = [
  [/bed ?room|\bbeds?\b/i, BedDouble],
  [/bath|toilet|shower/i, Bath],
  [/kitchen|stove|cook|fridge|refrigerator|microwave/i, CookingPot],
  [/dining/i, UtensilsCrossed],
  [/living|sofa|lounge/i, Sofa],
  [/\btv\b|netflix|youtube/i, Tv],
  [/air ?condition|\bac\b/i, AirVent],
  [/water|purifier/i, Droplets],
  [/cctv|camera/i, Cctv],
  [/security|guard/i, ShieldCheck],
  [/wi-?fi|internet/i, Wifi],
  [/parking|garage|car\b/i, Car],
  [/wash|laundry/i, WashingMachine],
  [/park|garden|green|jog|walk|lake/i, Trees],
];
const iconFor = (s: string) => ICONS.find(([re]) => re.test(s))?.[1] ?? Check;

/** "3 bedrooms — master has a bathroom" → ["3 bedrooms", "Master has a bathroom"]. */
function split(line: string): [string, string] {
  const cuts = [" — ", " – ", " - ", " with ", " ("].map((sep) => [line.indexOf(sep), sep] as const).filter(([i]) => i > 2);
  if (cuts.length === 0) return [line, ""];
  const [i, sep] = cuts.reduce((a, b) => (b[0] < a[0] ? b : a));
  let rest = line.slice(i + sep.length).trim();
  if (sep === " (") rest = rest.replace(/\)\s*$/, "");
  if (sep === " with ") rest = `With ${rest}`;
  return [line.slice(0, i).trim(), rest.charAt(0).toUpperCase() + rest.slice(1)];
}

/**
 * Renders an owner-written description: blank lines separate paragraphs, and lines starting
 * with •, -, * or "1." become feature cards with matching icons. Plain text only.
 * `summary` lets it drop an opening paragraph that just repeats the summary shown above it.
 */
export function RichDescription({ text, summary }: { text: string; summary?: string | null }) {
  const words = (s: string) => new Set(s.toLowerCase().match(/[a-z0-9]+/g) ?? []);
  const sum = words(summary ?? "");
  const blocks = text
    .replace(/\r\n/g, "\n")
    .split(/\n\s*\n/)
    .map((b) => b.split("\n").map((l) => l.trim()).filter(Boolean))
    .filter((b) => b.length > 0)
    .filter((b, i) => {
      // hide a short first paragraph whose words are almost all in the summary
      if (i !== 0 || b.some((l) => BULLET.test(l)) || sum.size === 0) return true;
      const w = [...words(b.join(" "))];
      return b.join(" ").length > 140 || w.filter((x) => sum.has(x)).length / w.length < 0.6;
    });

  return (
    <div className="mt-6 space-y-6">
      {blocks.map((lines, i) => {
        const items = lines.filter((l) => BULLET.test(l)).map((l) => l.replace(BULLET, ""));
        const prose = lines.filter((l) => !BULLET.test(l)).join(" ");
        if (items.length === 0) {
          const Icon = iconFor(prose);
          // a short closing note gets a soft highlight; longer prose stays plain
          return prose.length < 160 && i > 0 ? (
            <p key={i} className="flex items-center gap-3 rounded-2xl bg-brand/5 px-5 py-4 text-charcoal/80">
              <Icon className="size-5 shrink-0 text-brand" aria-hidden /> {prose}
            </p>
          ) : (
            <p key={i} className="leading-relaxed text-charcoal/75">{prose}</p>
          );
        }
        return (
          <div key={i} className="space-y-4">
            {prose && <p className="leading-relaxed text-charcoal/75">{prose}</p>}
            <ul className="grid gap-3 sm:grid-cols-2">
              {items.map((item, j) => {
                const [title, detail] = split(item);
                const Icon = iconFor(item);
                return (
                  <li key={j} className="flex items-center gap-4 rounded-2xl border border-line bg-white p-4">
                    <span className="grid size-10 shrink-0 place-items-center rounded-xl bg-brand/10 text-brand">
                      <Icon className="size-5" aria-hidden />
                    </span>
                    <span className="min-w-0">
                      <span className="block font-semibold text-charcoal">{title}</span>
                      {detail && <span className="mt-0.5 block text-sm leading-snug text-slate">{detail}</span>}
                    </span>
                  </li>
                );
              })}
            </ul>
          </div>
        );
      })}
    </div>
  );
}
