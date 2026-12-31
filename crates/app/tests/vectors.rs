//! The protocol's rules together with Windows' hashing and signature check,
//! held to the fixed values of `docs/protocol-vectors.json`. Those values
//! were made outside this code, so a match here shows more than that the
//! code agrees with itself.

use ccomem_app::proto;
use ccomem_win_user::{sha256, verify};
use serde_json::Value;

/// The two requests of the vectors: an empty batch, and one with a character
/// that has every section.
const REQUESTS: [&str; 2] = ["request", "request_full"];

fn vectors() -> Value {
    serde_json::from_str(include_str!("../../../docs/protocol-vectors.json")).unwrap()
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

/// A binary value of the vectors, which must have exactly `N` bytes.
fn bytes<const N: usize>(value: &Value, key: &str) -> [u8; N] {
    proto::b64u_decode(text(value, key))
        .unwrap()
        .try_into()
        .unwrap()
}

/// The public key, the hash of the signed text and the signature of the
/// vectors' request.
fn signed_request() -> ([u8; 65], [u8; 32], [u8; 64]) {
    let vectors = vectors();
    let request = &vectors["request"];
    let digest = sha256(text(request, "signed_text").as_bytes()).unwrap();
    (
        bytes(&vectors, "public_key"),
        digest,
        bytes(request, "signature"),
    )
}

#[test]
fn key_id_is_the_hash_of_the_public_key() {
    let vectors = vectors();
    let public: [u8; 65] = bytes(&vectors, "public_key");
    assert_eq!(
        proto::key_id(&sha256(&public).unwrap()),
        text(&vectors, "key_id")
    );
}

#[test]
fn check_code_is_the_fixed_one() {
    let vectors = vectors();
    let check_text = proto::check_text(text(&vectors, "key_id"), text(&vectors, "state"));
    let code = proto::check_code(&sha256(check_text.as_bytes()).unwrap());
    assert_eq!(code, text(&vectors, "check_code"));
}

#[test]
fn body_hash_is_the_fixed_one() {
    let vectors = vectors();
    for name in REQUESTS {
        let request = &vectors[name];
        let hash = sha256(text(request, "body").as_bytes()).unwrap();
        assert_eq!(proto::b64u_encode(&hash), text(request, "body_hash"));
    }
}

#[test]
fn a_signature_made_elsewhere_verifies() {
    let (public, digest, signature) = signed_request();
    assert!(verify(&public, &digest, &signature));
}

#[test]
fn the_text_this_program_signs_verifies() {
    // The same check, with the signed text built by this program's own rules
    // from the parts of the request and not taken whole from the vectors.
    let vectors = vectors();
    let public: [u8; 65] = bytes(&vectors, "public_key");
    for name in REQUESTS {
        let request = &vectors[name];
        let body_hash = proto::b64u_encode(&sha256(text(request, "body").as_bytes()).unwrap());
        let signed = proto::signed_text(
            text(request, "method"),
            &proto::upload_host(&format!("https://{}", text(request, "host"))).unwrap(),
            text(request, "path"),
            &proto::key_id(&sha256(&public).unwrap()),
            request["time"].as_u64().unwrap(),
            request["number"].as_u64().unwrap(),
            &body_hash,
        );
        assert_eq!(signed, text(request, "signed_text"), "{name}");
        let digest = sha256(signed.as_bytes()).unwrap();
        assert!(
            verify(&public, &digest, &bytes(request, "signature")),
            "{name}"
        );
    }
}

#[test]
fn a_changed_public_key_does_not_verify() {
    let (public, digest, signature) = signed_request();
    for place in 0..public.len() {
        let mut changed = public;
        changed[place] ^= 0x01;
        assert!(!verify(&changed, &digest, &signature), "byte {place}");
    }
}

#[test]
fn a_changed_digest_does_not_verify() {
    let (public, digest, signature) = signed_request();
    for place in 0..digest.len() {
        let mut changed = digest;
        changed[place] ^= 0x01;
        assert!(!verify(&public, &changed, &signature), "byte {place}");
    }
}

#[test]
fn a_changed_signature_does_not_verify() {
    let (public, digest, signature) = signed_request();
    for place in 0..signature.len() {
        let mut changed = signature;
        changed[place] ^= 0x01;
        assert!(!verify(&public, &digest, &changed), "byte {place}");
    }
}

#[test]
fn a_changed_signed_text_does_not_verify() {
    let vectors = vectors();
    let request = &vectors["request"];
    let (public, _, signature) = signed_request();
    // One second later, and nothing else changed.
    let later = text(request, "signed_text").replace("\n1798700000\n", "\n1798700001\n");
    assert_ne!(later, text(request, "signed_text"));
    assert!(!verify(
        &public,
        &sha256(later.as_bytes()).unwrap(),
        &signature
    ));
}
