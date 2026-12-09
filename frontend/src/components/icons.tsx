import {
  AirVent, ArrowUpDown, Baby, BedDouble, Car, Cctv, Check, CookingPot, Fence, Gamepad2, KeyRound, Laptop, Microwave,
  Refrigerator, Shirt, ShieldCheck, ShowerHead, SprayCan, Tv, WashingMachine, Wifi, Zap, type LucideIcon,
} from "lucide-react";

/** Icons available for amenities (Amenity.icon stores one of these names). */
export const AMENITY_ICONS: Record<string, LucideIcon> = {
  AirVent, ArrowUpDown, Baby, BedDouble, Car, Cctv, Check, CookingPot, Fence, Gamepad2, KeyRound, Laptop, Microwave,
  Refrigerator, Shirt, ShieldCheck, ShowerHead, SprayCan, Tv, WashingMachine, Wifi, Zap,
};

export function AmenityIcon({ name, className }: { name: string; className?: string }) {
  const Icon = AMENITY_ICONS[name] ?? Check;
  return <Icon className={className} aria-hidden />;
}
