"use client";

import { useRouter } from "next/navigation";
import { useEffect, useRef, useState } from "react";
import { CalendarDays, Minus, Plus, Search, Users } from "lucide-react";
import { formatDate, type ISODate } from "@/lib/dates";
import { DateRangeCalendar } from "./DateRangeCalendar";

const MAX_GUESTS = 10;

function todayLocal(): string {
  return new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Dhaka" }).format(
    new Date(),
  );
}

export function SearchBar({
  initial,
  compact,
}: {
  initial?: { checkIn?: string; checkOut?: string; guests?: number };
  compact?: boolean;
}) {
  const router = useRouter();
  const today = todayLocal();
  const [checkIn, setCheckIn] = useState<ISODate | null>(
    initial?.checkIn ?? null,
  );
  const [checkOut, setCheckOut] = useState<ISODate | null>(
    initial?.checkOut ?? null,
  );
  const [guests, setGuests] = useState(initial?.guests ?? 2);
  const [calOpen, setCalOpen] = useState(false);
  const [error, setError] = useState("");
  const box = useRef<HTMLDivElement>(null);

  // Close the calendar on a click outside the search bar or on Escape.
  useEffect(() => {
    if (!calOpen) return;
    const onDown = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node))
        setCalOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setCalOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [calOpen]);

  function submit(e: React.FormEvent) {
    e.preventDefault();
    if ((checkIn && !checkOut) || (!checkIn && checkOut)) {
      setCalOpen(true);
      return setError("Choose both check-in and check-out");
    }
    setError("");
    setCalOpen(false);
    const q = new URLSearchParams();
    if (checkIn && checkOut) {
      q.set("checkIn", checkIn);
      q.set("checkOut", checkOut);
    }
    q.set("guests", String(guests));
    router.push(`/properties?${q.toString()}`);
  }

  const show = (d: ISODate | null) =>
    d ? formatDate(d, { day: "numeric", month: "short" }) : "Add date";
  const cell =
    "flex min-w-0 items-center gap-3 rounded-2xl px-4 py-2.5 md:px-3 text-left transition-colors hover:bg-white/60 md:rounded-full";
  const label =
    "block text-[11px] font-bold uppercase tracking-wider text-slate";

  return (
    <div ref={box}>
      <form
        onSubmit={submit}
        role="search"
        aria-label="Search apartments"
        className={`glass relative grid gap-1 p-2 ${compact ? "md:grid-cols-[1fr_1fr_auto_auto]" : "md:grid-cols-[1fr_1fr_auto_auto] md:rounded-full"}`}
      >
        {(["in", "out"] as const).map((which) => {
          const value = which === "in" ? checkIn : checkOut;
          return (
            <button
              key={which}
              type="button"
              onClick={() => setCalOpen((o) => !o || which === "out")}
              aria-expanded={calOpen}
              aria-haspopup="dialog"
              className={`${cell} ${calOpen && (which === "in" ? !checkIn || !!checkOut : !!checkIn && !checkOut) ? "bg-white/70 shadow-sm" : ""}`}
            >
              <CalendarDays
                className="size-5 shrink-0 text-brand"
                aria-hidden
              />
              <span className="min-w-0">
                <span className={label}>
                  {which === "in" ? "Check-in" : "Check-out"}
                </span>
                <span
                  className={`block truncate text-sm font-semibold ${value ? "text-charcoal" : "text-charcoal/50"}`}
                >
                  {show(value)}
                </span>
              </span>
            </button>
          );
        })}

        <div className={`${cell} justify-between hover:bg-transparent`}>
          <span className="flex items-center gap-3 md:hidden">
            <Users className="size-5 shrink-0 text-brand" aria-hidden />
            <span className={label} id="sb-guests">
              Guests
            </span>
          </span>
          <span className="flex shrink-0 flex-col items-start gap-0.5 md:flex">
            <span className={`${label} hidden md:block`} aria-hidden>
              Guests
            </span>
            <span
              className="flex shrink-0 items-center gap-2"
              role="group"
              aria-labelledby="sb-guests"
            >
              <button
                type="button"
                onClick={() => setGuests((g) => Math.max(1, g - 1))}
                disabled={guests <= 1}
                className="grid size-8 place-items-center rounded-full border border-white/80 bg-white/50 hover:border-charcoal disabled:opacity-30"
                aria-label="Fewer guests"
              >
                <Minus className="size-3.5" />
              </button>
              <span
                className="w-5 text-center text-sm font-bold"
                aria-live="polite"
                aria-label={`${guests} guest${guests > 1 ? "s" : ""}`}
              >
                {guests}
              </span>
              <button
                type="button"
                onClick={() => setGuests((g) => Math.min(MAX_GUESTS, g + 1))}
                disabled={guests >= MAX_GUESTS}
                className="grid size-8 place-items-center rounded-full border border-white/80 bg-white/50 hover:border-charcoal disabled:opacity-30"
                aria-label="More guests"
              >
                <Plus className="size-3.5" />
              </button>
            </span>
          </span>
        </div>

        <button
          type="submit"
          className={`btn btn-primary min-h-12 md:px-7 ${compact ? "" : "md:rounded-full"}`}
        >
          <Search className="size-4" aria-hidden /> Search
        </button>
      </form>
      {calOpen && (
        <div role="dialog" aria-label="Choose dates" className="glass mt-3 p-5">
          <DateRangeCalendar
            today={today}
            unavailable={[]}
            checkIn={checkIn}
            checkOut={checkOut}
            minNights={1}
            maxNights={90}
            onChange={(a, b) => {
              setCheckIn(a);
              setCheckOut(b);
              setError("");
              if (a && b) setCalOpen(false);
            }}
          />
        </div>
      )}

      {error && (
        <p role="alert" className="mt-2 px-4 text-sm text-brand">
          {error}
        </p>
      )}
    </div>
  );
}
