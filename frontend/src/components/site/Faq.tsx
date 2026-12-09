import { ChevronDown } from "lucide-react";

export const FAQS: { q: string; a: string }[] = [
  {
    q: "How does booking work?",
    a: "Choose your dates and number of guests on an apartment page and send a booking request. You'll get a booking reference straight away. Your dates are reserved only once we confirm the request — we'll contact you by phone, WhatsApp or email.",
  },
  {
    q: "Do I pay online?",
    a: "Not at the moment. After we confirm your request we'll share payment details with you directly. You never need to pay before your booking is confirmed by us.",
  },
  {
    q: "Are the availability calendars accurate?",
    a: "Our calendars combine direct bookings with our Airbnb calendar, which is synced automatically and refreshed again when you send a request. Because external calendars aren't instant, every request is double-checked by us before confirmation.",
  },
  {
    q: "What are the check-in and check-out times?",
    a: "Check-in is from 1:00 PM and check-out is by 11:00 AM. If you need an early check-in or late check-out, mention it in your request and we'll do our best.",
  },
  {
    q: "What do I need to give when I book?",
    a: "Your name, phone and email, your permanent address, an emergency contact, the names of the other adults staying, and a photo of your NID, passport or driving licence. Only the owner can see them, and the ID photo is deleted after your stay.",
  },
  {
    q: "How can I check the status of my request?",
    a: "Use the “My booking” page with your booking reference and the email address you used. You can also message us on WhatsApp at any time.",
  },
  {
    q: "Is the minimum stay the same for every apartment?",
    a: "Each apartment can have its own minimum stay. The booking form shows it and won't let you send a request that's shorter.",
  },
];

export function Faq() {
  return (
    <div className="divide-y divide-line rounded-3xl border border-line bg-white">
      {FAQS.map((f) => (
        <details key={f.q} className="group px-6 py-5 [&_summary::-webkit-details-marker]:hidden">
          <summary className="flex cursor-pointer list-none items-center justify-between gap-4 font-display font-semibold">
            {f.q}
            <ChevronDown className="size-5 shrink-0 text-slate transition-transform group-open:rotate-180" aria-hidden />
          </summary>
          <p className="mt-3 max-w-3xl leading-relaxed text-charcoal/75">{f.a}</p>
        </details>
      ))}
    </div>
  );
}
