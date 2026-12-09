//! Public data shapes and their loaders.

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImageDto {
    pub id: Uuid,
    #[sqlx(skip)]
    pub url: String,
    pub alt: String,
    pub sort_order: i32,
    #[serde(skip)]
    pub property_id: Uuid,
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AmenityDto {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub icon: String,
    pub category: String,
    #[serde(skip)]
    #[sqlx(default)]
    pub property_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PropertyRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub is_placeholder: bool,
    pub status: String,
    pub summary: String,
    pub description: String,
    pub address_line: String,
    pub area: String,
    pub city: String,
    pub country: String,
    pub approx_location: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub bedrooms: i32,
    pub beds: i32,
    pub bathrooms: i32,
    pub max_guests: i32,
    /// Floor area in square feet
    pub size_sqft: Option<i32>,
    pub nightly_price: i64,
    pub cleaning_fee: i64,
    pub currency: String,
    pub min_nights: i32,
    pub max_nights: i32,
    pub check_in_time: String,
    pub check_out_time: String,
    pub timezone: String,
    pub house_rules: Vec<String>,
    pub sort_order: i32,
    pub is_featured: bool,
}

#[macro_export]
macro_rules! property_cols {
    () => {
        "id, slug, name, is_placeholder, status, summary, description, address_line, area, city, country, approx_location, latitude, longitude, bedrooms, beds, bathrooms, max_guests, size_sqft, nightly_price, cleaning_fee, currency, min_nights, max_nights, check_in_time, check_out_time, timezone, house_rules, sort_order, is_featured"
    };
}

/// Public property (exact street address is NOT included — shared after confirmation).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicProperty {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub is_placeholder: bool,
    pub summary: String,
    pub description: String,
    pub area: String,
    pub city: String,
    pub approx_location: String,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub bedrooms: i32,
    pub beds: i32,
    pub bathrooms: i32,
    pub max_guests: i32,
    /// Floor area in square feet
    pub size_sqft: Option<i32>,
    pub nightly_price: i64,
    pub cleaning_fee: i64,
    pub currency: String,
    pub min_nights: i32,
    pub max_nights: i32,
    pub check_in_time: String,
    pub check_out_time: String,
    pub house_rules: Vec<String>,
    pub is_featured: bool,
    pub images: Vec<ImageDto>,
    pub amenities: Vec<AmenityDto>,
    /// Only present when dates were supplied to the listing endpoint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_for_dates: Option<bool>,
}

impl PublicProperty {
    pub fn from_row(p: PropertyRow, images: Vec<ImageDto>, amenities: Vec<AmenityDto>) -> Self {
        PublicProperty {
            id: p.id,
            slug: p.slug,
            name: p.name,
            is_placeholder: p.is_placeholder,
            summary: p.summary,
            description: p.description,
            area: p.area,
            city: p.city,
            approx_location: p.approx_location,
            latitude: p.latitude,
            longitude: p.longitude,
            bedrooms: p.bedrooms,
            beds: p.beds,
            bathrooms: p.bathrooms,
            max_guests: p.max_guests,
            size_sqft: p.size_sqft,
            nightly_price: p.nightly_price,
            cleaning_fee: p.cleaning_fee,
            currency: p.currency,
            min_nights: p.min_nights,
            max_nights: p.max_nights,
            check_in_time: p.check_in_time,
            check_out_time: p.check_out_time,
            house_rules: p.house_rules,
            is_featured: p.is_featured,
            images,
            amenities,
            available_for_dates: None,
        }
    }
}

pub fn image_url(id: Uuid) -> String {
    format!("/api/images/{id}")
}

/// Images and amenities for a set of properties, grouped by property id.
pub async fn load_media(
    pool: &PgPool,
    ids: &[Uuid],
) -> sqlx::Result<(HashMap<Uuid, Vec<ImageDto>>, HashMap<Uuid, Vec<AmenityDto>>)> {
    let images: Vec<ImageDto> = sqlx::query_as("SELECT id, alt, sort_order, property_id FROM property_images WHERE property_id = ANY($1) ORDER BY sort_order, created_at")
        .bind(ids)
        .fetch_all(pool)
        .await?;
    let amenities: Vec<AmenityDto> = sqlx::query_as(
        "SELECT a.id, a.key, a.name, a.icon, a.category, pa.property_id FROM property_amenities pa JOIN amenities a ON a.id = pa.amenity_id
          WHERE pa.property_id = ANY($1) ORDER BY a.sort_order, a.name",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    let mut im: HashMap<Uuid, Vec<ImageDto>> = HashMap::new();
    for mut i in images {
        i.url = image_url(i.id);
        im.entry(i.property_id).or_default().push(i);
    }
    let mut am: HashMap<Uuid, Vec<AmenityDto>> = HashMap::new();
    for a in amenities {
        if let Some(pid) = a.property_id {
            am.entry(pid).or_default().push(a);
        }
    }
    Ok((im, am))
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewDto {
    pub id: Uuid,
    pub guest_name: String,
    pub guest_origin: Option<String>,
    pub rating: i32,
    pub comment: String,
    pub property_name: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PublicSettings {
    pub business_name: String,
    pub phone: String,
    pub whatsapp: String,
    pub email: String,
    pub address: String,
    pub facebook_url: String,
    pub instagram_url: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AvailabilityDto {
    /// Today in the property's timezone
    pub today: NaiveDate,
    pub unavailable: Vec<crate::booking::availability::DateRange>,
}
