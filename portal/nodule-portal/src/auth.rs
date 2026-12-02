use core::{fmt::Debug, marker::PhantomData, time::Duration};

use log::debug;

use base64::prelude::*;
use serde::{Deserialize, Serialize};
use dockless::{ApiConnection, Header, router::Handler};

type Sha256 = [u8; 32];

const JWT_HEADER_BASE64: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9Cg==";

#[derive(Debug, Serialize, Deserialize)]
struct JWTPayload {
    /// This doesn't needs to be a Unix timestamp.
    /// Using boot time is also valid if there is a key rotation at each boot.
    /// Check [`AuthManager::get_timeref`]
    exp: u64,
}

/// Trait to handle password logins. Mainly as a way manage persistant storage
pub trait AuthManager<S> {
    type Error: Debug;
    const EXPIRATION_TIME: Duration;

    fn get_password_hash(state: &S) -> Option<Sha256>;

    fn validate_password(state: &S, value: &[u8]) -> bool {
        let Some(valid_hash) = Self::get_password_hash(state) else {
            return false;
        };

        let mut hasher = hmac_sha256::Hash::new();
        hasher.update(value);

        let received_hash = hasher.finalize();

        received_hash.as_array().unwrap_or(&Sha256::default()) == &valid_hash
    }

    /// This doesn't needs to be a Unix timestamp.
    /// Using boot time is also valid if there is a key rotation at each boot.
    /// If using a unix time stamp the key used by [`AuthManager::jwt_signature_key`] must be in persistant storage
    /// Time is mesured in seconds
    fn get_timeref(state: &S) -> u64;

    /// This function needs to create and store a key on first call.
    /// Return the stored key when done.
    fn jwt_signature_key(state: &S) -> [u8; 32];

    fn create_jwt_token(state: &S) -> ([u8; 512], usize) {
        let mut serialize_buf = [0; 512];
        let mut base64_buf = [0; 512];

        let header_len = JWT_HEADER_BASE64.as_bytes().len();
        base64_buf[..header_len].copy_from_slice(JWT_HEADER_BASE64.as_bytes());

        let payload = JWTPayload {
            exp: Self::get_timeref(state) + Self::EXPIRATION_TIME.as_secs(),
        };

        let payload_serialized_len =
            serde_json_core::to_slice(&payload, &mut serialize_buf).unwrap();
        let payload_serialized = &serialize_buf[..payload_serialized_len];

        let payload_base64_len = BASE64_STANDARD
            .encode_slice(payload_serialized, &mut base64_buf[header_len + 1..])
            .unwrap();

        base64_buf[header_len] = b'.';
        let signed_len = header_len + 1 + payload_base64_len;

        let key = Self::jwt_signature_key(state);
        let mut hasher = hmac_sha256::HMAC::new(key);
        hasher.update(&base64_buf[..signed_len]);
        let signature = hasher.finalize();

        base64_buf[signed_len] = b'.';
        let signature_base64_len = BASE64_STANDARD
            .encode_slice(signature, &mut base64_buf[signed_len + 1..])
            .unwrap();

        (base64_buf, signed_len + 1 + signature_base64_len)
    }

    fn validate_jwt(state: &S, param: Option<&str>) -> bool {
        let Some(auth_param) = param else {
            return false;
        };

        let (Some(scheme), Some(token)) = ({
            let mut chunks = auth_param.split(' ');
            (chunks.next(), chunks.next())
        }) else {
            return false;
        };

        if !scheme.eq_ignore_ascii_case("bearer") {
            return false;
        }

        let mut jwt_chunks = token.split('.');

        let (Some(base64_header), Some(base64_payload), Some(base64_signature)) =
            (jwt_chunks.next(), jwt_chunks.next(), jwt_chunks.next())
        else {
            return false;
        };

        let current_key = Self::jwt_signature_key(state);
        let mut hmac = hmac_sha256::HMAC::new(current_key);
        hmac.update(base64_header);
        hmac.update(".");
        hmac.update(base64_payload);
        let hmac_result = hmac.finalize();

        let mut signature_buf = [0; 32];
        let Ok(signature_len) =
            BASE64_STANDARD.decode_slice(base64_signature.as_bytes(), &mut signature_buf)
        else {
            return false;
        };

        if signature_len != signature_buf.len() || signature_buf != hmac_result {
            return false;
        }

        let mut payload_buf = [0; 512];
        let Ok(payload_len) =
            BASE64_STANDARD.decode_slice(base64_payload.as_bytes(), &mut payload_buf)
        else {
            return false;
        };

        let payload_raw = &payload_buf[..payload_len];
        let Ok((payload, _)) = serde_json_core::from_slice::<JWTPayload>(payload_raw) else {
            return false;
        };

        payload.exp > Self::get_timeref(state)
    }
}

pub struct NoAuth;

impl<S> AuthManager<S> for NoAuth {
    type Error = ();
    const EXPIRATION_TIME: Duration = Duration::from_hours(100);

    fn get_password_hash(_state: &S) -> Option<Sha256> {
        None
    }

    fn validate_password(_state: &S, _value: &[u8]) -> bool {
        false
    }

    fn get_timeref(_state: &S) -> u64 {
        0
    }

    fn jwt_signature_key(_state: &S) -> [u8; 32] {
        Default::default()
    }

    fn create_jwt_token(_state: &S) -> ([u8; 512], usize) {
        ([0; 512], 0)
    }

    fn validate_jwt(_state: &S, _param: Option<&str>) -> bool {
        true
    }
}

pub struct PasswordAuthHandler<S, A: AuthManager<S>> {
    _authmanager: PhantomData<A>,
    _state: PhantomData<S>,
}

impl<S, A: AuthManager<S>> PasswordAuthHandler<S, A> {
    pub fn new() -> Self {
        Self {
            _authmanager: PhantomData::default(),
            _state: PhantomData::default(),
        }
    }
}

impl<S, A: AuthManager<S>> Handler<S> for PasswordAuthHandler<S, A> {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, state: &S) {
        let body = conn.body();

        let password_valid = A::validate_password(state, body);

        if !password_valid {
            debug!("Denied password");
            let _ = conn.send_response(
                401,
                Header::new().content_type("application/json"),
                br#"{"error": "Invalid password"}"#,
            );
            return;
        }

        let (token_buf, token_size) = A::create_jwt_token(state);
        let token = &token_buf[..token_size];

        conn.send_response(200, Header::new().content_type("application/json"), token)
            .unwrap();
    }
}

pub struct AuthValidationHandler<S, A: AuthManager<S>> {
    _authmanager: PhantomData<A>,
    _state: PhantomData<S>,
}

pub struct AuthWrapper<S, A: AuthManager<S>, H: Handler<S>> {
    wrapped_handler: H,
    _authmanager: PhantomData<A>,
    _state: PhantomData<S>,
}

impl<S, A: AuthManager<S>, H: Handler<S>> AuthWrapper<S, A, H> {
    pub fn new(wrapped_handler: H) -> Self {
        Self {
            wrapped_handler,
            _authmanager: PhantomData::default(),
            _state: PhantomData::default(),
        }
    }
}

impl<S, A: AuthManager<S>, H: Handler<S>> Handler<S> for AuthWrapper<S, A, H> {
    async fn call(&self, conn: &mut ApiConnection<'_, '_>, state: &S) {
        let auth_param = conn.header("Authorization");

        let valid_token = A::validate_jwt(state, auth_param);
        if !valid_token {
            debug!("Denied api call at {}", conn.path());
            let _ = conn.send_response(
                403,
                Header::new().content_type("application/json"),
                br#"{"error": "Invalid token"}"#,
            );
            return;
        }

        self.wrapped_handler.call(conn, state).await;
    }
}
