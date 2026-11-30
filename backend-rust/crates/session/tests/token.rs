//! Encode/decode/verify behaviour.

use std::time::Duration;

use session::{
    InvalidReason, SessionClaims, SessionError, SessionIdentity, Token, TokenCodec,
    AUTHENTICATION_ISSUER, PENPOT_AUDIENCE,
};
use transit::Value;
use uuid::Uuid;

const SECRET: &str = "token-test-secret";
const NOW: i64 = 1_700_000_000_000;

fn token() -> Token {
    Token::new(SECRET).unwrap()
}

fn claims(exp_ms: Option<i64>) -> SessionClaims {
    SessionClaims {
        iss: Some(AUTHENTICATION_ISSUER.to_owned()),
        aud: Some(PENPOT_AUDIENCE.to_owned()),
        sid: Some(Uuid::from_u128(0x1234)),
        iat_ms: Some(NOW - 1_000),
        uid: Some(Uuid::from_u128(0x5678)),
        sso_provider_id: Some(Uuid::from_u128(0x9abc)),
        sso_session_id: Some("sso-1".to_owned()),
        exp_ms,
        tid: None,
    }
}

fn invalid(reason: InvalidReason) -> SessionError {
    SessionError::invalid(reason)
}

#[test]
fn round_trips_every_claim() {
    let encoded = token().encode_at(&claims(Some(NOW + 60_000)), NOW).unwrap();
    let decoded = token().decode(&encoded).unwrap();
    assert_eq!(decoded.iss(), Some(AUTHENTICATION_ISSUER));
    assert_eq!(decoded.aud(), Some(PENPOT_AUDIENCE));
    assert_eq!(decoded.sid(), Some(Uuid::from_u128(0x1234)));
    assert_eq!(decoded.uid(), Some(Uuid::from_u128(0x5678)));
    assert_eq!(decoded.sso_provider_id(), Some(Uuid::from_u128(0x9abc)));
    assert_eq!(decoded.sso_session_id(), Some("sso-1"));
    assert_eq!(decoded.iat_ms(), Some(NOW - 1_000));
    assert_eq!(decoded.exp_ms(), Some(NOW + 60_000));
}

#[test]
fn defaults_iat_when_missing() {
    let encoded = token()
        .encode_at(
            &SessionClaims {
                iss: Some(AUTHENTICATION_ISSUER.to_owned()),
                ..SessionClaims::default()
            },
            NOW,
        )
        .unwrap();
    assert_eq!(token().decode(&encoded).unwrap().iat_ms(), Some(NOW));
}

#[test]
fn exp_equal_to_now_is_still_valid() {
    let encoded = token().encode_at(&claims(Some(NOW)), NOW).unwrap();
    assert!(token().verify(&encoded, None, NOW).is_ok());

    let encoded = token().encode_at(&claims(Some(NOW + 1)), NOW).unwrap();
    assert!(token().verify(&encoded, None, NOW).is_ok());
}

#[test]
fn exp_before_now_is_expired() {
    let encoded = token().encode_at(&claims(Some(NOW - 1)), NOW).unwrap();
    assert_eq!(
        token().verify(&encoded, None, NOW).unwrap_err(),
        invalid(InvalidReason::TokenExpired)
    );
}

#[test]
fn a_missing_exp_never_expires() {
    let encoded = token().encode_at(&claims(None), NOW).unwrap();
    assert!(token().verify(&encoded, None, i64::MAX / 2).is_ok());
}

#[test]
fn expiry_is_checked_before_the_issuer() {
    let mut claims = claims(Some(NOW - 1));
    claims.iss = Some("someone-else".to_owned());
    let encoded = token().encode_at(&claims, NOW).unwrap();
    assert_eq!(
        token()
            .verify(&encoded, Some(AUTHENTICATION_ISSUER), NOW)
            .unwrap_err(),
        invalid(InvalidReason::TokenExpired)
    );
}

#[test]
fn issuer_is_checked_only_when_requested() {
    let encoded = token().encode_at(&claims(None), NOW).unwrap();
    assert!(token().verify(&encoded, None, NOW).is_ok());
    assert!(token()
        .verify(&encoded, Some(AUTHENTICATION_ISSUER), NOW)
        .is_ok());

    let mut claims = claims(None);
    claims.iss = Some("someone-else".to_owned());
    let encoded = token().encode_at(&claims, NOW).unwrap();
    assert_eq!(
        token()
            .verify(&encoded, Some(AUTHENTICATION_ISSUER), NOW)
            .unwrap_err(),
        invalid(InvalidReason::InvalidIssuer)
    );
    assert!(token().verify(&encoded, None, NOW).is_ok());
}

#[test]
fn every_segment_rejects_tampering() {
    let encoded = token().encode_at(&claims(Some(NOW + 60_000)), NOW).unwrap();
    let parts: Vec<&str> = encoded.split('.').collect();
    assert_eq!(parts.len(), 5);

    for index in 0..parts.len() {
        let mut tampered = parts.clone();
        let segment = parts[index];
        let mut bytes = segment.as_bytes().to_vec();
        // Flip one character well inside the segment so the change is not a
        // pure padding-bit artefact.
        let position = 4.min(bytes.len() - 1);
        bytes[position] = if bytes[position] == b'A' { b'B' } else { b'A' };
        let replacement = String::from_utf8(bytes).unwrap();
        tampered[index] = &replacement;
        assert!(
            token().decode(&tampered.join(".")).is_err(),
            "segment {index} tampering was accepted"
        );
    }
}

#[test]
fn rejects_a_token_from_another_secret() {
    let encoded = token().encode_at(&claims(None), NOW).unwrap();
    let other = Token::new("other-secret").unwrap();
    assert_eq!(
        other.decode(&encoded).unwrap_err(),
        invalid(InvalidReason::IntegrityFailed)
    );
}

#[test]
fn rejects_a_payload_that_is_not_transit() {
    let encoded = token().codec().encrypt(b"\x01not transit").unwrap();
    assert_eq!(
        token().decode(&encoded).unwrap_err(),
        invalid(InvalidReason::InvalidClaims)
    );
}

#[test]
fn rejects_a_known_claim_with_the_wrong_type() {
    let payload = transit::encode(&Value::map([
        (Value::kw("iss"), Value::str(AUTHENTICATION_ISSUER)),
        (Value::kw("exp"), Value::Integer(NOW + 1)),
    ]));
    let encoded = token().codec().encrypt(payload.as_bytes()).unwrap();
    assert_eq!(
        token().decode(&encoded).unwrap_err(),
        invalid(InvalidReason::InvalidClaims)
    );
}

#[test]
fn session_claims_expire_from_created_at() {
    let identity = SessionIdentity {
        id: Uuid::from_u128(1),
        profile_id: Uuid::from_u128(2),
        created_at_ms: Some(NOW - 86_400_000),
        modified_at_ms: NOW,
        sso_provider_id: None,
        sso_session_id: None,
    };
    let claims = SessionClaims::for_session(&identity, Duration::from_hours(720));
    let encoded = token().encode_at(&claims, NOW).unwrap();
    let verified = token()
        .verify(&encoded, Some(AUTHENTICATION_ISSUER), NOW)
        .unwrap();
    assert_eq!(
        verified.exp_ms(),
        Some(NOW - 86_400_000 + 30 * 86_400 * 1_000)
    );
    assert_eq!(verified.sid(), Some(Uuid::from_u128(1)));
    assert_eq!(verified.uid(), Some(Uuid::from_u128(2)));
}

#[test]
fn codec_exposes_the_penpot_header() {
    assert_eq!(token().codec().header(), session::TokenHeader::PENPOT);
    let codec = TokenCodec::new(SECRET).unwrap();
    assert_eq!(codec.header().kid, 1);
    assert_eq!(codec.header().ver, 1);
    assert!(codec.requires_header());
}

#[test]
fn access_token_codec_omits_the_header_and_keeps_tid() {
    let token = token().without_header();
    assert!(!token.codec().requires_header());
    let claims = SessionClaims {
        iss: Some("access-token".to_owned()),
        iat_ms: Some(NOW),
        uid: Some(Uuid::from_u128(0x5678)),
        tid: Some(Uuid::from_u128(0x9abc)),
        ..SessionClaims::default()
    };
    let encoded = token.encode_at(&claims, NOW).unwrap();
    let header = session::decode_header(&encoded);
    assert!(
        header.is_err(),
        "access tokens carry no kid/ver for decode_header"
    );
    let decoded = token.verify(&encoded, Some("access-token"), NOW).unwrap();
    assert_eq!(decoded.tid(), Some(Uuid::from_u128(0x9abc)));
    assert_eq!(decoded.uid(), Some(Uuid::from_u128(0x5678)));
}

#[test]
fn encode_claims_fills_a_missing_iat() {
    let token = token().without_header();
    let claims = Value::map([(Value::kw("iss"), Value::kw("team-invitation"))]);

    let encoded = token.encode_claims(&claims, NOW).unwrap();
    let payload = token.codec().decrypt(&encoded).unwrap();
    let value = transit::decode(std::str::from_utf8(&payload).unwrap()).unwrap();
    assert_eq!(value.get_kw("iss"), Some(&Value::kw("team-invitation")));
    assert_eq!(value.get_kw("iat"), Some(&Value::Instant(NOW)));
}

#[test]
fn encode_claims_keeps_an_explicit_iat() {
    let token = token().without_header();
    let claims = Value::map([(Value::kw("iat"), Value::Instant(NOW - 5))]);

    let encoded = token.encode_claims(&claims, NOW).unwrap();
    let payload = token.codec().decrypt(&encoded).unwrap();
    let value = transit::decode(std::str::from_utf8(&payload).unwrap()).unwrap();
    assert_eq!(value.get_kw("iat"), Some(&Value::Instant(NOW - 5)));
}

#[test]
fn decode_claims_reads_a_keyword_issuer() {
    let token = token().without_header();
    let claims = Value::map([(Value::kw("iss"), Value::kw("team-invitation"))]);

    let encoded = token.encode_claims(&claims, NOW).unwrap();
    let decoded = token.decode_claims(&encoded).unwrap();
    assert_eq!(decoded.get_kw("iss"), Some(&Value::kw("team-invitation")));
}

#[test]
fn decode_claims_round_trips_unknown_claims() {
    let token = token().without_header();
    let member_id = Uuid::from_u128(0x1234);
    let claims = Value::map([
        (Value::kw("iss"), Value::kw("team-invitation")),
        (Value::kw("exp"), Value::Instant(NOW + 60_000)),
        (Value::kw("member-id"), Value::Uuid(member_id)),
        (Value::kw("member-email"), Value::str("member@example.com")),
        (Value::kw("role"), Value::kw("editor")),
        (Value::kw("vendor-claim"), Value::str("kept")),
    ]);

    let encoded = token.encode_claims(&claims, NOW).unwrap();
    let decoded = token.decode_claims(&encoded).unwrap();
    assert_eq!(decoded.get_kw("iss"), Some(&Value::kw("team-invitation")));
    assert_eq!(decoded.get_kw("exp"), Some(&Value::Instant(NOW + 60_000)));
    assert_eq!(decoded.get_kw("member-id"), Some(&Value::Uuid(member_id)));
    assert_eq!(
        decoded.get_kw("member-email"),
        Some(&Value::str("member@example.com"))
    );
    assert_eq!(decoded.get_kw("role"), Some(&Value::kw("editor")));
    assert_eq!(decoded.get_kw("vendor-claim"), Some(&Value::str("kept")));
    assert_eq!(decoded.get_kw("iat"), Some(&Value::Instant(NOW)));
}

#[test]
fn decode_claims_rejects_another_secret() {
    let token = token().without_header();
    let claims = Value::map([(Value::kw("iss"), Value::kw("team-invitation"))]);
    let encoded = token.encode_claims(&claims, NOW).unwrap();

    let other = Token::new("other-secret").unwrap().without_header();
    assert_eq!(
        other.decode_claims(&encoded).unwrap_err(),
        invalid(InvalidReason::IntegrityFailed)
    );
}
