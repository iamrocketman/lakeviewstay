"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { CalendarDays, Search, Users } from "lucide-react";

function todayLocal(): string {
  return new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Dhaka" }).format(new Date());
}
function plusDays(iso: string, n: number) {
  const d = new Date(`${iso}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + n);
  return d.toISOString().slice(0, 10);
}

export function SearchBar({ initial, compact }: { initial?: { checkIn?: string; checkOut?: string; guests?: number }; compact?: boolean }) {
  const router = useRouter();
  const today = todayLocal();
  const [checkIn, setCheckIn] = useState(initial?.checkIn ?? "");
  const [checkOut, setCheckOut] = useState(initial?.checkOut ?? "");
  const [guests, setGuests] = useState(initial?.guests ?? 2);
  const [error, setError] = useState("");

  function submit(e: React.FormEvent) {
    e.preventDefault();
    if ((checkIn && !checkOut) || (!checkIn && checkOut)) return setError("Choose both check-in and check-out");
    if (checkIn && checkOut <= checkIn) return setError("Check-out must be after check-in");
    setError("");
    const q = new URLSearchParams();
    if (checkIn) q.set("checkIn", checkIn);
    if (checkOut) q.set("checkOut", checkOut);
    if (guests) q.set("guests", String(guests));
    router.push(`/properties?${q.toString()}`);
  }

  return (
    <form onSubmit={submit} role="search" aria-label="Search apartments" className={`card grid gap-2 p-2 ${compact ? "md:grid-cols-[1fr_1fr_.8fr_auto]" : "md:grid-cols-[1fr_1fr_.8fr_auto] md:rounded-full"}`}>
      <label className="flex items-center gap-3 rounded-2xl px-4 py-2.5 hover:bg-ivory md:rounded-full">
        <CalendarDays className="size-5 shrink-0 text-brand" aria-hidden />
        <span className="flex w-full flex-col">
          <span className="text-[11px] font-bold uppercase tracking-wider text-slate">Check-in</span>
          <input
            type="date"
            min={today}
            value={checkIn}
            onChange={(e) => {
              setCheckIn(e.target.value);
              if (!checkOut || checkOut <= e.target.value) setCheckOut(e.target.value ? plusDays(e.target.value, 1) : "");
            }}
            className="w-full bg-transparent text-sm font-semibold outline-none"
          />
        </span>
      </label>
      <label className="flex items-center gap-3 rounded-2xl px-4 py-2.5 hover:bg-ivory md:rounded-full">
        <CalendarDays className="size-5 shrink-0 text-brand" aria-hidden />
        <span className="flex w-full flex-col">
          <span className="text-[11px] font-bold uppercase tracking-wider text-slate">Check-out</span>
          <input
            type="date"
            min={checkIn ? plusDays(checkIn, 1) : plusDays(today, 1)}
            value={checkOut}
            onChange={(e) => setCheckOut(e.target.value)}
            className="w-full bg-transparent text-sm font-semibold outline-none"
          />
        </span>
      </label>
      <label className="flex items-center gap-3 rounded-2xl px-4 py-2.5 hover:bg-ivory md:rounded-full">
        <Users className="size-5 shrink-0 text-brand" aria-hidden />
        <span className="flex w-full flex-col">
          <span className="text-[11px] font-bold uppercase tracking-wider text-slate">Guests</span>
          <select value={guests} onChange={(e) => setGuests(Number(e.target.value))} className="w-full bg-transparent text-sm font-semibold outline-none">
            {Array.from({ length: 10 }, (_, i) => i + 1).map((n) => (
              <option key={n} value={n}>
                {n} guest{n > 1 ? "s" : ""}
              </option>
            ))}
          </select>
        </span>
      </label>
      <button type="submit" className="btn btn-primary h-full min-h-12 md:px-7">
        <Search className="size-4" aria-hidden /> Search
      </button>
      {error && (
        <p role="alert" className="px-4 pb-1 text-sm text-brand md:col-span-4">
          {error}
        </p>
      )}
    </form>
  );
}
