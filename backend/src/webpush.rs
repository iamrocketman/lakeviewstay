//! Web Push (RFC 8030) with VAPID (RFC 8292) and aes128gcm payload encryption (RFC 8291),
//! using pure-Rust crypto. Push endpoints act like credentials: never log them.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use sha2::Sha256;

/// The server's VAPID identity (from VAPID_PUBLIC_KEY / VAPID_PRIVATE_KEY / VAPID_SUBJECT).
pub struct Vapid {
    key: SecretKey,
    /// Uncompressed P-256 public key, base64url (what browsers need as applicationServerKey)
    pub public_b64: String,
    subject: String,
}

impl std::fmt::Debug for Vapid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vapid")
            .field("public_b64", &self.public_b64)
            .finish_non_exhaustive()
    }
}

fn public_bytes(k: &SecretKey) -> Vec<u8> {
    k.public_key()
        .as_affine()
        .to_sec1_point(false)
        .as_bytes()
        .to_vec()
}

fn random_secret() -> SecretKey {
    loop {
        let mut b = [0u8; 32];
        rand::fill(&mut b);
        if let Ok(k) = SecretKey::from_slice(&b) {
            return k;
        }
    }
}

impl Vapid {
    pub fn new(private_b64: &str, subject: &str) -> Result<Self, String> {
        let raw = B64
            .decode(private_b64.trim())
            .map_err(|_| "VAPID_PRIVATE_KEY is not base64url".to_string())?;
        let key = SecretKey::from_slice(&raw)
            .map_err(|_| "VAPID_PRIVATE_KEY is not a P-256 key".to_string())?;
        let subject = subject.trim();
        if !(subject.starts_with("mailto:") || subject.starts_with("https://")) {
            return Err("VAPID_SUBJECT must start with mailto: or https://".into());
        }
        Ok(Vapid {
            public_b64: B64.encode(public_bytes(&key)),
            key,
            subject: subject.to_string(),
        })
    }

    /// Reads the env vars; None when push is not configured. Checks the public key matches.
    pub fn from_env() -> Option<Result<Self, String>> {
        let private = std::env::var("VAPID_PRIVATE_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())?;
        let subject =
            std::env::var("VAPID_SUBJECT").unwrap_or_else(|_| "mailto:admin@example.com".into());
        Some(
            Vapid::new(&private, &subject).and_then(|v| match std::env::var("VAPID_PUBLIC_KEY") {
                Ok(p) if !p.trim().is_empty() && p.trim() != v.public_b64 => {
                    Err("VAPID_PUBLIC_KEY does not match VAPID_PRIVATE_KEY".into())
                }
                _ => Ok(v),
            }),
        )
    }

    /// A fresh key pair: (public, private), both base64url.
    pub fn generate() -> (String, String) {
        let k = random_secret();
        (B64.encode(public_bytes(&k)), B64.encode(k.to_bytes()))
    }

    /// `Authorization` header value for a push service origin, valid for 12 hours.
    pub fn authorization(&self, endpoint: &str, now_unix: i64) -> Result<String, String> {
        let u = url::Url::parse(endpoint).map_err(|_| "bad endpoint".to_string())?;
        let aud = u.origin().ascii_serialization();
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(
            serde_json::json!({ "aud": aud, "exp": now_unix + 12 * 3600, "sub": self.subject })
                .to_string(),
        );
        let signing_input = format!("{header}.{claims}");
        let sig: Signature = SigningKey::from(&self.key).sign(signing_input.as_bytes());
        // JWS wants raw r||s (64 bytes), not DER.
        let jwt = format!("{signing_input}.{}", B64.encode(sig.to_bytes()));
        Ok(format!("vapid t={jwt}, k={}", self.public_b64))
    }
}

/// RFC 8291 encryption of one record. `as_key` and `salt` are random per message in real use.
pub fn encrypt_with(
    ua_public: &[u8],
    auth: &[u8],
    plaintext: &[u8],
    as_key: &SecretKey,
    salt: &[u8; 16],
) -> Result<Vec<u8>, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    use aes_gcm::{Aes128Gcm, Nonce};
    use hkdf::Hkdf;

    if plaintext.len() > 3993 {
        return Err("payload too large".into());
    }
    let ua = PublicKey::from_sec1_bytes(ua_public).map_err(|_| "bad p256dh key".to_string())?;
    if auth.len() != 16 {
        return Err("bad auth secret".into());
    }
    let as_public = public_bytes(as_key);
    let shared = p256::ecdh::diffie_hellman(as_key.to_nonzero_scalar(), ua.as_affine());

    let mut key_info = Vec::with_capacity(14 + 65 + 65);
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(&as_public);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes().as_slice())
        .expand(&key_info, &mut ikm)
        .map_err(|_| "hkdf".to_string())?;
    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| "hkdf".to_string())?;
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|_| "hkdf".to_string())?;

    let mut record = plaintext.to_vec();
    record.push(0x02); // last-record delimiter, no padding
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|_| "aes".to_string())?;
    let ct = cipher
        .encrypt(&Nonce::from(nonce), record.as_slice())
        .map_err(|_| "aes".to_string())?;

    let mut out = Vec::with_capacity(86 + ct.len());
    out.extend_from_slice(salt);
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(65);
    out.extend_from_slice(&as_public);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn encrypt(p256dh_b64: &str, auth_b64: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let ua = B64
        .decode(p256dh_b64.trim_end_matches('='))
        .map_err(|_| "bad p256dh".to_string())?;
    let auth = B64
        .decode(auth_b64.trim_end_matches('='))
        .map_err(|_| "bad auth".to_string())?;
    let mut salt = [0u8; 16];
    rand::fill(&mut salt);
    encrypt_with(&ua, &auth, plaintext, &random_secret(), &salt)
}

#[derive(Debug)]
pub enum PushError {
    /// 404/410: the subscription is gone; delete it
    Gone,
    Failed(String),
}

/// Deliver one encrypted message.
pub async fn send(
    client: &reqwest::Client,
    vapid: &Vapid,
    endpoint: &str,
    p256dh: &str,
    auth: &str,
    payload: &[u8],
    ttl_secs: u32,
) -> Result<(), PushError> {
    if !endpoint.starts_with("https://") {
        return Err(PushError::Failed("endpoint must be https".into()));
    }
    let body = encrypt(p256dh, auth, payload).map_err(PushError::Failed)?;
    let authz = vapid
        .authorization(endpoint, chrono::Utc::now().timestamp())
        .map_err(PushError::Failed)?;
    let r = client
        .post(endpoint)
        .header("Authorization", authz)
        .header("TTL", ttl_secs.to_string())
        .header("Urgency", "high")
        .header("Content-Encoding", "aes128gcm")
        .header("Content-Type", "application/octet-stream")
        .body(body)
        .send()
        .await
        .map_err(|e| PushError::Failed(format!("network: {}", e.without_url())))?;
    match r.status().as_u16() {
        200..=299 => Ok(()),
        404 | 410 => Err(PushError::Gone),
        s => Err(PushError::Failed(format!("push service returned {s}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Vec<u8> {
        B64.decode(s).unwrap()
    }

    /// RFC 8291 Appendix A.
    #[test]
    fn matches_rfc8291_example() {
        let as_key =
            SecretKey::from_slice(&d("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        assert_eq!(
            B64.encode(public_bytes(&as_key)),
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
        );
        let ua_public = d(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let auth = d("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = d("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let out = encrypt_with(
            &ua_public,
            &auth,
            b"When I grow up, I want to be a watermelon",
            &as_key,
            &salt,
        )
        .unwrap();
        assert_eq!(
            B64.encode(out),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn vapid_jwt_is_es256_raw_signature_for_the_endpoint_origin() {
        use p256::ecdsa::signature::Verifier;
        let (public, private) = Vapid::generate();
        let v = Vapid::new(&private, "mailto:host@example.com").unwrap();
        assert_eq!(v.public_b64, public);
        let h = v
            .authorization("https://fcm.googleapis.com/fcm/send/abc", 1_700_000_000)
            .unwrap();
        let jwt = h
            .strip_prefix("vapid t=")
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        let claims: serde_json::Value = serde_json::from_slice(&d(parts[1])).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_700_000_000 + 12 * 3600);
        let sig_bytes = d(parts[2]);
        assert_eq!(sig_bytes.len(), 64);
        let sig = Signature::from_slice(&sig_bytes).unwrap();
        let vk = p256::ecdsa::VerifyingKey::from(&SigningKey::from(&v.key));
        vk.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
            .unwrap();
        assert!(h.ends_with(&format!(", k={public}")));
    }
}
