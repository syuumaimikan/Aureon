//! Turning a bearer token into an account.
//!
//! Implemented as an extractor so a handler that needs an account simply asks
//! for one. There is no way to write a handler that *looks* authenticated but
//! forgot to check the token, because the account cannot be obtained without
//! the check succeeding.

use std::sync::Arc;

use aureon_account::{Account, AccountError, Session};
use axum::{
    async_trait,
    extract::FromRequestParts,
    http::{header::AUTHORIZATION, request::Parts},
};

use crate::{error::ApiError, state::AppState};

/// A caller proven to hold a live session.
pub struct AuthenticatedAccount {
    pub account: Account,
    pub session: Session,
}

impl AuthenticatedAccount {
    pub fn id(&self) -> uuid::Uuid {
        self.account.id
    }
}

#[async_trait]
impl FromRequestParts<Arc<AppState>> for AuthenticatedAccount {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let token = bearer_token(parts).ok_or_else(|| {
            ApiError::Unauthorized("sign in to use this endpoint".to_string())
        })?;

        match state.accounts.authenticate(&token).await {
            Ok((account, session)) => Ok(Self { account, session }),
            // An expired session is distinguished from an invalid one so the
            // client knows to prompt for a sign-in rather than report a fault.
            Err(AccountError::SessionExpired) => Err(ApiError::Unauthorized(
                "your session has expired; sign in again".to_string(),
            )),
            Err(AccountError::InvalidSession) => {
                Err(ApiError::Unauthorized("not signed in".to_string()))
            }
            Err(error) => Err(ApiError::InternalMessage(error.to_string())),
        }
    }
}

/// An account when one is signed in, and nothing when not.
///
/// For endpoints that work either way — a chart is public, but a signed-in
/// user should see their own favourites marked on it.
pub struct OptionalAccount(pub Option<AuthenticatedAccount>);

#[async_trait]
impl FromRequestParts<Arc<AppState>> for OptionalAccount {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let Some(token) = bearer_token(parts) else {
            return Ok(Self(None));
        };

        Ok(Self(state.accounts.authenticate(&token).await.ok().map(
            |(account, session)| AuthenticatedAccount { account, session },
        )))
    }
}

/// Read `Authorization: Bearer <token>`.
///
/// The scheme is matched case-insensitively because clients disagree about
/// whether to capitalise it, and rejecting `bearer` would be a bug nobody
/// enjoys diagnosing.
fn bearer_token(parts: &Parts) -> Option<String> {
    let header = parts.headers.get(AUTHORIZATION)?.to_str().ok()?;
    let mut pieces = header.splitn(2, ' ');
    let scheme = pieces.next()?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = pieces.next()?.trim();
    (!token.is_empty()).then(|| token.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderValue, Request};

    fn parts_with(header: Option<&str>) -> Parts {
        let mut builder = Request::builder().uri("/");
        if let Some(value) = header {
            builder = builder.header(AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        }
        builder.body(()).unwrap().into_parts().0
    }

    #[test]
    fn reads_a_bearer_token() {
        assert_eq!(
            bearer_token(&parts_with(Some("Bearer abc123"))),
            Some("abc123".to_string())
        );
    }

    #[test]
    fn the_scheme_is_case_insensitive() {
        // Clients disagree about capitalisation; rejecting one is a bug.
        for header in ["bearer abc", "BEARER abc", "BeArEr abc"] {
            assert_eq!(
                bearer_token(&parts_with(Some(header))),
                Some("abc".to_string()),
                "{header}"
            );
        }
    }

    #[test]
    fn other_schemes_are_ignored() {
        assert_eq!(bearer_token(&parts_with(Some("Basic abc"))), None);
    }

    #[test]
    fn a_missing_or_empty_token_is_none() {
        assert_eq!(bearer_token(&parts_with(None)), None);
        assert_eq!(bearer_token(&parts_with(Some("Bearer"))), None);
        assert_eq!(bearer_token(&parts_with(Some("Bearer    "))), None);
    }

    #[test]
    fn surrounding_whitespace_is_trimmed() {
        assert_eq!(
            bearer_token(&parts_with(Some("Bearer   abc123  "))),
            Some("abc123".to_string())
        );
    }
}
