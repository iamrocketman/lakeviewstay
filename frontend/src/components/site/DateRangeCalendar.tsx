"use client";

import { useMemo, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { addDays, addMonths, daysInMonth, startOfMonth, type ISODate } from "@/lib/dates";

export type Range = { start: ISODate; end: ISODate };

const WEEKDAYS = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

function monthLabel(m: ISODate) {
  return new Intl.DateTimeFormat("en-GB", { month: "long", year: "numeric", timeZone: "UTC" }).format(new Date(`${m}T00:00:00Z`));
}
function weekdayIndex(d: ISODate) {
  return (new Date(`${d}T00:00:00Z`).getUTCDay() + 6) % 7; // Monday = 0
}

/**
 * Two-month range picker. A night is "blocked" if it lies inside any unavailable range.
 * Check-out may fall on a blocked night (the guest leaves that morning), but no blocked
 * night may fall between check-in and check-out. Purely a UI aid — the server re-checks.
 */
export function DateRangeCalendar({
  today,
  unavailable,
  checkIn,
  checkOut,
  minNights,
  maxNights,
  onChange,
  months = 2,
}: {
  today: ISODate;
  unavailable: Range[];
  checkIn: ISODate | null;
  checkOut: ISODate | null;
  minNights: number;
  maxNights: number;
  onChange: (checkIn: ISODate | null, checkOut: ISODate | null) => void;
  months?: number;
}) {
  const [view, setView] = useState<ISODate>(startOfMonth(checkIn ?? today));
  const [hover, setHover] = useState<ISODate | null>(null);

  const blocked = useMemo(() => {
    const s = new Set<ISODate>();
    for (const r of unavailable) for (let d = r.start; d < r.end; d = addDays(d, 1)) s.add(d);
    return s;
  }, [unavailable]);

  // When choosing check-out: latest possible check-out = first blocked night after check-in.
  const limit = useMemo(() => {
    if (!checkIn || checkOut) return null;
    let d = checkIn;
    for (let i = 0; i < maxNights; i++) {
      d = addDays(d, 1);
      if (blocked.has(d)) return d;
    }
    return addDays(checkIn, maxNights);
  }, [checkIn, checkOut, blocked, maxNights]);

  const selectingOut = !!checkIn && !checkOut;

  function state(d: ISODate) {
    const past = d < today;
    const isBlocked = blocked.has(d);
    let disabled = past;
    let reason = "";
    if (selectingOut && checkIn) {
      if (d <= checkIn) disabled = past || isBlocked; // clicking earlier restarts selection
      else {
        const nights = Math.round((Date.parse(d) - Date.parse(checkIn)) / 86_400_000);
        if (limit && d > limit) {
          disabled = true;
          reason = "Unavailable";
        } else if (nights < minNights) {
          disabled = true;
          reason = `Minimum ${minNights} nights`;
        }
      }
    } else if (isBlocked) {
      disabled = true;
      reason = "Unavailable";
    }
    const end = checkOut ?? (selectingOut ? hover : null);
    const inRange = !!checkIn && !!end && d > checkIn && d < end;
    return { past, isBlocked, disabled, reason, inRange, isStart: d === checkIn, isEnd: d === checkOut };
  }

  function click(d: ISODate) {
    if (!checkIn || checkOut || d <= checkIn) {
      if (blocked.has(d) || d < today) return;
      onChange(d, null);
    } else {
      onChange(checkIn, d);
    }
  }

  const canPrev = view > startOfMonth(today);

  return (
    <div>
      <div className="mb-3 flex items-center justify-between">
        <button type="button" onClick={() => setView(addMonths(view, -1))} disabled={!canPrev} className="grid size-9 place-items-center rounded-full hover:bg-ivory disabled:opacity-30" aria-label="Previous month">
          <ChevronLeft className="size-5" />
        </button>
        <p className="text-sm text-slate" aria-live="polite">
          {selectingOut ? `Select check-out${minNights > 1 ? ` (min. ${minNights} nights)` : ""}` : "Select check-in"}
        </p>
        <button type="button" onClick={() => setView(addMonths(view, 1))} className="grid size-9 place-items-center rounded-full hover:bg-ivory" aria-label="Next month">
          <ChevronRight className="size-5" />
        </button>
      </div>
      <div className={`grid gap-6 ${months > 1 ? "sm:grid-cols-2" : ""}`}>
        {Array.from({ length: months }, (_, mi) => {
          const m = addMonths(view, mi);
          const lead = weekdayIndex(m);
          const n = daysInMonth(m);
          return (
            <div key={m} className={mi > 0 ? "hidden sm:block" : ""}>
              <p className="mb-2 text-center font-display text-sm font-bold">{monthLabel(m)}</p>
              <div className="grid grid-cols-7 text-center text-[11px] font-semibold text-slate">
                {WEEKDAYS.map((w) => (
                  <span key={w} className="py-1">{w}</span>
                ))}
              </div>
              <div className="grid grid-cols-7" role="grid" aria-label={monthLabel(m)}>
                {Array.from({ length: lead }, (_, i) => (
                  <span key={`e${i}`} />
                ))}
                {Array.from({ length: n }, (_, i) => {
                  const d = addDays(m, i);
                  const s = state(d);
                  return (
                    <button
                      key={d}
                      type="button"
                      disabled={s.disabled}
                      onClick={() => click(d)}
                      onMouseEnter={() => setHover(d)}
                      title={s.reason || undefined}
                      aria-pressed={s.isStart || s.isEnd}
                      aria-label={`${d}${s.reason ? `, ${s.reason}` : ""}`}
                      className={[
                        "relative m-px aspect-square rounded-full text-sm transition-colors",
                        s.isStart || s.isEnd ? "bg-charcoal font-bold text-white" : "",
                        s.inRange ? "rounded-none bg-ivory-deep" : "",
                        !s.isStart && !s.isEnd && !s.inRange && !s.disabled ? "hover:bg-ivory hover:ring-1 hover:ring-charcoal" : "",
                        s.disabled ? "cursor-not-allowed text-charcoal/25" : "",
                        s.isBlocked && !s.past ? "line-through decoration-brand/60" : "",
                      ].join(" ")}
                    >
                      {i + 1}
                    </button>
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>
      <div className="mt-3 flex items-center justify-between text-xs text-slate">
        {unavailable.length > 0 ? (
          <span className="flex items-center gap-2">
            <span className="line-through decoration-brand/60">12</span> unavailable
          </span>
        ) : (
          <span />
        )}
        {(checkIn || checkOut) && (
          <button type="button" className="font-semibold text-charcoal underline" onClick={() => onChange(null, null)}>
            Clear dates
          </button>
        )}
      </div>
    </div>
  );
}
