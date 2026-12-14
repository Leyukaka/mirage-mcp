//! SQLite [`mirage_core::ports::SessionStore`].
//!
//! The `sqlite` feature is reserved and empty: turning it on does not download
//! a database crate. The store methods return [`mirage_core::Error::NotImplemented`].

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use mirage_core::Error;
use mirage_core::ids::SessionId;
use mirage_core::model::Session;
use mirage_core::ports::SessionStore;

/// Placeholder store. Not connected to a file.
#[derive(Debug, Default)]
pub struct SqliteSessionStore;

impl SqliteSessionStore {
    /// Whether this build was compiled with `--features sqlite`.
    ///
    /// The feature is empty either way. The flag only records intent.
    #[must_use]
    pub fn feature_enabled() -> bool {
        cfg!(feature = "sqlite")
    }
}

impl SessionStore for SqliteSessionStore {
    fn insert(&self, session: Session) -> Result<(), Error> {
        let _ = session;
        Err(Error::NotImplemented("sqlite session store"))
    }

    fn get(&self, id: &SessionId) -> Result<Option<Session>, Error> {
        let _ = id;
        Err(Error::NotImplemented("sqlite session store"))
    }

    fn remove(&self, id: &SessionId) -> Result<Option<Session>, Error> {
        let _ = id;
        Err(Error::NotImplemented("sqlite session store"))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use mirage_core::model::{ClientInfo, PeerInfo, Session};
    use mirage_core::ports::SessionStore;
    use mirage_core::{Error, SessionId};

    use super::*;

    #[test]
    fn default_build_does_not_enable_sqlite() {
        assert!(!SqliteSessionStore::feature_enabled());
    }

    #[test]
    fn insert_is_explicitly_unimplemented() {
        let session = Session::new(
            SessionId::new("sess-1").unwrap(),
            0,
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        let err = SqliteSessionStore.insert(session).unwrap_err();
        assert!(matches!(err, Error::NotImplemented("sqlite session store")));
    }
}
