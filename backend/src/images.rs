//! Uploaded property photos. Type is decided by magic bytes, never by the client's
//! declared MIME type or file name. Bytes are stored in Postgres (`image_blobs`) and
//! served by the API with immutable caching; Next.js `<Image>` resizes/optimises them.
//! (A future S3/R2 backend can replace this module without API changes.)

pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

pub fn sniff(buf: &[u8]) -> Option<&'static str> {
    if buf.len() >= 3 && buf[..3] == [0xFF, 0xD8, 0xFF] {
        Some("image/jpeg")
    } else if buf.len() >= 8 && buf[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        Some("image/png")
    } else if buf.len() >= 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::sniff;
    #[test]
    fn sniffs() {
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"<svg xmlns="), None);
        assert_eq!(sniff(b"GIF89a"), None);
    }
}
