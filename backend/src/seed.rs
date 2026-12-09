//! Seed: amenity catalogue and TWO CLEARLY MARKED PLACEHOLDER properties. Placeholder
//! values are NOT real — edit them in the admin dashboard before going live. Idempotent.

use sqlx::PgPool;

use crate::auth::new_token;

const AMENITIES: &[(&str, &str, &str, &str)] = &[
    ("wifi", "Wi-Fi", "Wifi", "Essentials"),
    ("ac", "Air conditioning", "AirVent", "Essentials"),
    ("kitchen", "Kitchen", "CookingPot", "Kitchen"),
    ("fridge", "Refrigerator", "Refrigerator", "Kitchen"),
    ("microwave", "Microwave", "Microwave", "Kitchen"),
    ("washer", "Washing machine", "WashingMachine", "Essentials"),
    ("tv", "TV", "Tv", "Entertainment"),
    ("hot-water", "Hot water", "ShowerHead", "Bathroom"),
    ("generator", "Generator / power backup", "Zap", "Building"),
    ("lift", "Lift", "ArrowUpDown", "Building"),
    ("parking", "Parking", "Car", "Building"),
    ("security", "24/7 security", "ShieldCheck", "Building"),
    ("cctv", "CCTV in common areas", "Cctv", "Building"),
    ("workspace", "Dedicated workspace", "Laptop", "Essentials"),
    ("iron", "Iron", "Shirt", "Essentials"),
    ("linens", "Bed linen & towels", "BedDouble", "Bathroom"),
    ("toiletries", "Basic toiletries", "SprayCan", "Bathroom"),
    ("balcony", "Balcony", "Fence", "Outdoor"),
    ("family", "Family friendly", "Baby", "General"),
    ("self-checkin", "Self check-in", "KeyRound", "General"),
];

pub async fn run(pool: &PgPool) -> anyhow::Result<()> {
    for (i, (key, name, icon, cat)) in AMENITIES.iter().enumerate() {
        sqlx::query("INSERT INTO amenities (key, name, icon, category, sort_order) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (key) DO NOTHING")
            .bind(key)
            .bind(name)
            .bind(icon)
            .bind(cat)
            .bind(i as i32)
            .execute(pool)
            .await?;
    }
    println!("✓ {} amenities", AMENITIES.len());

    let rules = vec![
        "PLACEHOLDER — replace with your real house rules".to_string(),
        "No smoking inside the apartment".into(),
        "No parties or events".into(),
        "Please respect neighbours: quiet hours 10 PM – 7 AM".into(),
    ];
    // (slug, name, sort order, public location text, street address, latitude/longitude)
    const FLORETTA: &str = "House 1, Road 1A, Sector 10, Uttara, Dhaka, Bangladesh";
    for (slug, name, order, location, address, coords) in [
        (
            "uttara-apartment-1",
            "Uttara Apartment 1 (placeholder)",
            1,
            "Uttara, Dhaka",
            "",
            None,
        ),
        (
            "uttara-apartment-2",
            "Floretta Apartments, Sector 10",
            2,
            FLORETTA,
            FLORETTA,
            Some((23.879215_f64, 90.387773_f64)),
        ),
    ] {
        let id: Option<uuid::Uuid> = sqlx::query_scalar(
            "INSERT INTO properties (slug, name, is_placeholder, summary, description, approx_location, address_line, latitude, longitude, nightly_price, house_rules, sort_order, ical_export_token)
             VALUES ($1, $2, TRUE,
                     'PLACEHOLDER summary — replace with a one-line description of this apartment.',
                     'PLACEHOLDER description. Replace this text in the admin dashboard with an accurate description of the apartment: layout, furnishing, view, building facilities and what makes it comfortable.',
                     $6, $7, $8, $9, 0, $3, $4, $5)
             ON CONFLICT (slug) DO NOTHING RETURNING id",
        )
        .bind(slug)
        .bind(name)
        .bind(&rules)
        .bind(order)
        .bind(new_token())
        .bind(location)
        .bind(address)
        .bind(coords.map(|c: (f64, f64)| c.0))
        .bind(coords.map(|c: (f64, f64)| c.1))
        .fetch_optional(pool)
        .await?;
        match id {
            Some(id) => {
                sqlx::query("INSERT INTO property_amenities (property_id, amenity_id) SELECT $1, id FROM amenities WHERE key IN ('wifi','ac','kitchen','hot-water') ON CONFLICT DO NOTHING")
                    .bind(id)
                    .execute(pool)
                    .await?;
                println!(
                    "✓ placeholder property created: {slug} (price 0 = not bookable until you set it)"
                );
            }
            None => println!("• property {slug} exists — left unchanged"),
        }
    }
    println!("! Contact details are empty — fill them in Admin → Settings.");
    Ok(())
}
