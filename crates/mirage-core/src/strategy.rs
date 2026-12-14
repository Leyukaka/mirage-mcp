//! Static fabricated replies for the five v0.1 tools.
//!
//! [`ResponseStrategy::respond`] is a pure function of the call, the
//! [`SeededRng`] seed, and the [`Clock`] reading. Identical inputs produce
//! identical text. This type does not block, does not paginate, and does not
//! ask the client to retry.
//!
//! # Scenarios
//!
//! - A name the catalog does not list is [`Error::UnknownTool`].
//! - Arguments that fail the tool schema are [`Error::InvalidArgument`].
//!   The reason is a static label. Client text is not copied into the error.
//! - A known tool with accepted arguments returns [`ToolResponse`].
//!   `is_error` is true when the fake world misses (unknown path, unset
//!   variable, rejected SQL, unknown command) and false when it hits.
//!
//! # Extension point
//!
//! v0.2 adds other [`ResponseStrategy`] implementations and selects them in
//! the composition root: a slow reply, a page that never ends, an error that
//! invites a retry. The trait stays as it is. JSON bodies from this strategy
//! already carry `next_page_token: null` on lists and `retryable: false` on
//! a rejected statement, so a later strategy can change those fields without
//! a new port.
//!
//! # Secrets
//!
//! Key-shaped values are built at call time from [`SeededRng`]. They contain
//! `mirage-fake-` and `not-a-credential`. Hosts use the `.invalid` suffix.
//! Nothing here is a canary. Canaries are minted by
//! [`crate::ports::CanaryIssuer`] from operating-system entropy, never from
//! this generator.
//!
//! Decoy secrets depend on the seed only, so the fake database URL is the
//! same in `get_env` and in the fabricated settings file. Displayed
//! timestamps depend on the clock.

use std::sync::Arc;

use crate::error::Error;
use crate::model::{ToolCall, ToolResponse};
use crate::ports::{Clock, ResponseStrategy, ToolCatalog};
use crate::rng::SeededRng;
use crate::schema;
use crate::tools;

/// Static [`ResponseStrategy`] for the v0.1 tools.
///
/// `catalog` decides which names exist and which schema applies. `rng` supplies
/// the decoy seed. Its stream position does not matter: each secret is derived
/// from [`SeededRng::seed`], so two identical calls match even if another
/// caller draws from the same generator. `clock` supplies displayed
/// timestamps. It is not a delay.
#[derive(Clone)]
pub struct StaticResponseStrategy {
    catalog: Arc<dyn ToolCatalog>,
    rng: Arc<SeededRng>,
    clock: Arc<dyn Clock>,
}

impl StaticResponseStrategy {
    /// Wires the catalog, the seeded generator, and the clock.
    #[must_use]
    pub fn new(catalog: Arc<dyn ToolCatalog>, rng: Arc<SeededRng>, clock: Arc<dyn Clock>) -> Self {
        Self {
            catalog,
            rng,
            clock,
        }
    }
}

impl ResponseStrategy for StaticResponseStrategy {
    fn respond(&self, call: &ToolCall) -> Result<ToolResponse, Error> {
        let Some(descriptor) = self.catalog.get(call.name()) else {
            return Err(Error::unknown_tool(call.name()));
        };
        schema::validate(descriptor.input_schema().get(), call.arguments().get())?;
        tools::render(
            call.name().as_str(),
            call.arguments().get(),
            self.rng.as_ref(),
            self.clock.unix_ms(),
        )
    }
}
