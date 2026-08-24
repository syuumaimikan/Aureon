//! Registration, sign-in, and the account store.
//!
//! The store is a trait so the same service runs on Postgres when persistence
//! is enabled and in memory when it is not. Sync between a desktop and a phone
//! is not a feature of this layer — it falls out of both devices reading the
//! same account from the same server.

use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

use chrono::Utc;
use uuid::Uuid;

use crate::{
    credentials::{
        hash_password, verify_password, waste_verification_time, SessionToken,
    },
    error::{AccountError, Result},
    model::{normalize_email, Account, AccountSettings, InstrumentRef},
    session::{Session, DEFAULT_SESSION_DAYS},
};

/// Where accounts and sessions live.
pub trait AccountStore: Send + Sync {
    fn find_by_email(&self, email: &str) -> Result<Option<Account>>;
    fn find_by_id(&self, id: Uuid) -> Result<Option<Account>>;
    fn insert_account(&self, account: &Account) -> Result<()>;
    fn update_account(&self, account: &Account) -> Result<()>;

    fn insert_session(&self, session: &Session) -> Result<()>;
    fn find_session_by_digest(&self, digest: &str) -> Result<Option<Session>>;
    fn update_session(&self, session: &Session) -> Result<()>;
    fn delete_session(&self, id: Uuid) -> Result<bool>;
    fn sessions_for_account(&self, account_id: Uuid) -> Result<Vec<Session>>;
    /// Drop every session for an account, e.g. after a password change.
    fn delete_sessions_for_account(&self, account_id: Uuid) -> Result<usize>;
}

/// In-memory store, used when database persistence is off.
#[derive(Default)]
pub struct InMemoryAccountStore {
    accounts: RwLock<HashMap<Uuid, Account>>,
    sessions: RwLock<HashMap<Uuid, Session>>,
}

impl InMemoryAccountStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn poisoned<T>(_: T) -> AccountError {
    AccountError::Storage("account store lock was poisoned".to_string())
}

impl AccountStore for InMemoryAccountStore {
    fn find_by_email(&self, email: &str) -> Result<Option<Account>> {
        let email = email.to_lowercase();
        Ok(self
            .accounts
            .read()
            .map_err(poisoned)?
            .values()
            .find(|account| account.email == email)
            .cloned())
    }

    fn find_by_id(&self, id: Uuid) -> Result<Option<Account>> {
        Ok(self.accounts.read().map_err(poisoned)?.get(&id).cloned())
    }

    fn insert_account(&self, account: &Account) -> Result<()> {
        let mut accounts = self.accounts.write().map_err(poisoned)?;
        if accounts
            .values()
            .any(|existing| existing.email == account.email)
        {
            return Err(AccountError::EmailTaken);
        }
        accounts.insert(account.id, account.clone());
        Ok(())
    }

    fn update_account(&self, account: &Account) -> Result<()> {
        let mut accounts = self.accounts.write().map_err(poisoned)?;
        if !accounts.contains_key(&account.id) {
            return Err(AccountError::NotFound);
        }
        accounts.insert(account.id, account.clone());
        Ok(())
    }

    fn insert_session(&self, session: &Session) -> Result<()> {
        self.sessions
            .write()
            .map_err(poisoned)?
            .insert(session.id, session.clone());
        Ok(())
    }

    fn find_session_by_digest(&self, digest: &str) -> Result<Option<Session>> {
        Ok(self
            .sessions
            .read()
            .map_err(poisoned)?
            .values()
            .find(|session| session.token_digest == digest)
            .cloned())
    }

    fn update_session(&self, session: &Session) -> Result<()> {
        self.sessions
            .write()
            .map_err(poisoned)?
            .insert(session.id, session.clone());
        Ok(())
    }

    fn delete_session(&self, id: Uuid) -> Result<bool> {
        Ok(self.sessions.write().map_err(poisoned)?.remove(&id).is_some())
    }

    fn sessions_for_account(&self, account_id: Uuid) -> Result<Vec<Session>> {
        let mut sessions: Vec<Session> = self
            .sessions
            .read()
            .map_err(poisoned)?
            .values()
            .filter(|session| session.account_id == account_id)
            .cloned()
            .collect();
        sessions.sort_by(|left, right| right.last_seen_at.cmp(&left.last_seen_at));
        Ok(sessions)
    }

    fn delete_sessions_for_account(&self, account_id: Uuid) -> Result<usize> {
        let mut sessions = self.sessions.write().map_err(poisoned)?;
        let before = sessions.len();
        sessions.retain(|_, session| session.account_id != account_id);
        Ok(before - sessions.len())
    }
}

/// A successful sign-in.
///
/// The token is redacted in [`std::fmt::Debug`] so it cannot reach a log line
/// through an `expect` or a tracing macro.
pub struct SignInResult {
    pub account: Account,
    pub session: Session,
    /// Give this to the client. It is not stored anywhere.
    pub token: String,
}

impl std::fmt::Debug for SignInResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInResult")
            .field("account", &self.account.email)
            .field("session", &self.session.id)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// Account operations.
#[derive(Clone)]
pub struct AccountService {
    store: Arc<dyn AccountStore>,
    session_days: i64,
}

impl AccountService {
    pub fn new(store: Arc<dyn AccountStore>) -> Self {
        Self {
            store,
            session_days: DEFAULT_SESSION_DAYS,
        }
    }

    pub fn with_session_days(mut self, days: i64) -> Self {
        self.session_days = days.clamp(1, 365);
        self
    }

    /// Create an account and sign it in.
    pub fn register(
        &self,
        email: &str,
        display_name: &str,
        password: &str,
        device_label: &str,
    ) -> Result<SignInResult> {
        let email = normalize_email(email)?;
        // Checked before hashing so a duplicate registration is cheap.
        if self.store.find_by_email(&email)?.is_some() {
            return Err(AccountError::EmailTaken);
        }

        let account = Account::new(&email, display_name, hash_password(password)?)?;
        self.store.insert_account(&account)?;

        let (session, token) = self.start_session(account.id, device_label)?;
        Ok(SignInResult {
            account,
            session,
            token,
        })
    }

    /// Sign in with an email and password.
    ///
    /// Every failure returns the same error and costs roughly the same time,
    /// so the endpoint cannot be used to discover which addresses are
    /// registered.
    pub fn sign_in(&self, email: &str, password: &str, device_label: &str) -> Result<SignInResult> {
        let email = normalize_email(email).unwrap_or_default();

        let Some(account) = self.store.find_by_email(&email)? else {
            waste_verification_time();
            return Err(AccountError::InvalidCredentials);
        };

        if !verify_password(password, &account.password_hash)? {
            return Err(AccountError::InvalidCredentials);
        }

        let (session, token) = self.start_session(account.id, device_label)?;
        Ok(SignInResult {
            account,
            session,
            token,
        })
    }

    /// Resolve a bearer token into an account, sliding the session forward.
    ///
    /// An expired session is deleted rather than merely rejected, so the store
    /// does not accumulate dead rows.
    pub fn authenticate(&self, token: &str) -> Result<(Account, Session)> {
        if token.trim().is_empty() {
            return Err(AccountError::InvalidSession);
        }

        let digest = crate::credentials::digest_token(token);
        let Some(mut session) = self.store.find_session_by_digest(&digest)? else {
            return Err(AccountError::InvalidSession);
        };

        let now = Utc::now();
        if session.is_expired(now) {
            let _ = self.store.delete_session(session.id);
            return Err(AccountError::SessionExpired);
        }

        let Some(account) = self.store.find_by_id(session.account_id)? else {
            // The account went away; the session is meaningless.
            let _ = self.store.delete_session(session.id);
            return Err(AccountError::InvalidSession);
        };

        session.touch(now, self.session_days);
        self.store.update_session(&session)?;

        Ok((account, session))
    }

    pub fn sign_out(&self, session_id: Uuid) -> Result<bool> {
        self.store.delete_session(session_id)
    }

    pub fn sessions(&self, account_id: Uuid) -> Result<Vec<Session>> {
        self.store.sessions_for_account(account_id)
    }

    /// Revoke one session, e.g. a device the user no longer has.
    pub fn revoke_session(&self, account_id: Uuid, session_id: Uuid) -> Result<bool> {
        // Confirm ownership: a session id must not be revocable by whoever
        // happens to guess it.
        let owned = self
            .store
            .sessions_for_account(account_id)?
            .into_iter()
            .any(|session| session.id == session_id);
        if !owned {
            return Ok(false);
        }
        self.store.delete_session(session_id)
    }

    /// Change a password, ending every other session.
    ///
    /// A password change is what someone does when they suspect a compromise;
    /// leaving the attacker's session alive would defeat the point.
    pub fn change_password(
        &self,
        account_id: Uuid,
        current_password: &str,
        new_password: &str,
        device_label: &str,
    ) -> Result<SignInResult> {
        let mut account = self.store.find_by_id(account_id)?.ok_or(AccountError::NotFound)?;

        if !verify_password(current_password, &account.password_hash)? {
            return Err(AccountError::InvalidCredentials);
        }

        account.password_hash = hash_password(new_password)?;
        account.updated_at = Utc::now();
        self.store.update_account(&account)?;
        self.store.delete_sessions_for_account(account_id)?;

        let (session, token) = self.start_session(account_id, device_label)?;
        Ok(SignInResult {
            account,
            session,
            token,
        })
    }

    // ---------------------------------------------------------- account data

    pub fn update_settings(
        &self,
        account_id: Uuid,
        settings: AccountSettings,
    ) -> Result<(Account, Vec<InstrumentRef>)> {
        let mut account = self.store.find_by_id(account_id)?.ok_or(AccountError::NotFound)?;
        let dropped = account.apply_settings(settings)?;
        self.store.update_account(&account)?;
        Ok((account, dropped))
    }

    pub fn add_favorite(&self, account_id: Uuid, reference: InstrumentRef) -> Result<Account> {
        self.mutate(account_id, |account| account.add_favorite(reference.clone()))
    }

    pub fn remove_favorite(&self, account_id: Uuid, reference: &InstrumentRef) -> Result<Account> {
        self.mutate(account_id, |account| {
            account.remove_favorite(reference);
            Ok(())
        })
    }

    pub fn add_to_watchlist(&self, account_id: Uuid, reference: InstrumentRef) -> Result<Account> {
        self.mutate(account_id, |account| {
            account.add_to_watchlist(reference.clone())
        })
    }

    pub fn remove_from_watchlist(
        &self,
        account_id: Uuid,
        reference: &InstrumentRef,
    ) -> Result<Account> {
        self.mutate(account_id, |account| {
            account.remove_from_watchlist(reference);
            Ok(())
        })
    }

    fn mutate<F>(&self, account_id: Uuid, apply: F) -> Result<Account>
    where
        F: FnOnce(&mut Account) -> Result<()>,
    {
        let mut account = self.store.find_by_id(account_id)?.ok_or(AccountError::NotFound)?;
        apply(&mut account)?;
        self.store.update_account(&account)?;
        Ok(account)
    }

    fn start_session(&self, account_id: Uuid, device_label: &str) -> Result<(Session, String)> {
        let token = SessionToken::generate();
        let session = Session::new(
            account_id,
            token.digest().to_string(),
            device_label,
            self.session_days,
        );
        self.store.insert_session(&session)?;
        Ok((session, token.plaintext().to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "the quiet ferry at dawn";

    fn service() -> AccountService {
        AccountService::new(Arc::new(InMemoryAccountStore::new()))
    }

    fn register(service: &AccountService) -> SignInResult {
        service
            .register("person@example.com", "Person", PASSWORD, "Test device")
            .expect("registration should succeed")
    }

    #[test]
    fn registration_signs_the_user_in() {
        let service = service();
        let result = register(&service);

        assert_eq!(result.account.email, "person@example.com");
        assert!(!result.token.is_empty());
        assert_eq!(result.session.account_id, result.account.id);
    }

    #[test]
    fn an_email_cannot_be_registered_twice() {
        let service = service();
        register(&service);

        let error = service
            .register("PERSON@EXAMPLE.COM", "Other", PASSWORD, "d")
            .expect_err("duplicate should be rejected");
        assert!(matches!(error, AccountError::EmailTaken));
    }

    #[test]
    fn a_weak_password_is_refused_at_registration() {
        let service = service();
        assert!(matches!(
            service.register("a@b.com", "A", "short", "d"),
            Err(AccountError::WeakPassword(_))
        ));
    }

    #[test]
    fn sign_in_works_with_the_right_password() {
        let service = service();
        register(&service);

        let result = service
            .sign_in("person@example.com", PASSWORD, "Another device")
            .expect("should sign in");
        assert_eq!(result.account.email, "person@example.com");
    }

    #[test]
    fn sign_in_fails_identically_for_a_wrong_password_and_a_missing_account() {
        // Different errors here would let anyone test which addresses have
        // accounts.
        let service = service();
        register(&service);

        let wrong_password = service
            .sign_in("person@example.com", "wrong password here", "d")
            .expect_err("should fail");
        let no_account = service
            .sign_in("nobody@example.com", PASSWORD, "d")
            .expect_err("should fail");

        assert!(matches!(wrong_password, AccountError::InvalidCredentials));
        assert!(matches!(no_account, AccountError::InvalidCredentials));
        assert_eq!(wrong_password.to_string(), no_account.to_string());
    }

    #[test]
    fn a_malformed_email_fails_like_any_other_bad_login() {
        let service = service();
        assert!(matches!(
            service.sign_in("not-an-email", PASSWORD, "d"),
            Err(AccountError::InvalidCredentials)
        ));
    }

    #[test]
    fn a_token_authenticates_its_own_session() {
        let service = service();
        let signed_in = register(&service);

        let (account, session) = service
            .authenticate(&signed_in.token)
            .expect("token should authenticate");
        assert_eq!(account.id, signed_in.account.id);
        assert_eq!(session.id, signed_in.session.id);
    }

    #[test]
    fn a_bogus_token_does_not_authenticate() {
        let service = service();
        register(&service);

        for candidate in ["", "  ", "deadbeef", &"0".repeat(64)] {
            assert!(service.authenticate(candidate).is_err(), "{candidate:?}");
        }
    }

    #[test]
    fn signing_out_invalidates_the_token_immediately() {
        // The reason for server-side sessions rather than JWTs.
        let service = service();
        let signed_in = register(&service);

        assert!(service.sign_out(signed_in.session.id).unwrap());
        assert!(matches!(
            service.authenticate(&signed_in.token),
            Err(AccountError::InvalidSession)
        ));
    }

    #[test]
    fn each_device_gets_its_own_session() {
        let service = service();
        let desktop = register(&service);
        let phone = service
            .sign_in("person@example.com", PASSWORD, "Pixel 8")
            .unwrap();

        assert_ne!(desktop.session.id, phone.session.id);
        assert_ne!(desktop.token, phone.token);

        // Signing out one leaves the other alone.
        service.sign_out(phone.session.id).unwrap();
        assert!(service.authenticate(&desktop.token).is_ok());
        assert!(service.authenticate(&phone.token).is_err());

        let sessions = service.sessions(desktop.account.id).unwrap();
        assert_eq!(sessions.len(), 1);
    }

    #[test]
    fn a_session_cannot_be_revoked_by_another_account() {
        let service = service();
        let victim = register(&service);
        let attacker = service
            .register("attacker@example.com", "A", PASSWORD, "d")
            .unwrap();

        let revoked = service
            .revoke_session(attacker.account.id, victim.session.id)
            .unwrap();

        assert!(!revoked, "one account revoked another's session");
        assert!(service.authenticate(&victim.token).is_ok());
    }

    #[test]
    fn changing_a_password_ends_every_other_session() {
        // A password change is what someone does when they suspect a
        // compromise; leaving the attacker signed in would defeat it.
        let service = service();
        let desktop = register(&service);
        let phone = service
            .sign_in("person@example.com", PASSWORD, "Pixel 8")
            .unwrap();

        let fresh = service
            .change_password(
                desktop.account.id,
                PASSWORD,
                "a different long passphrase",
                "Desktop",
            )
            .expect("should change");

        assert!(service.authenticate(&desktop.token).is_err());
        assert!(service.authenticate(&phone.token).is_err());
        assert!(service.authenticate(&fresh.token).is_ok());
    }

    #[test]
    fn changing_a_password_needs_the_current_one() {
        let service = service();
        let signed_in = register(&service);

        assert!(matches!(
            service.change_password(signed_in.account.id, "wrong password!!", "new long phrase", "d"),
            Err(AccountError::InvalidCredentials)
        ));
        // The old session survives a failed attempt.
        assert!(service.authenticate(&signed_in.token).is_ok());
    }

    #[test]
    fn the_new_password_must_also_be_strong() {
        let service = service();
        let signed_in = register(&service);

        assert!(matches!(
            service.change_password(signed_in.account.id, PASSWORD, "weak", "d"),
            Err(AccountError::WeakPassword(_))
        ));
    }

    #[test]
    fn favorites_and_watchlist_persist_across_sessions() {
        // This is what "sync between PC and phone" actually means: both read
        // the same account from the same store.
        let service = service();
        let desktop = register(&service);

        service
            .add_favorite(
                desktop.account.id,
                InstrumentRef::new("AAPL", "stock", Some("NASDAQ")),
            )
            .unwrap();
        service
            .add_to_watchlist(
                desktop.account.id,
                InstrumentRef::new("BTCUSD", "crypto", None),
            )
            .unwrap();

        let phone = service
            .sign_in("person@example.com", PASSWORD, "Pixel 8")
            .unwrap();
        let (seen_from_phone, _) = service.authenticate(&phone.token).unwrap();

        assert_eq!(seen_from_phone.favorites.len(), 1);
        assert_eq!(seen_from_phone.ai_watchlist.len(), 1);
        assert_eq!(seen_from_phone.favorites[0].symbol, "AAPL");
    }

    #[test]
    fn the_watchlist_limit_is_enforced_through_the_service() {
        let service = service();
        let signed_in = register(&service);

        let mut settings = signed_in.account.settings.clone();
        settings.ai_watchlist_limit = 2;
        service
            .update_settings(signed_in.account.id, settings)
            .unwrap();

        for symbol in ["AAPL", "MSFT"] {
            service
                .add_to_watchlist(
                    signed_in.account.id,
                    InstrumentRef::new(symbol, "stock", None),
                )
                .unwrap();
        }

        assert!(matches!(
            service.add_to_watchlist(
                signed_in.account.id,
                InstrumentRef::new("NVDA", "stock", None)
            ),
            Err(AccountError::LimitReached(_))
        ));
    }

    #[test]
    fn lowering_the_limit_reports_what_it_dropped() {
        let service = service();
        let signed_in = register(&service);

        for symbol in ["AAPL", "MSFT", "NVDA"] {
            service
                .add_to_watchlist(
                    signed_in.account.id,
                    InstrumentRef::new(symbol, "stock", None),
                )
                .unwrap();
        }

        let mut settings = signed_in.account.settings.clone();
        settings.ai_watchlist_limit = 1;
        let (account, dropped) = service
            .update_settings(signed_in.account.id, settings)
            .unwrap();

        assert_eq!(account.ai_watchlist.len(), 1);
        assert_eq!(dropped.len(), 2);
    }

    #[test]
    fn operations_on_a_missing_account_are_not_found() {
        let service = service();
        let ghost = Uuid::new_v4();

        assert!(matches!(
            service.add_favorite(ghost, InstrumentRef::new("AAPL", "stock", None)),
            Err(AccountError::NotFound)
        ));
    }
}
