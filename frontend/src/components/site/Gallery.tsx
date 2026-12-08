"use client";

import Image from "next/image";
import { useCallback, useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, Grid2x2, X } from "lucide-react";
import { PropertyPhoto } from "./PropertyPhoto";

type Img = { id: string; url: string; alt: string };

export function Gallery({ images, name }: { images: Img[]; name: string }) {
  const [open, setOpen] = useState<number | null>(null);
  const n = images.length;
  const go = useCallback((d: number) => setOpen((i) => (i === null ? i : (i + d + n) % n)), [n]);

  useEffect(() => {
    if (open === null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(null);
      if (e.key === "ArrowRight") go(1);
      if (e.key === "ArrowLeft") go(-1);
    };
    document.addEventListener("keydown", onKey);
    document.body.style.overflow = "hidden";
    return () => {
      document.removeEventListener("keydown", onKey);
      document.body.style.overflow = "";
    };
  }, [open, go]);

  if (!n) {
    return (
      <div className="relative aspect-[16/9] overflow-hidden rounded-[2rem]">
        <PropertyPhoto alt={name} sizes="100vw" />
      </div>
    );
  }

  const tile = (i: number, cls: string, sizes: string, priority = false) =>
    images[i] && (
      <button type="button" onClick={() => setOpen(i)} className={`relative overflow-hidden ${cls}`} aria-label={`Open photo ${i + 1} of ${n}`}>
        <PropertyPhoto src={images[i].url} alt={images[i].alt || `${name} photo ${i + 1}`} sizes={sizes} priority={priority} className="transition-transform duration-500 hover:scale-[1.03]" />
      </button>
    );

  return (
    <>
      <div className="relative grid h-[300px] grid-cols-4 grid-rows-2 gap-2 overflow-hidden rounded-[2rem] sm:h-[460px]">
        {tile(0, n === 1 ? "col-span-4 row-span-2" : "col-span-4 row-span-2 sm:col-span-2", "(min-width:640px) 50vw, 100vw", true)}
        {tile(1, "hidden sm:block sm:col-span-2 sm:row-span-1 " + (n === 2 ? "sm:row-span-2" : ""), "25vw")}
        {tile(2, "hidden sm:block", "25vw")}
        {tile(3, "hidden sm:block", "25vw")}
        {n > 1 && (
          <button type="button" onClick={() => setOpen(0)} className="btn btn-ghost btn-sm absolute bottom-4 right-4 shadow">
            <Grid2x2 className="size-4" aria-hidden /> Show all {n} photos
          </button>
        )}
      </div>

      {open !== null && (
        <div role="dialog" aria-modal="true" aria-label={`${name} photos`} className="fixed inset-0 z-50 flex flex-col bg-charcoal/95 text-white">
          <div className="flex items-center justify-between p-4">
            <p className="text-sm">{open + 1} / {n}</p>
            <button type="button" onClick={() => setOpen(null)} className="grid size-10 place-items-center rounded-full hover:bg-white/10" aria-label="Close">
              <X className="size-5" />
            </button>
          </div>
          <div className="relative flex-1">
            <Image src={images[open].url} alt={images[open].alt || `${name} photo ${open + 1}`} fill sizes="100vw" className="object-contain" />
            {n > 1 && (
              <>
                <button type="button" onClick={() => go(-1)} className="absolute left-3 top-1/2 grid size-11 -translate-y-1/2 place-items-center rounded-full bg-white/10 hover:bg-white/20" aria-label="Previous photo">
                  <ChevronLeft className="size-6" />
                </button>
                <button type="button" onClick={() => go(1)} className="absolute right-3 top-1/2 grid size-11 -translate-y-1/2 place-items-center rounded-full bg-white/10 hover:bg-white/20" aria-label="Next photo">
                  <ChevronRight className="size-6" />
                </button>
              </>
            )}
          </div>
          {images[open].alt && <p className="p-4 text-center text-sm text-white/70">{images[open].alt}</p>}
        </div>
      )}
    </>
  );
}
