import Image from "next/image";
import { ImageOff } from "lucide-react";

/**
 * Property photo with a branded placeholder when no real photo has been uploaded yet.
 * We never show stock photos as if they were the actual apartment.
 */
export function PropertyPhoto({
  src,
  alt,
  sizes,
  priority,
  className = "",
}: {
  src?: string | null;
  alt: string;
  sizes: string;
  priority?: boolean;
  className?: string;
}) {
  if (src) {
    return (
      <Image
        src={src}
        alt={alt}
        fill
        sizes={sizes}
        priority={priority}
        className={`object-cover ${className}`}
      />
    );
  }
  return (
    <div
      className={`absolute inset-0 flex flex-col items-center justify-center gap-3 bg-[radial-gradient(circle_at_30%_20%,#fff_0%,#efe8da_55%,#e6dccb_100%)] text-slate ${className}`}
      role="img"
      aria-label={`${alt} — photo coming soon`}
    >
      <Image src="/brand/symbol-256.png" alt="" width={72} height={72} className="opacity-80" />
      <span className="flex items-center gap-1.5 text-xs font-medium uppercase tracking-widest">
        <ImageOff className="size-3.5" aria-hidden /> Photos coming soon
      </span>
    </div>
  );
}
