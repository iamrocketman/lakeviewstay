//! Personal details and ID photo that guests give with a website booking request, so the
//! owner knows who is staying and can claim for damage. Stored in `booking_guest_details`,
//! readable only through admin endpoints, and the ID photo is purged on a schedule.

use base64::Engine;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// What the guest ticks before sending a request. Stored verbatim with the booking.
pub const TERMS_TEXT: &str = "I confirm these details are true. I agree to the house rules, and I will pay for any damage to, or loss of, the apartment, its furniture or its contents during my stay.";
/// Largest ID photo accepted (the website shrinks photos before upload, so real ones are far smaller).
pub const MAX_ID_PHOTO_BYTES: usize = 5 * 1024 * 1024;
/// ID photos are deleted this many days after check-out…
pub const KEEP_ID_DAYS_AFTER_STAY: i32 = 90;
/// …or this many days after a request is declined/cancelled (CANCELLED or REJECTED).
pub const KEEP_ID_DAYS_IF_CANCELLED: i32 = 30;

#[derive(Clone)]
pub struct GuestDetails {
    pub home_address: String,
    pub emergency_name: String,
    pub emergency_phone: String,
    pub other_adults: Vec<String>,
    pub id_photo: Vec<u8>,
    pub id_photo_type: &'static str,
}

// Never print personal data or photo bytes into logs.
impl std::fmt::Debug for GuestDetails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuestDetails")
            .field("id_photo_bytes", &self.id_photo.len())
            .finish_non_exhaustive()
    }
}

/// Decode an uploaded ID photo (base64, optionally a `data:` URL) and check it really is an image.
pub fn decode_id_photo(raw: &str) -> Result<(Vec<u8>, &'static str), &'static str> {
    let b64 = match raw.find(";base64,") {
        Some(i) if raw.starts_with("data:") => &raw[i + 8..],
        _ => raw,
    }
    .trim();
    if b64.is_empty() {
        return Err("Please add a photo of your NID, passport or driving licence");
    }
    if b64.len() > MAX_ID_PHOTO_BYTES / 3 * 4 + 8 {
        return Err("The ID photo is too large (max 5 MB)");
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|_| "The ID photo could not be read. Please choose it again.")?;
    if bytes.len() > MAX_ID_PHOTO_BYTES {
        return Err("The ID photo is too large (max 5 MB)");
    }
    let ct =
        crate::images::sniff(&bytes).ok_or("The ID photo must be a JPEG, PNG or WebP image")?;
    Ok((bytes, ct))
}

pub async fn insert(
    conn: &mut PgConnection,
    booking_id: Uuid,
    d: &GuestDetails,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO booking_guest_details (booking_id, home_address, emergency_name, emergency_phone, other_adults, terms_text, id_photo, id_photo_type, id_photo_bytes)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(booking_id)
    .bind(&d.home_address)
    .bind(&d.emergency_name)
    .bind(&d.emergency_phone)
    .bind(&d.other_adults)
    .bind(TERMS_TEXT)
    .bind(&d.id_photo)
    .bind(d.id_photo_type)
    .bind(d.id_photo.len() as i32)
    .execute(conn)
    .await?;
    Ok(())
}

/// Delete ID photos that are past their keep period. Returns how many were removed.
pub async fn purge_old_id_photos(pool: &PgPool) -> sqlx::Result<u64> {
    let r = sqlx::query(
        "UPDATE booking_guest_details d SET id_photo = NULL, id_photo_purged_at = now()
           FROM bookings b
          WHERE b.id = d.booking_id AND d.id_photo IS NOT NULL
            AND (   (b.status IN ('PENDING_APPROVAL','AWAITING_PAYMENT','PAYMENT_SUBMITTED','CONFIRMED','COMPLETED') AND b.check_out < CURRENT_DATE - $1)
                 OR (b.status IN ('CANCELLED','REJECTED') AND COALESCE(b.cancelled_at, b.updated_at) < now() - make_interval(days => $2)))",
    )
    .bind(KEEP_ID_DAYS_AFTER_STAY)
    .bind(KEEP_ID_DAYS_IF_CANCELLED)
    .execute(pool)
    .await?;
    Ok(r.rows_affected())
}
