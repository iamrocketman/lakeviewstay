/** Guest-facing labels for booking and payment states (shared by status lookup and account pages). */
export const BOOKING_STATUS: Record<string, { label: string; cls: string; text: string }> = {
  PENDING_APPROVAL: { label: "Waiting for approval", cls: "bg-amber-100 text-amber-900", text: "We have your request. If the dates are free, we will email you a link to pay and secure them. Your dates are not reserved yet." },
  AWAITING_PAYMENT: { label: "Approved, payment needed", cls: "bg-amber-100 text-amber-900", text: "Your request is approved and the dates are held for you. Pay by bKash or Nagad using the link in your email before the deadline to confirm." },
  PAYMENT_SUBMITTED: { label: "Payment being checked", cls: "bg-sky-100 text-sky-900", text: "Thank you. We are checking your payment and will email you as soon as your stay is confirmed." },
  CONFIRMED: { label: "Confirmed", cls: "bg-emerald-100 text-emerald-900", text: "Your stay is confirmed. We look forward to hosting you." },
  REJECTED: { label: "Not accepted", cls: "bg-brand-soft text-brand-dark", text: "We could not accept this request. Nothing was charged. You are welcome to request other dates." },
  CANCELLED: { label: "Cancelled", cls: "bg-brand-soft text-brand-dark", text: "This booking was cancelled. Contact us if you have questions." },
  COMPLETED: { label: "Completed", cls: "bg-ivory-deep text-charcoal", text: "Thank you for staying with us." },
};

/** Fallback label for an unknown status. */
export const DEFAULT_STATUS = BOOKING_STATUS.PENDING_APPROVAL;

/** Statuses that still need something from the guest or the host. */
export const ACTIVE_STATUSES = ["PENDING_APPROVAL", "AWAITING_PAYMENT", "PAYMENT_SUBMITTED", "CONFIRMED"];

export const PAYMENT_STATUS: Record<string, string> = { UNPAID: "Not paid yet", PARTIALLY_PAID: "Partially paid", PAID: "Paid", REFUNDED: "Refunded" };

/** Where guest sign-in may send you back to: account pages or an apartment page (no open redirects). */
export function safeAccountNext(raw: string | string[] | undefined): string {
  const v = Array.isArray(raw) ? raw[0] : raw;
  return v && /^\/(account|properties)(\/[A-Za-z0-9/_\-?=&%.]*)?$/.test(v) && !v.startsWith("//") ? v : "/account";
}
