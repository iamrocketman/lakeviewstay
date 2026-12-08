import { nightsBetween, type ISODate } from "./dates";

export type PriceInput = {
  nightlyPrice: number;
  cleaningFee: number;
};

export type PriceQuote = {
  nights: number;
  nightlyRate: number;
  subtotal: number;
  cleaningFee: number;
  total: number;
};

/**
 * Price for a stay. All amounts are whole BDT (integers).
 * Designed so seasonal / per-night pricing can later replace `nightlyRate * nights`
 * without changing callers.
 */
export function quote(p: PriceInput, checkIn: ISODate, checkOut: ISODate): PriceQuote {
  const nights = nightsBetween(checkIn, checkOut);
  if (nights <= 0) throw new Error("Check-out must be after check-in");
  const subtotal = p.nightlyPrice * nights;
  return {
    nights,
    nightlyRate: p.nightlyPrice,
    subtotal,
    cleaningFee: p.cleaningFee,
    total: subtotal + p.cleaningFee,
  };
}

export function formatBDT(amount: number): string {
  return `৳${new Intl.NumberFormat("en-IN").format(amount)}`;
}
