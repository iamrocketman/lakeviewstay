/** Guest-facing labels for booking and payment states (shared by status lookup and account pages). */
export const BOOKING_STATUS: Record<string, { label: string; cls: string; text: string }> = {
  PENDING: { label: "Pending", cls: "bg-amber-100 text-amber-900", text: "We have your request and will contact you to confirm. Your dates are not reserved until confirmed." },
  CONFIRMED: { label: "Confirmed", cls: "bg-emerald-100 text-emerald-900", text: "Your stay is confirmed. We look forward to hosting you." },
  CANCELLED: { label: "Cancelled", cls: "bg-brand-soft text-brand-dark", text: "This booking was cancelled. Contact us if you have questions." },
  COMPLETED: { label: "Completed", cls: "bg-ivory-deep text-charcoal", text: "Thank you for staying with us!" },
};

export const PAYMENT_STATUS: Record<string, string> = { UNPAID: "Not paid yet", PARTIALLY_PAID: "Partially paid", PAID: "Paid", REFUNDED: "Refunded" };

/** Where guest sign-in may send you back to: account pages or an apartment page (no open redirects). */
export function safeAccountNext(raw: string | string[] | undefined): string {
  const v = Array.isArray(raw) ? raw[0] : raw;
  return v && /^\/(account|properties)(\/[A-Za-z0-9/_\-?=&%.]*)?$/.test(v) && !v.startsWith("//") ? v : "/account";
}
